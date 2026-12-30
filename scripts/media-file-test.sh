#!/usr/bin/env bash
# Kind and name of saved pictures and videos (ios/MediaFileTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/MediaFile.swift ios/MediaFileTests/main.swift -o "$OUT/media-file-test"
"$OUT/media-file-test"
