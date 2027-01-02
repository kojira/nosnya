#!/usr/bin/env bash
# Where a drawing goes in the picture of an emoji on Android (android/DrawEmojiTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/DrawEmoji.kt android/DrawEmojiTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
