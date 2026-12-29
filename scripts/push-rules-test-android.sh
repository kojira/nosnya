#!/usr/bin/env bash
# The decisions of push notifications on Android (android/PushRulesTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/PushRules.kt android/PushRulesTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
