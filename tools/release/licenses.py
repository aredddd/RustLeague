"""把静态编进程序的 Rust 依赖和它们的许可原文写成一个文件。

用法：licenses.py <目标平台> <输出文件>，在仓库根目录跑。
许可原文直接取自各依赖的源码包。源码包没带的，按它声明的许可附标准原文和作者。
出现名单以外的许可证就停下，由人看过再加。
"""
import json, pathlib, re, subprocess, sys

ACCEPTED = {
    "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib",
    "Unicode-3.0", "CDLA-Permissive-2.0",
}
NAMES = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense|authors)", re.I)
CODE = {".rs", ".py", ".toml", ".json"}


def allowed(expr):
    """AND 两边都要在名单里，OR 有一边在就行。"""
    tokens = re.findall(r"\(|\)|[^\s()/]+|/", expr)
    out = []
    for t in tokens:
        if t in "()":
            out.append(t)
        elif t in ("OR", "/"):
            out.append("or")
        elif t == "AND":
            out.append("and")
        elif t == "WITH":
            return allowed(re.sub(r"\S+\s+WITH\s+\S+", "WITH-exception", expr))
        else:
            out.append(str(t in ACCEPTED))
    return bool(eval(" ".join(out)))


def run(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


target, output = sys.argv[1:]
packages = {
    (p["name"], p["version"]): p
    for p in json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))["packages"]
}
tree = run("cargo", "tree", "--locked", "-p", "app", "--target", target, "-e", "normal", "--prefix", "none")
used = sorted({(n, v.lstrip("v")) for n, v in (line.split()[:2] for line in tree.splitlines() if line)})

root = pathlib.Path.cwd()
own = root / "crates"
standard = {
    "MIT": (root / "LICENSE").read_text().split("\n\n", 2)[2].strip(),
    "Apache-2.0": (root / "vendor/gpui_renderer_d3d11/LICENSE-APACHE").read_text().strip(),
}
texts, refused, listing = {}, [], []
for key in used:
    p = packages[key]
    where = pathlib.Path(p["manifest_path"]).parent
    if own in where.parents:
        continue
    label = f"{key[0]} {key[1]}"
    expr = p["license"] or ""
    if not expr or not allowed(expr):
        refused.append(f"{label}：{expr or '没写许可'}")
        continue
    listing.append(f"- {label}  {expr}  {p['repository'] or ''}".rstrip())
    # 子目录里也有，例如 ring 带的第三方代码；测试素材没编进去
    files = [
        f for f in sorted(where.rglob("*"))
        if f.is_file() and f.suffix.lower() not in CODE
        and "tests" not in (rel := f.relative_to(where).parts)
        and (NAMES.match(f.name) or len(rel) > 1 and NAMES.match(rel[-2]))
    ]
    found = [f.read_text(errors="replace").replace("\r\n", "\n").strip() for f in files]
    # 只有作者名单不算许可
    if not any(not f.name.lower().startswith("authors") for f in files):
        name = next((n for n in ("Apache-2.0", "MIT") if n in expr), None)
        if not name:
            refused.append(f"{label}：{expr}，源码包没带许可原文")
            continue
        # 作者里的邮箱不带出来
        who = "、".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"]) or f"{key[0]} 的作者"
        found.append(f"{label} 的作者：{who}\n源码包没带许可文件，下面是它声明的 {name} 的标准原文。\n\n{standard[name]}")
    for t in found:
        texts.setdefault(t, []).append(label)

if refused:
    sys.exit("这些依赖的许可要人看过：\n" + "\n".join(refused))
bar = "\n\n" + "=" * 80 + "\n"
with open(output, "w") as f:
    f.write(f"RustLeague 静态编入的 Rust 依赖，共 {len(listing)} 个，后面是许可原文\n\n" + "\n".join(listing))
    for t, who in texts.items():
        f.write(f"{bar}用于：{'、'.join(who)}\n\n{t}")
    f.write("\n")
print(f"{len(listing)} 个依赖，{len(texts)} 份许可原文")
