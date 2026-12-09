#!/usr/bin/env bash
# Build a release Ad Hoc IPA and put it in a local folder served for OTA install.
# Usage: scripts/publish-adhoc.sh <dist-dir> <https-base-url> [more base urls...]
# One page + manifest per base URL (an itms-services manifest names one host):
#   each base URL's path decides where its files go under <dist-dir>, e.g.
#   https://host.ts.net:8448      -> <dist>/index.html, manifest.plist, ipa, icon
#   https://mac.mesh:8448/mesh    -> <dist>/mesh/...  (same local server, other host)
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/xcode-env.sh
DIST="$1"; shift; BASES=("$@")
scripts/build-xcframework.sh release
cd ios
BUILD=$(git rev-list --count HEAD)
xcodegen generate >/dev/null
rm -rf build/Nosnya.xcarchive build/export
xcodebuild -project Nosnya.xcodeproj -scheme Nosnya -configuration Release -destination 'generic/platform=iOS' \
  -archivePath build/Nosnya.xcarchive CURRENT_PROJECT_VERSION="$BUILD" archive -allowProvisioningUpdates -quiet
cat > build/ExportAdHoc.plist <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>method</key><string>release-testing</string>
<key>signingStyle</key><string>automatic</string>
<key>thinning</key><string>&lt;none&gt;</string>
</dict></plist>
P
xcodebuild -exportArchive -archivePath build/Nosnya.xcarchive -exportPath build/export \
  -exportOptionsPlist build/ExportAdHoc.plist -allowProvisioningUpdates -quiet
VER=$(/usr/libexec/PlistBuddy -c 'Print :ApplicationProperties:CFBundleShortVersionString' build/Nosnya.xcarchive/Info.plist)
REV=$(git rev-parse --short HEAD)
mkdir -p "$DIST"
# every release gets a new app version (MARKETING_VERSION in ios/project.yml)
if [ -f "$DIST/versions.txt" ] && grep -q "^$VER " "$DIST/versions.txt" && [ "${ALLOW_SAME_VERSION:-}" != 1 ]; then
  echo "version $VER was already published; bump MARKETING_VERSION in ios/project.yml" >&2
  exit 1
fi
rm -f "$DIST"/Nosnya-*.ipa "$DIST/Nosnya.ipa"
cp build/export/Nosnya.ipa "$DIST/Nosnya-$BUILD.ipa"
sips -Z 192 ../design/icon/kojira/fukidashineko.png --out "$DIST/icon.png" >/dev/null
write_page() {  # $1 = base url, $2 = output dir
BASE="$1"; OUT="$2"; mkdir -p "$OUT"
cat > "$OUT/manifest.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>items</key><array><dict>
<key>assets</key><array><dict><key>kind</key><string>software-package</string><key>url</key><string>$BASE/Nosnya-$BUILD.ipa</string></dict></array>
<key>metadata</key><dict><key>bundle-identifier</key><string>io.kojira.nosnya</string><key>bundle-version</key><string>$VER</string><key>kind</key><string>software</string><key>title</key><string>のすにゃ</string></dict>
</dict></array></dict></plist>
P
cat > "$OUT/index.html" <<P
<!doctype html><html lang="ja"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>のすにゃ</title>
<style>body{font-family:-apple-system,sans-serif;background:#0B0C0F;color:#ECEEF2;text-align:center;padding:60px 24px}
.i{width:96px;height:96px;border-radius:28px;background:linear-gradient(135deg,#8B7CFF,#3DD6C4);margin:0 auto;display:grid;place-items:center;font-size:52px;font-weight:900;color:#fff}
a.b{display:block;margin:36px auto 0;max-width:320px;padding:16px;border-radius:14px;background:#8B7CFF;color:#fff;font-weight:700;text-decoration:none;font-size:18px}
p{color:#9AA1AE;font-size:14px;line-height:1.6}</style></head><body>
<img src="$BASE/icon.png" style="width:96px;height:96px;border-radius:22px"><h1>のすにゃ</h1><p>開発版 $VER（build $BUILD、$REV）<br>$(date '+%Y-%m-%d %H:%M:%S')</p>
<a class="b" href="itms-services://?action=download-manifest&amp;url=$(python3 -c "import urllib.parse,sys;print(urllib.parse.quote(sys.argv[1],safe=''))" "$BASE/manifest.plist")">インストール</a>
<p>Ad Hoc 署名です。登録済みの端末にだけ入ります。</p></body></html>
P
}
for b in "${BASES[@]}"; do
  b="${b%/}"
  sub=$(python3 -c "import sys,urllib.parse;print(urllib.parse.urlparse(sys.argv[1]).path.strip('/'))" "$b")
  out="$DIST${sub:+/$sub}"
  mkdir -p "$out"
  if [ "$out" != "$DIST" ]; then
    rm -f "$out"/Nosnya-*.ipa
    ln -f "$DIST/Nosnya-$BUILD.ipa" "$out/" && cp "$DIST/icon.png" "$out/"
  fi
  write_page "$b" "$out"
done
echo "$VER build $BUILD $REV $(date '+%Y-%m-%d %H:%M')" >> "$DIST/versions.txt"
echo "published $VER build $BUILD ($REV) to $DIST"
