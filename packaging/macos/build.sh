#!/usr/bin/env bash
# build.sh <arm64 binary> <x86_64 binary> <output folder>
# Makes the disk image of $SILENE_BUILD_VERSION, for both kinds of Mac.
#
# Signed "ad hoc" unless APPLE_IDENTITY names a Developer ID certificate of the
# keychain. Notarised as well when APPLE_API_KEY_FILE, APPLE_API_KEY_ID and
# APPLE_API_ISSUER are set. See docs/dev/publier.md.
set -euo pipefail
arm=${1:?arm64 binary} intel=${2:?x86_64 binary} out=${3:?output folder}
version=${SILENE_BUILD_VERSION:?}
identity=${APPLE_IDENTITY:-}
work=$(mktemp -d)
app=$work/Silene.app
image=$out/silene-$version-macos-universal.dmg

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out"
lipo -create -output "$app/Contents/MacOS/silene" "$arm" "$intel"
sed "s/@VERSION@/$version/" packaging/macos/Info.plist >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp packaging/icons/silene.icns LICENSE NOTICE "$app/Contents/Resources/"

if [ -n "$identity" ]; then
    sign=(codesign --force --timestamp --sign "$identity")
else
    sign=(codesign --force --sign -)
fi
"${sign[@]}" --options runtime "$app"
codesign --verify --deep --strict --verbose=2 "$app"

ln -s /Applications "$work/Applications"
# It failed once on GitHub, on a commit that touched nothing of this.
for try in 1 2 3; do
    if hdiutil create -volname Silene -srcfolder "$work" -fs HFS+ -format UDZO -ov "$image"; then break; fi
    [ "$try" -lt 3 ]
    sleep 10
done
if [ -n "$identity" ]; then
    "${sign[@]}" "$image"
fi
if [ -n "${APPLE_API_KEY_FILE:-}" ]; then
    xcrun notarytool submit "$image" --wait --key "$APPLE_API_KEY_FILE" \
        --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER"
    xcrun stapler staple "$image"
fi
rm -rf "$work"
