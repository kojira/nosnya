#!/usr/bin/env bash
# Whom a reply notifies, as chosen on Android (android/ReplyChoiceTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/ReplyChoice.kt android/ReplyChoiceTests/*.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
