#!/bin/zsh
# 出对外发布的包：build.sh，在 Mac 上跑。
# 产出 dist/RustLeague-<版本>-release.exe 和 dist/RustLeague-<版本>.zip，已经有同名文件就停下。
# 编译器会把源码路径写进程序，里面有用户名。这里全部换成中性路径，编完再逐字节查一遍。
set -euo pipefail
here=${0:A:h}
cd "$here/../.."
repo=$PWD
target=x86_64-pc-windows-msvc

[[ -f $HOME/.cargo/env ]] && source "$HOME/.cargo/env"
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
exe=dist/RustLeague-$version-release.exe
zip=dist/RustLeague-$version.zip
for f in $exe $zip; do
  [[ ! -e $f ]] || { echo "$f 已经有了，先挪走再出包"; exit 1; }
done

# 越靠后越优先，所以从大到小写
cargo_home=${CARGO_HOME:-$HOME/.cargo}
sysroot=$(rustc --print sysroot)
registry=($cargo_home/registry/src/*(/N))
maps=("$HOME=/home" "$cargo_home=/cargo" "$sysroot/lib/rustlib/src/rust=/rust")
for r in $registry; do maps+=("$r=/crates"); done
maps+=("$repo=/src")

# 设了这个变量，.cargo/config.toml 里的 rustflags 就不生效，所以静态运行库要再写一遍
flags=(-C target-feature=+crt-static)
# 不留调试信息的文件名
flags+=(-C link-arg=/DEBUG:NONE)
cl=()
for m in $maps; do
  flags+=(--remap-path-prefix "$m")
  # clang-cl 会读环境变量 CL，C 和 C++ 依赖都走它
  cl+=("\"/clang:-ffile-prefix-map=$m\"")
done
export CARGO_ENCODED_RUSTFLAGS=${(pj:\x1f:)flags}
export CL="${(j: :)cl}"
cargo xwin build --release --locked -p app --bin RustLeague --target $target -j4
unset CARGO_ENCODED_RUSTFLAGS CL

built=target/$target/release/RustLeague.exe
python3 -I "$here/check.py" $built "$HOME" "$repo" "$(id -un)"

# 静态编进去的依赖大多要求附上许可原文
box=$(mktemp -d)
trap 'rm -rf "$box"' EXIT
dir=$box/RustLeague-$version
mkdir -p "$dir/licenses"
python3 -I "$here/licenses.py" $target "$dir/licenses/Rust-dependencies.txt"
cp "$sysroot/share/doc/rust/COPYRIGHT-library.html" "$dir/licenses/Rust-standard-library.html"
cp crates/app/assets/SmileySans-LICENSE.txt "$dir/licenses/SmileySans-OFL.txt"
cp vendor/gpui_renderer_d3d11/LICENSE-APACHE "$dir/licenses/gpui-LICENSE-APACHE.txt"
cp LICENSE THIRD_PARTY_NOTICES.md "$dir/"
cp $built "$dir/RustLeague.exe"
python3 -I "$here/check.py" "$dir" "$HOME" "$repo" "$(id -un)"

mkdir -p dist
cp $built $exe
python3 -I - "$box" $zip <<'PY'
import pathlib, sys, zipfile
root = pathlib.Path(sys.argv[1])
with zipfile.ZipFile(sys.argv[2], "w", zipfile.ZIP_DEFLATED) as z:
    for f in sorted(root.rglob("*")):
        if f.is_file():
            z.write(f, f.relative_to(root))
PY
shasum -a 256 $exe $zip
