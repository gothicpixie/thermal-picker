#!/bin/sh
# Builds the apps to hand out, into dist/:
#
#     tools/package.sh mac        dist/Thermal Picker.app    (on a Mac)
#     tools/package.sh windows    dist/Thermal Picker.exe    (on Windows, or with mingw-w64)
#     tools/package.sh ios        dist/ios/                  (needs Xcode and rustup)
#     tools/package.sh ios-simulator  dist/ios-simulator/    (the same, to try out)
#
# With rustup, one Mac app can run on both kinds of Mac:
#
#     MAC_TARGETS="aarch64-apple-darwin x86_64-apple-darwin" tools/package.sh mac
set -eu
cd "$(dirname "$0")/.."
target_dir=${CARGO_TARGET_DIR:-target}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist

# The desktop's Rust may be another one, without the parts for phones.
use_rustup() {
    PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
}

# licences <Rust target>...: what has to come with the app.
licences() {
    python=python3
    command -v python3 >/dev/null || python=python
    "$python" tools/licences.py "$@" >dist/THIRD-PARTY-LICENSES.txt
}

# ios <Rust target> <Xcode platform>: leaves an unsigned app in $app.
ios() {
    use_rustup
    export IPHONEOS_DEPLOYMENT_TARGET=16.0
    cargo build --release --target "$1"
    app="$app/Thermal Picker.app"
    rm -rf "$app"
    mkdir -p "$app"
    cp "$target_dir/$1/release/thermal-picker" "$app/"
    licences "$1"
    cp LICENSE dist/THIRD-PARTY-LICENSES.txt "$app/"
    sed "s/VERSION/$version/" ios/Info.plist >"$app/Info.plist"

    icon=$(mktemp -d)
    set="$icon/Icon.xcassets/AppIcon.appiconset"
    mkdir -p "$set"
    cp assets/icon_ios.png "$set/icon.png"
    cat >"$set/Contents.json" <<JSON
{
    "images": [
        {"filename": "icon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"}
    ],
    "info": {"author": "xcode", "version": 1}
}
JSON
    xcrun actool "$icon/Icon.xcassets" --compile "$app" --platform "$2" \
        --minimum-deployment-target $IPHONEOS_DEPLOYMENT_TARGET \
        --target-device iphone --target-device ipad \
        --app-icon AppIcon --output-partial-info-plist "$icon/icon.plist" >/dev/null
    /usr/libexec/PlistBuddy -c "Merge $icon/icon.plist" "$app/Info.plist"
    rm -r "$icon"
}

case "${1:-}" in
mac)
    export MACOSX_DEPLOYMENT_TARGET=11.0
    app="dist/Thermal Picker.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    if [ -n "${MAC_TARGETS:-}" ]; then
        use_rustup
        set --
        for target in $MAC_TARGETS; do
            cargo build --release --locked --target "$target"
            set -- "$@" "$target_dir/$target/release/thermal-picker"
        done
        lipo -create "$@" -output "$app/Contents/MacOS/thermal-picker"
        licences $MAC_TARGETS
    else
        cargo build --release --locked
        cp "$target_dir/release/thermal-picker" "$app/Contents/MacOS/"
        licences aarch64-apple-darwin
    fi
    cp LICENSE dist/THIRD-PARTY-LICENSES.txt "$app/Contents/Resources/"

    others=$(otool -L "$app/Contents/MacOS/thermal-picker" |
        awk '/^\t/ && $1 !~ /^\/(usr\/lib|System)\// { print $1 }')
    if [ -n "$others" ]; then
        echo "Other Macs do not have what the app needs: $others" >&2
        exit 1
    fi

    icons=$(mktemp -d)/icon.iconset
    mkdir "$icons"
    for size in 16 32 128 256; do
        sips -z $size $size assets/icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
        double=$((size * 2))
        sips -z $double $double assets/icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"
    rm -r "$(dirname "$icons")"

    cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Thermal Picker</string>
    <key>CFBundleIdentifier</key><string>com.github.gothicpixie.thermal-picker</string>
    <key>CFBundleExecutable</key><string>thermal-picker</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSCameraUsageDescription</key>
    <string>Takes photos with the thermal camera plugged into this Mac.</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
    codesign --force --sign - "$app"
    ;;
windows)
    if [ "${OS:-}" = Windows_NT ]; then
        target=x86_64-pc-windows-msvc
    else
        target=x86_64-pc-windows-gnu
    fi
    cargo build --release --locked --target "$target"
    cp "$target_dir/$target/release/thermal-picker.exe" "dist/Thermal Picker.exe"
    licences "$target"
    ;;
ios)
    app=dist/ios
    ios aarch64-apple-ios iphoneos
    ;;
ios-simulator)
    app=dist/ios-simulator
    ios aarch64-apple-ios-sim iphonesimulator
    codesign --force --sign - "$app"
    ;;
*)
    sed -n '2,13p' "$0"
    exit 1
    ;;
esac
