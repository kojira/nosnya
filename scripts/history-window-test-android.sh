#!/usr/bin/env bash
# Rows that come in between, and which ones a full list lets go on Android (android/HistoryWindowTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/HistoryRows.kt android/HistoryWindowTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
