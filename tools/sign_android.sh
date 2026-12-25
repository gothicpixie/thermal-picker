#!/bin/sh
# Signs the Android app of a draft release with the project's own key, and swaps it
# for the one in the draft, whose key is thrown away:
#
#     ANDROID_KEYSTORE=file ANDROID_KEY_PASSWORD=... tools/sign_android.sh 0.9.0
#
# Phones only install an update that is signed with the same key as the app they have,
# so the key must never be lost, nor get into the repository.
set -eu
cd "$(dirname "$0")/.."
version=$1
: "${ANDROID_KEYSTORE:?Set it to the file with the key}"
: "${ANDROID_KEY_PASSWORD:?Set it to the password of the key}"
export ANDROID_KEY_PASSWORD
# Of the key that signed the first release.
expected=a7b2adba62819af1f4b65dc1e7987e84a413b9e22b896aa61e9c0a970bd6b31e
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
name=Thermal-Picker-$version-android
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ "$(gh release view "v$version" --json isDraft --jq .isDraft)" != true ]; then
    echo "Version $version is out already. Its files should not change." >&2
    exit 1
fi
gh release download "v$version" --dir "$work/files"
"$tools/apksigner" sign --ks "$ANDROID_KEYSTORE" --ks-pass env:ANDROID_KEY_PASSWORD \
    --v4-signing-enabled false --out "$work/files/$name.apk" "$work/files/$name-test.apk"
"$tools/zipalign" -c -P 16 4 "$work/files/$name.apk"
if ! "$tools/apksigner" verify --print-certs "$work/files/$name.apk" | grep -q "SHA-256 digest: $expected"; then
    echo "This is not the key of the earlier releases." >&2
    exit 1
fi

rm "$work/files/$name-test.apk" "$work/files/SHA256SUMS"
(cd "$work/files" && shasum -a 256 -- * >"$work/SHA256SUMS")
mkdir -p dist
cp "$work/files/$name.apk" dist/
gh release upload "v$version" "$work/files/$name.apk" "$work/SHA256SUMS" --clobber
gh release delete-asset "v$version" "$name-test.apk" --yes
