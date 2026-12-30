#!/usr/bin/env bash
# When the push settings are sent again (ios/PushRegistrationTests). Runs on the Mac host.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
swiftc -O -warnings-as-errors ios/Nosnya/PushRegistration.swift ios/PushRegistrationTests/main.swift -o "$OUT/push-registration-test"
"$OUT/push-registration-test"
