#!/usr/bin/env bash
# Android counterpart of scripts/check.sh: core for Android (clippy clean),
# then the app build and Android lint. Kotlin and lint warnings fail the run
# (allWarningsAsErrors / warningsAsErrors in android/app/build.gradle.kts).
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/android-env.sh
echo "== license list (scripts/licenses.py android)"
[ -f android/local.properties ] || echo "sdk.dir=$ANDROID_HOME" > android/local.properties
scripts/licenses.py android --check
echo "== push rules (scripts/push-rules-test-android.sh)"
scripts/push-rules-test-android.sh
echo "== paste rules (scripts/paste-image-test-android.sh)"
scripts/paste-image-test-android.sh
echo "== picture grid (scripts/media-grid-test-android.sh)"
scripts/media-grid-test-android.sh
echo "== emoji from a drawing (scripts/draw-emoji-test-android.sh)"
scripts/draw-emoji-test-android.sh
echo "== history window (scripts/history-window-test-android.sh)"
scripts/history-window-test-android.sh
echo "== saved files (scripts/saved-file-test-android.sh)"
scripts/saved-file-test-android.sh
echo "== posts on screen (scripts/shown-posts-test-android.sh)"
scripts/shown-posts-test-android.sh
echo "== whom a reply notifies (scripts/reply-choice-test-android.sh)"
scripts/reply-choice-test-android.sh
echo "== revocation lists (scripts/revocation-list-test-android.sh)"
scripts/revocation-list-test-android.sh
echo "== clippy for Android (no warnings)"
(cd core && ndk_cargo clippy --lib --quiet -- -D warnings)
echo "== core for Android (debug) + Kotlin bindings"
scripts/build-android-core.sh debug >/dev/null
echo "== assembleDebug + lint"
cd android
LOG=$(mktemp)
./gradlew assembleDebug lint --quiet > "$LOG" 2>&1 || { cat "$LOG"; echo "== FAILED: Android build or lint"; exit 1; }
# the compiler's own warnings (w:) would already fail the build; this catches any other noise
if grep -E "^w: |warning:" "$LOG" | grep -q .; then
  grep -E "^w: |warning:" "$LOG"; echo "== FAILED: warnings"; exit 1
fi
rm -f "$LOG"
echo "== OK"
