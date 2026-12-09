# Sourced by the build scripts. Distribution builds must use a release Xcode
# (App Store Connect rejects beta SDKs). Picks the newest non-beta Xcode in
# /Applications unless DEVELOPER_DIR is set. Homebrew's rsync breaks
# xcodebuild -exportArchive ("--extended-attributes: unknown option"), so the
# system tools come first on PATH.
if [ -z "${DEVELOPER_DIR:-}" ]; then
  for x in /Applications/Xcode.app /Applications/Xcode_*.app; do
    case "$x" in *beta*) continue ;; esac
    if [ -d "$x/Contents/Developer" ]; then export DEVELOPER_DIR="$x/Contents/Developer"; break; fi
  done
fi
export PATH="/usr/bin:/bin:/usr/sbin:/sbin:$PATH"
