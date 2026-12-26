#!/usr/bin/env python3
"""Writes the Android emoji catalog asset from the iOS one (ios/Nosnya/EmojiCatalog.swift).

Output: android/app/src/main/assets/emoji_catalog.tsv
  "\t<category>" (a line starting with a tab) starts a category (the Japanese
  name iOS uses as its key),
  then one "<emoji>\t<search keywords>" line per emoji.
Run again after EmojiCatalog.swift changes.
"""
import pathlib
import re

root = pathlib.Path(__file__).resolve().parent.parent
src = (root / "ios/Nosnya/EmojiCatalog.swift").read_text(encoding="utf-8")
out = []
for line in src.splitlines():
    s = line.strip()
    m = re.fullmatch(r'\("([^"]+)", \[', s)
    if m:
        out.append("\t" + m.group(1))
        continue
    m = re.fullmatch(r'\("([^"]+)", "([^"]*)"\),', s)
    if m:
        out.append(m.group(1) + "\t" + m.group(2))
dest = root / "android/app/src/main/assets/emoji_catalog.tsv"
dest.parent.mkdir(parents=True, exist_ok=True)
dest.write_text("\n".join(out) + "\n", encoding="utf-8")
print(f"{dest.relative_to(root)}: {sum(1 for l in out if not l.startswith(chr(9)))} emoji in {sum(1 for l in out if l.startswith(chr(9)))} categories")
