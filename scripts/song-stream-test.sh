#!/usr/bin/env bash
# Song playback ring under main-thread stalls (ios/SongStreamTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
clang -c -O2 -Wall -Werror ios/Nosnya/SongRing.c -o "$OUT/SongRing.o"
swiftc -O -warnings-as-errors -import-objc-header ios/Nosnya/SongRing.h \
  ios/Nosnya/SongStream.swift ios/SongStreamTests/main.swift "$OUT/SongRing.o" -o "$OUT/song-stream-test"
"$OUT/song-stream-test"
