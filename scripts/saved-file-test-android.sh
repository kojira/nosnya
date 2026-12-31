#!/usr/bin/env bash
# Names and types of files saved to the photo library on Android (android/SavedFileTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/SavedFile.kt android/SavedFileTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
