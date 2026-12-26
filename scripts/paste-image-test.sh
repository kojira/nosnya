#!/usr/bin/env bash
# What a paste into a post's text field attaches (ios/PasteImageTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/PastedImages.swift ios/PasteImageTests/main.swift -o "$OUT/paste-image-test"
"$OUT/paste-image-test"
