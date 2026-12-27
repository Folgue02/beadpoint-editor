#!/bin/bash
# Builds dist/Beadpoint.app on a Mac, for the kind of Mac it runs on. The version
# comes from Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname)" = Darwin ] || { echo "This has to run on a Mac" >&2; exit 1; }
version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || { echo "No version found in Cargo.toml" >&2; exit 1; }

cargo build --release --locked -p cursor-app -p cursor-mcp

app="dist/Beadpoint.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/beadpoint target/release/beadpoint-mcp "$app/Contents/MacOS/"
cp LICENSE THIRD_PARTY_LICENSES.md "$app/Contents/Resources/"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
icons="$work/icon.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
    sips -z $size $size assets/icon.png --out "$icons/icon_${size}x$size.png" >/dev/null
    double=$((size * 2))
    sips -z $double $double assets/icon.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Beadpoint</string>
    <key>CFBundleDisplayName</key><string>Beadpoint</string>
    <key>CFBundleIdentifier</key><string>beadpoint.app</string>
    <key>CFBundleExecutable</key><string>beadpoint</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Signed for this Mac only. Sharing it needs an Apple developer account.
codesign --force --sign - "$app/Contents/MacOS/beadpoint-mcp"
codesign --force --sign - "$app"
echo "Built $app"
