#!/usr/bin/env bash
# Build a release archive with a release Xcode and upload it to App Store
# Connect for TestFlight. The build can go to internal and external groups
# (external groups need Beta App Review once per version).
# Usage: scripts/publish-testflight.sh
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/xcode-env.sh
xcodebuild -version 2>/dev/null | sed -n 1p || true
scripts/build-xcframework.sh release
cd ios
BUILD=$(git rev-list --count HEAD)
xcodegen generate >/dev/null
rm -rf build/TF.xcarchive build/tf
xcodebuild -project Nosnya.xcodeproj -scheme Nosnya -configuration Release -destination 'generic/platform=iOS' \
  -archivePath build/TF.xcarchive CURRENT_PROJECT_VERSION="$BUILD" archive -allowProvisioningUpdates -quiet
TEAM=$(grep -m1 DEVELOPMENT_TEAM project.yml | awk '{print $2}')
cat > build/ExportTestFlight.plist <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>method</key><string>app-store-connect</string>
<key>destination</key><string>upload</string>
<key>signingStyle</key><string>automatic</string>
<key>teamID</key><string>$TEAM</string>
<key>manageAppVersionAndBuildNumber</key><false/>
<key>uploadSymbols</key><true/>
</dict></plist>
P
xcodebuild -exportArchive -archivePath build/TF.xcarchive -exportPath build/tf \
  -exportOptionsPlist build/ExportTestFlight.plist -allowProvisioningUpdates 2>&1 | grep -E "Upload|EXPORT|error|Progress 100" || true
# keep the archive (dSYM) to symbolicate crash reports later
ARCH="${NOSNYA_ARCHIVES:-$HOME/develop/nosnya-archives}"
mkdir -p "$ARCH" && rm -rf "$ARCH/$BUILD.xcarchive" && cp -R build/TF.xcarchive "$ARCH/$BUILD.xcarchive"
VER=$(/usr/libexec/PlistBuddy -c 'Print :ApplicationProperties:CFBundleShortVersionString' build/TF.xcarchive/Info.plist)
echo "uploaded $VER build $BUILD ($(git rev-parse --short HEAD)) to App Store Connect (TestFlight)"
