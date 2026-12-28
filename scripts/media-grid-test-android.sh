#!/usr/bin/env bash
# Columns, sizes and number of squares of a post's picture grid on Android (android/MediaGridTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/MediaGridLayout.kt android/MediaGridTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
