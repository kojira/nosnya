#!/usr/bin/env bash
# Rows that come in between, and which ones a full list lets go (ios/HistoryWindowTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/HistoryWindow.swift ios/HistoryWindowTests/main.swift -o "$OUT/history-window-test"
"$OUT/history-window-test"
