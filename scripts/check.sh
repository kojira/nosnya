#!/usr/bin/env bash
# Run before every merge: Rust tests, iOS simulator build. Exits non-zero on any failure.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/xcode-env.sh
xcodebuild -version 2>/dev/null | sed -n 1p || true
echo "== cargo test"
(cd core && cargo test --quiet 2>&1 | tail -3)
echo "== xcframework (debug)"
scripts/build-xcframework.sh debug >/dev/null
echo "== iOS build (simulator)"
cd ios
xcodegen generate >/dev/null
xcodebuild -project Nosnya.xcodeproj -scheme Nosnya -sdk iphonesimulator \
  -destination 'generic/platform=iOS Simulator' -configuration Debug build -quiet \
  CODE_SIGNING_ALLOWED=NO
echo "== OK"
