#!/usr/bin/env bash
# Build "Shenava Dictation.app" and a .dmg from target/release.
# Usage: ARCH=arm64|x86_64 VERSION=x.y.z packaging/macos/build.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
: "${ARCH:?}" "${VERSION:?}"

rm -rf dist
app="dist/root/Shenava Dictation.app"
mkdir -p "$app/Contents/MacOS"
cp target/release/shenava-dict target/release/shenava-dict-gui "$app/Contents/MacOS/"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
# Ad-hoc signature: no Apple Developer ID, so the app is not notarized.
codesign --force --deep --sign - "$app"
ln -s /Applications dist/root/Applications
cp LICENSE dist/root/LICENSE.txt
hdiutil create -volname "Shenava Dictation" -srcfolder dist/root -ov -format UDZO \
    "dist/shenava-dict-$VERSION-macos-$ARCH.dmg"
rm -rf dist/root
