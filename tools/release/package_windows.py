#!/usr/bin/env python3
"""在 Windows 上执行路径脱敏编译、许可归档、防泄露校验、zip 打包与 SHA256SUMS 生成。

与 tools/release/build.sh（macOS 交叉编译脚本）保持相同的脱敏与归档规范：
- 静态链接 CRT（+crt-static）并移除 PDB 调试路径（/DEBUG:NONE）
- 使用 --remap-path-prefix 将本机/runner 路径全部映射为中性前缀
- 对编译产物和打包目录双向调用 tools/release/check.py 做逐字节校验
- 输出 dist/RustLeague-<version>.zip 与 dist/SHA256SUMS.txt
"""
from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

TARGET = "x86_64-pc-windows-msvc"


def read_workspace_version(cargo_toml: pathlib.Path) -> str:
    text = cargo_toml.read_text(encoding="utf-8")
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, flags=re.MULTILINE)
    if not match:
        raise RuntimeError(f"无法从 {cargo_toml} 读取版本号")
    return match.group(1)


def _add_path_variants(pairs: list[tuple[str, str]], seen: set[tuple[str, str]], src: str, dst: str) -> None:
    src = src.strip()
    if not src:
        return
    # 去掉尾部斜杠避免前缀不匹配
    trimmed = src.rstrip("/\\")
    if not trimmed:
        return
    variants = [trimmed]
    slash_variant = trimmed.replace("\\", "/")
    backslash_variant = trimmed.replace("/", "\\")
    for v in (slash_variant, backslash_variant):
        if v not in variants:
            variants.append(v)
    for v in variants:
        pair = (v, dst)
        if pair not in seen:
            seen.add(pair)
            pairs.append(pair)


def build_remap_pairs(
    *,
    repo: pathlib.Path,
    userprofile: str,
    cargo_home: pathlib.Path,
    rustup_home: str,
    sysroot: pathlib.Path,
    runner_temp: str = "",
    runner_workspace: str = "",
) -> list[tuple[str, str]]:
    """按从宽到窄顺序生成 --remap-path-prefix 映射（rustc 越靠后优先级越高）。"""
    pairs: list[tuple[str, str]] = []
    seen: set[tuple[str, str]] = set()

    _add_path_variants(pairs, seen, userprofile, "/home")
    _add_path_variants(pairs, seen, rustup_home, "/rustup")
    _add_path_variants(pairs, seen, str(cargo_home), "/cargo")
    _add_path_variants(pairs, seen, str(sysroot / "lib" / "rustlib" / "src" / "rust"), "/rust")

    registry_src = cargo_home / "registry" / "src"
    _add_path_variants(pairs, seen, str(registry_src), "/crates")
    if registry_src.is_dir():
        for entry in sorted(registry_src.iterdir()):
            if entry.is_dir():
                _add_path_variants(pairs, seen, str(entry), "/crates")

    _add_path_variants(pairs, seen, str(cargo_home / "git" / "checkouts"), "/git-crates")
    _add_path_variants(pairs, seen, runner_temp, "/tmp")
    if runner_workspace and pathlib.Path(runner_workspace) != repo:
        _add_path_variants(pairs, seen, runner_workspace, "/ws")
    _add_path_variants(pairs, seen, str(repo), "/src")
    return pairs


def build_encoded_rustflags(remap_pairs: list[tuple[str, str]]) -> str:
    flags: list[str] = [
        "-C",
        "target-feature=+crt-static",
        "-C",
        "link-arg=/DEBUG:NONE",
    ]
    for src, dst in remap_pairs:
        flags.extend(["--remap-path-prefix", f"{src}={dst}"])
    return "\x1f".join(flags)


def build_check_words(raw_values: list[str]) -> list[str]:
    """生成传给 check.py 的禁用词列表，包含正反斜杠两种形式。"""
    words: list[str] = []
    seen: set[str] = set()
    for val in raw_values:
        val = val.strip().rstrip("/\\")
        if len(val) < 5:
            continue
        for variant in (val, val.replace("\\", "/"), val.replace("/", "\\")):
            if variant not in seen:
                seen.add(variant)
                words.append(variant)
    return words


def create_zip_from_root(root_dir: pathlib.Path, zip_path: pathlib.Path) -> None:
    zip_path.parent.mkdir(parents=True, exist_ok=True)
    files = sorted(
        (file_path for file_path in root_dir.rglob("*") if file_path.is_file()),
        key=lambda p: p.relative_to(root_dir).as_posix(),
    )
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED) as zf:
        for file_path in files:
            zf.write(file_path, file_path.relative_to(root_dir).as_posix())


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_sha256sums(zip_path: pathlib.Path, output_path: pathlib.Path) -> str:
    digest = sha256_file(zip_path)
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(f"{digest}  {zip_path.name}\n", encoding="utf-8")
    return digest


