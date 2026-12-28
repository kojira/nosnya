#!/usr/bin/env bash
# When posts on screen are reported to the core on Android (android/ShownPostsTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/ShownPosts.kt android/ShownPostsTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
