#!/usr/bin/env bash
# Which published songs the studio can edit (ios/StudioScoreTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/StudioScore.swift ios/StudioScoreTests/main.swift -o "$OUT/studio-score-test"
"$OUT/studio-score-test"
