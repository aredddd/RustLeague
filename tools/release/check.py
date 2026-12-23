#!/usr/bin/env python3
"""查文件里有没有本机路径。check.py <文件或文件夹> [不许出现的词…]

ASCII 和 UTF-16 两种写法都查，不分大小写，正反斜杠都算。
"""
import pathlib, re, sys

FIXED = ["/Users/", "\\Users\\"]


def words(given):
    out = set(FIXED)
    for w in given:
        # 太短的用户名会误伤，只当路径的一部分查，上面已经盖住
        if len(w) >= 5:
            out |= {w, w.replace("/", "\\")}
    return sorted(out)


def find(data, word):
    low = data.lower()
    for name, raw in (("ASCII", word.lower().encode()), ("UTF-16", word.lower().encode("utf-16-le"))):
        for hit in list(re.finditer(re.escape(raw), low))[:5]:
            around = data[max(0, hit.start() - 10) : hit.end() + 120]
            yield name, "".join(chr(b) if 32 <= b < 127 else "·" for b in around)


root = pathlib.Path(sys.argv[1])
files = [f for f in root.rglob("*") if f.is_file()] if root.is_dir() else [root]
bad = 0
for f in files:
    data = f.read_bytes()
    program = f.suffix == ".exe"
    # 程序里连调试文件的名字也不留
    for word in words(sys.argv[2:]) + ([".pdb"] if program else []):
        for name, text in find(data, word):
            bad += 1
            print(f"{f.name}：{name} 里有 {word}：{text}")
print("没查到本机路径" if not bad else f"查到 {bad} 处")
sys.exit(bool(bad))
