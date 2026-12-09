#!/usr/bin/env bash
# Build nosnya-core for iOS (device + simulator) and package it as an XCFramework
# with UniFFI Swift bindings. Usage: scripts/build-xcframework.sh [debug|release]
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/xcode-env.sh
PROFILE="${1:-release}"
FLAG=""; [ "$PROFILE" = release ] && FLAG="--release"
OUT=ios/Generated
LIB=libnosnya_core.a

export IPHONEOS_DEPLOYMENT_TARGET=17.0
(cd core
  cargo build $FLAG --target aarch64-apple-ios
  cargo build $FLAG --target aarch64-apple-ios-sim
  cargo build $FLAG   # host lib for bindgen
)
T=core/target
rm -rf "$OUT" && mkdir -p "$OUT/headers"
HOSTLIB=$(ls $T/$PROFILE/libnosnya_core.dylib 2>/dev/null || ls $T/$PROFILE/libnosnya_core.a)
(cd core && cargo run -q --features bindgen-cli --bin uniffi-bindgen -- \
  generate --library "../$HOSTLIB" --language swift --out-dir "../$OUT/bindings")
cp "$OUT/bindings/"*.h "$OUT/headers/"
cat "$OUT/bindings/"*.modulemap > "$OUT/headers/module.modulemap"
mkdir -p ios/Nosnya/Core
cp "$OUT/bindings/"*.swift ios/Nosnya/Core/
xcodebuild -create-xcframework \
  -library "$T/aarch64-apple-ios/$PROFILE/$LIB" -headers "$OUT/headers" \
  -library "$T/aarch64-apple-ios-sim/$PROFILE/$LIB" -headers "$OUT/headers" \
  -output "$OUT/NosnyaCore.xcframework" >/dev/null
echo "built $OUT/NosnyaCore.xcframework ($PROFILE)"
