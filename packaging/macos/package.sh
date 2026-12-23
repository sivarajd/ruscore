#!/usr/bin/env bash
# Make the .dmg: packaging/macos/package.sh PROGRAM NOTICES.html OUTPUT_FOLDER
set -euo pipefail
program=$1 notices=$2 out=$3
here=$(cd "$(dirname "$0")/../.." && pwd)
version=$("$program" --version | cut -d' ' -f2)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
contents=$work/RuScore.app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources" "$out"
cp "$program" "$contents/MacOS/ruscore"
sed "s/@VERSION@/$version/" "$here/packaging/macos/Info.plist" >"$contents/Info.plist"
cp "$here/crates/ruscore/assets/icon.icns" "$contents/Resources/icon.icns"
cp "$here/LICENSE" "$contents/Resources/LICENSE.txt"
cp "$notices" "$contents/Resources/THIRD-PARTY-LICENSES.html"
plutil -lint "$contents/Info.plist"
# Signed without an identity: Apple's certificate costs money, and Macs with Apple chips refuse
# programs with no signature at all.
codesign --force --sign - "$work/RuScore.app"
codesign --verify --strict "$work/RuScore.app"
cp "$here/packaging/README.txt" "$here/LICENSE" "$notices" "$work"
mv "$work/LICENSE" "$work/LICENSE.txt"
[ "$(basename "$notices")" = THIRD-PARTY-LICENSES.html ] || mv "$work/$(basename "$notices")" "$work/THIRD-PARTY-LICENSES.html"
ln -s /Applications "$work/Applications"
hdiutil create -quiet -volname RuScore -srcfolder "$work" -format UDZO -ov "$out/RuScore-$version-macos-arm64.dmg"
