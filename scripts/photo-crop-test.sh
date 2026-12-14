#!/usr/bin/env bash
# Photo crop and stamp geometry/export (ios/PhotoCropTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/PhotoCrop.swift ios/PhotoCropTests/main.swift -o "$OUT/photo-crop-test"
"$OUT/photo-crop-test"
