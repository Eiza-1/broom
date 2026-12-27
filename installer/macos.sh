#!/usr/bin/env bash
# Builds dist/Broom-<version>-macos.zip, one app for Apple silicon and Intel.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin
cargo build --release --locked --target x86_64-apple-darwin
app=dist/Broom.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist/icon.iconset
lipo -create -output "$app/Contents/MacOS/broom" target/{aarch64,x86_64}-apple-darwin/release/broom
for s in 16 32 128 256; do sips -z $s $s assets/icon.png --out "dist/icon.iconset/icon_${s}x${s}.png" > /dev/null; done
iconutil -c icns dist/icon.iconset -o "$app/Contents/Resources/icon.icns"
cp assets/fonts/*-OFL.txt "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Broom</string>
<key>CFBundleIdentifier</key><string>io.github.eiza-1.broom</string>
<key>CFBundleExecutable</key><string>broom</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
# A local signature lets Apple silicon run it. It isn't notarized.
codesign --force --sign - "$app"
ditto -c -k --keepParent "$app" "dist/Broom-$version-macos.zip"
rm -rf "$app" dist/icon.iconset
