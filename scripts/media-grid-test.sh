#!/usr/bin/env bash
# Columns and height of a post's pictures (ios/MediaGridTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/MediaGridLayout.swift ios/MediaGridTests/main.swift -o "$OUT/media-grid-test"
"$OUT/media-grid-test"
