#!/bin/bash
# Inspect a built .app, not the source plist. For distribution use the exported IPA's Payload.
set -euo pipefail
fail() { echo "push check: $*" >&2; exit 1; }
[[ $# == 3 ]] || fail 'usage: verify-push.sh app-path development|production|unsigned expected-hex-pubkey|disabled'
app=$1; mode=$2; expected=$3
case "$mode" in development|production|unsigned) ;; *) fail 'unknown signing mode';; esac
info="$app/Info.plist"
[[ $(plutil -extract CFBundleIdentifier raw "$info") == io.kojira.nosnya ]] || fail 'unexpected bundle id'
key=$(plutil -extract NosnyaPushPubkey raw "$info") || fail 'missing NosnyaPushPubkey setting'
if [[ $expected == disabled ]]; then
    [[ -z $key ]] || fail 'expected unconfigured app'
else
    [[ $expected =~ ^[a-f0-9]{64}$ && $key == "$expected" ]] || fail 'unexpected service public key'
fi
if [[ $mode == unsigned ]]; then
    echo 'push settings OK (unsigned: signature, entitlements and profile not checked)'
    exit 0
fi
codesign --verify --deep --strict "$app"
aps=$(codesign -d --entitlements - "$app" | plutil -extract aps-environment raw -)
[[ $aps == "$mode" ]] || fail 'unexpected signed aps-environment'
profile=$(security cms -D -i "$app/embedded.mobileprovision" | plutil -extract Entitlements.aps-environment raw -)
[[ $profile == "$mode" ]] || fail 'unexpected profile aps-environment'
echo "push settings, signature and profile OK ($mode)"
