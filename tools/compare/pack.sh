#!/bin/zsh
# 编译并打包到 dist/RustLeague-compare.zip
set -euo pipefail
cd "${0:A:h}/../.."
url=https://github.com/GameTechDev/PresentMon/releases/download/v2.6.1/PresentMon-2.6.1-x64.exe
sha=809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a
license=https://raw.githubusercontent.com/GameTechDev/PresentMon/v2.6.1/LICENSE.txt

export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cargo xwin build --release -p compare --target x86_64-pc-windows-msvc -j4

box=$(mktemp -d)
trap 'rm -rf "$box"' EXIT
dir="$box/RustLeague-compare"
mkdir "$dir"
curl -fsSL "$url" -o "$dir/PresentMon-2.6.1-x64.exe"
echo "$sha  $dir/PresentMon-2.6.1-x64.exe" | shasum -a 256 -c -
curl -fsSL "$license" -o "$dir/PresentMon-LICENSE.txt"
cp target/x86_64-pc-windows-msvc/release/compare.exe "$dir/"
# 记事本认得带标记的 UTF-8 和 CRLF
{ printf '\xef\xbb\xbf'; sed 's/$/\r/' tools/compare/用法.txt; } > "$dir/用法.txt"
mkdir -p dist
rm -f dist/RustLeague-compare.zip
# ditto 会带上苹果的附加文件，所以用 python
python3 -I - "$box" dist/RustLeague-compare.zip <<'PY'
import pathlib, sys, zipfile
root = pathlib.Path(sys.argv[1])
with zipfile.ZipFile(sys.argv[2], "w", zipfile.ZIP_DEFLATED) as z:
    for f in sorted(root.rglob("*")):
        if f.is_file():
            z.write(f, f.relative_to(root))
PY
shasum -a 256 dist/RustLeague-compare.zip
