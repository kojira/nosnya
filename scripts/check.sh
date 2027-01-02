#!/usr/bin/env bash
# Run before every merge: Rust tests, iOS simulator build. Exits non-zero on any failure.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/xcode-env.sh
xcodebuild -version 2>/dev/null | sed -n 1p || true
echo "== license list (scripts/licenses.py ios)"
scripts/licenses.py ios --check
echo "== clippy (no warnings)"
(cd core && cargo clippy --all-targets --quiet -- -D warnings)
echo "== cargo test"
scripts/core-test.sh
echo "== song stream (main-thread stalls)"
scripts/song-stream-test.sh
echo "== photo crop (export geometry)"
scripts/photo-crop-test.sh
echo "== emoji from a drawing (margins, paper, pixel art)"
scripts/draw-emoji-test.sh
echo "== paste image (text or images)"
scripts/paste-image-test.sh
echo "== media grid (columns of pictures)"
scripts/media-grid-test.sh
echo "== history window (rows that come in between)"
scripts/history-window-test.sh
echo "== media file (kind and name of saved files)"
scripts/media-file-test.sh
echo "== push registration (when it is sent again)"
scripts/push-registration-test.sh
echo "== studio score (editable songs)"
scripts/studio-score-test.sh
echo "== xcframework (debug)"
scripts/build-xcframework.sh debug >/dev/null
echo "== iOS build (simulator)"
cd ios
xcodegen generate >/dev/null
# Swift warnings fail the build too (the AppIntents metadata note is Xcode's own, not ours)
# (a fresh build folder, so files not changed since the last build are checked too)
LOG=$(mktemp); DD=$(mktemp -d)
xcodebuild -project Nosnya.xcodeproj -scheme Nosnya -sdk iphonesimulator \
  -destination 'generic/platform=iOS Simulator' -configuration Debug build -quiet \
  -derivedDataPath "$DD" CODE_SIGNING_ALLOWED=NO > "$LOG" 2>&1 || { grep -E "error:" "$LOG" | sort -u; echo "== FAILED: iOS build"; rm -rf "$DD"; exit 1; }
rm -rf "$DD"
if grep -E "warning:|error:" "$LOG" | grep -v "appintentsmetadataprocessor" | grep -q .; then
  grep -E "warning:|error:" "$LOG" | grep -v "appintentsmetadataprocessor" | sort -u
  echo "== FAILED: Swift warnings or errors"; exit 1
fi
echo "== OK"
