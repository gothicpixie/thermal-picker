#!/bin/sh
# Builds the apps to hand out, into dist/:
#
#     tools/package.sh mac        dist/Thermal Picker.app    (on a Mac)
#     tools/package.sh windows    dist/Thermal Picker.exe    (needs mingw-w64)
set -eu
cd "$(dirname "$0")/.."
target_dir=${CARGO_TARGET_DIR:-target}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist

case "${1:-}" in
mac)
    cargo build --release
    app="dist/Thermal Picker.app"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$target_dir/release/thermal-picker" "$app/Contents/MacOS/"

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
    <key>CFBundleIdentifier</key><string>local.thermal-picker</string>
    <key>CFBundleExecutable</key><string>thermal-picker</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSCameraUsageDescription</key>
    <string>Takes photos with the thermal camera plugged into this Mac.</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
    codesign --force --sign - "$app"
    ;;
windows)
    cargo build --release --target x86_64-pc-windows-gnu
    cp "$target_dir/x86_64-pc-windows-gnu/release/thermal-picker.exe" "dist/Thermal Picker.exe"
    ;;
*)
    sed -n '2,6p' "$0"
    exit 1
    ;;
esac
