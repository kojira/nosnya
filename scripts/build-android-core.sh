#!/usr/bin/env bash
# Build nosnya-core for Android (arm64-v8a) and generate the UniFFI Kotlin bindings.
# Usage: scripts/build-android-core.sh [debug|release]
# Output (git-ignored, like ios/Generated):
#   android/app/src/main/jniLibs/arm64-v8a/libnosnya_core.so
#   android/app/src/generated/kotlin/uniffi/nosnya_core/nosnya_core.kt
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/android-env.sh
PROFILE="${1:-release}"
FLAG=""; [ "$PROFILE" = release ] && FLAG="--release"
JNI=android/app/src/main/jniLibs
KT=android/app/src/generated/kotlin

(cd core && cargo ndk -t arm64-v8a -P 29 -o "../$JNI" build $FLAG --lib)
SO=core/target/aarch64-linux-android/$PROFILE/libnosnya_core.so
rm -rf "$KT" && mkdir -p "$KT"
(cd core && cargo run -q --features bindgen-cli --bin uniffi-bindgen -- \
  generate --library "../$SO" --config ../android/uniffi.toml --language kotlin --no-format --out-dir "../$KT")
echo "built $JNI/arm64-v8a/libnosnya_core.so and $KT ($PROFILE)"
