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
# bindings come from the host library, as in build-xcframework.sh: release strips the
# Android .so, and with it the UniFFI metadata bindgen reads
(cd core && cargo build -q $FLAG --lib)
HOSTLIB=$(ls core/target/$PROFILE/libnosnya_core.dylib 2>/dev/null || ls core/target/$PROFILE/libnosnya_core.so)
rm -rf "$KT" && mkdir -p "$KT"
(cd core && cargo run -q --features bindgen-cli --bin uniffi-bindgen -- \
  generate --library "../$HOSTLIB" --config ../android/uniffi.toml --language kotlin --no-format --out-dir "../$KT")
[ -s "$KT/uniffi/nosnya_core/nosnya_core.kt" ] || { echo "no Kotlin bindings generated" >&2; exit 1; }
echo "built $JNI/arm64-v8a/libnosnya_core.so and $KT ($PROFILE)"
