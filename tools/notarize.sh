#!/bin/sh
# Signs the Mac app of a draft release, so that it opens on any Mac without a
# warning, and swaps the ZIP file in the draft for a disk image:
#
#     DEVELOPER_ID="Developer ID Application: ..." NOTARY_PROFILE=name tools/notarize.sh 0.5.0
#
# Make the profile once with `xcrun notarytool store-credentials name`. With
# `--local` at the end it only makes the disk image, and sends nothing to anyone.
set -eu
cd "$(dirname "$0")/.."
version=$1
: "${DEVELOPER_ID:?Set it to a name from: security find-identity -v -p codesigning}"
name=Thermal-Picker-$version-mac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/disk" dist
image=dist/$name.dmg

if [ "${2:-}" = --local ]; then
    ditto "dist/Thermal Picker.app" "$work/disk/Thermal Picker.app"
else
    : "${NOTARY_PROFILE:?Set it to the name given to notarytool store-credentials}"
    if [ "$(gh release view "v$version" --json isDraft --jq .isDraft)" != true ]; then
        echo "Version $version is out already. Its files should not change." >&2
        exit 1
    fi
    gh release download "v$version" --dir "$work/files"
    ditto -x -k "$work/files/$name.zip" "$work/disk"
fi
app="$work/disk/Thermal Picker.app"

codesign --force --options runtime --timestamp --entitlements tools/mac.entitlements \
    --sign "$DEVELOPER_ID" "$app"
codesign --verify --strict --verbose=2 "$app"
ln -s /Applications "$work/disk/Applications"
rm -f "$image"
hdiutil create -quiet -volname "Thermal Picker" -srcfolder "$work/disk" -format UDZO "$image"
codesign --force --timestamp --sign "$DEVELOPER_ID" "$image"
echo "$image"
[ "${2:-}" != --local ] || exit 0

xcrun notarytool submit "$image" --keychain-profile "$NOTARY_PROFILE" --wait
xcrun stapler staple "$image"
spctl --assess --type open --context context:primary-signature --verbose=2 "$image"

rm "$work/files/$name.zip" "$work/files/SHA256SUMS"
cp "$image" "$work/files/"
(cd "$work/files" && shasum -a 256 -- * >"$work/SHA256SUMS")
gh release upload "v$version" "$image" "$work/SHA256SUMS" --clobber
gh release delete-asset "v$version" "$name.zip" --yes
