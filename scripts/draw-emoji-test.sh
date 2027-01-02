#!/usr/bin/env bash
# The picture of an emoji made from a drawing: margins, paper, pixel art (ios/DrawEmojiTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/DrawEmoji.swift ios/DrawEmojiTests/main.swift -o "$OUT/draw-emoji-test"
"$OUT/draw-emoji-test"
