#!/usr/bin/env bash
# What a paste into a post's text field attaches on Android (android/PasteImageTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/PastedImages.kt android/PasteImageTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