def _run(cmd: list[str], *, env: dict[str, str] | None = None, cwd: pathlib.Path | None = None) -> None:
    print(f"+ {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, check=True, env=env, cwd=cwd)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build and package sanitized Windows release artifacts")
    parser.add_argument("--version", default="", help="Expected release version (without leading v)")
    parser.add_argument("--allow-version-mismatch", action="store_true", help="Do not fail if Cargo.toml version differs")
    parser.add_argument("--dist-dir", default="dist", help="Output directory (default: dist)")
    parser.add_argument("--github-output", default="", help="Optional GITHUB_OUTPUT file path")
    args = parser.parse_args(argv)

    repo = pathlib.Path.cwd().resolve()
    cargo_version = read_workspace_version(repo / "Cargo.toml")
    version = args.version.lstrip("v") if args.version else cargo_version

    if args.version and version != cargo_version and not args.allow_version_mismatch:
        raise SystemExit(
            f"Tag 版本 ({version}) 与 Cargo.toml 版本 ({cargo_version}) 不一致，请先同步 Cargo.toml 版本号再发版。"
        )

    userprofile = os.environ.get("USERPROFILE") or str(pathlib.Path.home())
    cargo_home = pathlib.Path(os.environ.get("CARGO_HOME") or (pathlib.Path(userprofile) / ".cargo")).resolve()
    rustup_home = os.environ.get("RUSTUP_HOME") or str(pathlib.Path(userprofile) / ".rustup")
    runner_temp = os.environ.get("RUNNER_TEMP", "")
    runner_workspace = os.environ.get("RUNNER_WORKSPACE", "")
    username = os.environ.get("USERNAME") or os.environ.get("USER") or ""

    sysroot = pathlib.Path(
        subprocess.run(["rustc", "--print", "sysroot"], check=True, capture_output=True, text=True).stdout.strip()
    ).resolve()

    # 先拉取依赖，确保 registry/src 目录尽量就绪
    _run(["cargo", "fetch", "--locked", "--target", TARGET], cwd=repo)

    remap_pairs = build_remap_pairs(
        repo=repo,
        userprofile=userprofile,
        cargo_home=cargo_home,
        rustup_home=rustup_home,
        sysroot=sysroot,
        runner_temp=runner_temp,
        runner_workspace=runner_workspace,
    )
    encoded_rustflags = build_encoded_rustflags(remap_pairs)

    build_env = os.environ.copy()
    build_env.pop("RUSTFLAGS", None)
    build_env["CARGO_ENCODED_RUSTFLAGS"] = encoded_rustflags

    _run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "-p",
            "app",
            "--bin",
            "RustLeague",
            "--target",
            TARGET,
        ],
        env=build_env,
        cwd=repo,
    )

    built_exe = repo / "target" / TARGET / "release" / "RustLeague.exe"
    if not built_exe.is_file():
        raise SystemExit(f"未找到编译产物：{built_exe}")

    check_words = build_check_words(
        [
            userprofile,
            str(cargo_home),
            rustup_home,
            str(sysroot),
            runner_temp,
            runner_workspace,
            str(repo),
            username,
        ]
    )
    check_script = repo / "tools" / "release" / "check.py"
    licenses_script = repo / "tools" / "release" / "licenses.py"

    # 第一遍路径脱敏校验：检查编译出的 exe
    _run([sys.executable, "-I", "-X", "utf8", str(check_script), str(built_exe), *check_words], cwd=repo)

    std_copyright = sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html"
    if not std_copyright.is_file():
        raise SystemExit(f"未找到 Rust 标准库许可文件：{std_copyright}")

    dist_dir = (repo / args.dist_dir).resolve()
    dist_dir.mkdir(parents=True, exist_ok=True)
    zip_path = dist_dir / f"RustLeague-{version}.zip"
    sums_path = dist_dir / "SHA256SUMS.txt"

    with tempfile.TemporaryDirectory(prefix="rustleague-release-") as tmp:
        stage_root = pathlib.Path(tmp)
        pkg_dir = stage_root / f"RustLeague-{version}"
        lic_dir = pkg_dir / "licenses"
        lic_dir.mkdir(parents=True, exist_ok=True)

        _run(
            [
                sys.executable,
                "-I",
                "-X",
                "utf8",
                str(licenses_script),
                TARGET,
                str(lic_dir / "Rust-dependencies.txt"),
            ],
            cwd=repo,
        )
        shutil.copy2(std_copyright, lic_dir / "Rust-standard-library.html")
        shutil.copy2(repo / "crates" / "app" / "assets" / "SmileySans-LICENSE.txt", lic_dir / "SmileySans-OFL.txt")
        shutil.copy2(
            repo / "vendor" / "gpui_renderer_d3d11" / "LICENSE-APACHE",
            lic_dir / "gpui-LICENSE-APACHE.txt",
        )
        shutil.copy2(repo / "LICENSE", pkg_dir / "LICENSE")
        shutil.copy2(repo / "THIRD_PARTY_NOTICES.md", pkg_dir / "THIRD_PARTY_NOTICES.md")
        shutil.copy2(built_exe, pkg_dir / "RustLeague.exe")

        # 第二遍路径脱敏校验：检查整个打包目录
        _run([sys.executable, "-I", "-X", "utf8", str(check_script), str(pkg_dir), *check_words], cwd=repo)

        create_zip_from_root(stage_root, zip_path)

    zip_sha256 = write_sha256sums(zip_path, sums_path)
    print(f"Packaged: {zip_path}")
    print(f"SHA-256:  {zip_sha256}")
    print(f"Sums:     {sums_path}")

    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as fh:
            fh.write(f"version={version}\n")
            fh.write(f"zip_name={zip_path.name}\n")
            fh.write(f"zip_path={zip_path}\n")
            fh.write(f"sha256={zip_sha256}\n")
            fh.write(f"sha256sums_path={sums_path}\n")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
