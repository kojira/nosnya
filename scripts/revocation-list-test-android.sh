#!/usr/bin/env bash
# The OS's certificate revocation check gives the same verdicts with RevocationListStore as without
# (android/RevocationListTests). Runs on the host; needs kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."
# the Kotlin half of rustls-platform-verifier is a copy; it must be the one of the crate
COPY=android/app/src/main/java/org/rustls/platformverifier/CertificateVerifier.kt
VERSION=$(grep -A1 '^name = "rustls-platform-verifier-android"' core/Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
grep -qF "rustls-platform-verifier-android $VERSION " "$COPY" || { echo "== FAILED: $COPY is not from rustls-platform-verifier-android $VERSION; update it and network_security_config.xml"; exit 1; }
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
kotlinc -Werror android/app/src/main/java/io/kojira/nosnya/RevocationListStore.kt android/RevocationListTests/main.kt -include-runtime -d "$OUT/test.jar"
java -jar "$OUT/test.jar"
