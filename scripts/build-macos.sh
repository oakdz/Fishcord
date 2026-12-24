#!/usr/bin/env bash
# Build dist/Fishcord.app (Apple silicon + Intel) and zip it. Run on a Mac with Xcode's command
# line tools. Set SIGN_IDENTITY to a "Developer ID Application" name to sign with it; the default
# is an ad-hoc signature, which Apple silicon needs to run anything at all.
set -euo pipefail
cd "$(dirname "$0")/.."

[ "$(uname)" = Darwin ] || { echo "run this on a Mac" >&2; exit 1; }

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
IDENTITY="${SIGN_IDENTITY:--}"
APP="dist/Fishcord.app"
HELPER="$APP/Contents/Library/LoginItems/Fishcord Menu Bar.app"
export MACOSX_DEPLOYMENT_TARGET=11.0

rustup target add aarch64-apple-darwin x86_64-apple-darwin
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release -p fishcord --target "$target"
done

mkdir -p dist
rm -rf "$APP" dist/Fishcord-macos-universal.zip

# bundle DIR ID NAME EXTRA_PLIST
bundle() {
    mkdir -p "$1/Contents/MacOS" "$1/Contents/Resources"
    lipo -create -output "$1/Contents/MacOS/fishcord" \
        target/aarch64-apple-darwin/release/fishcord \
        target/x86_64-apple-darwin/release/fishcord
    cp assets/Fishcord.icns "$1/Contents/Resources/Fishcord.icns"
    cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key><string>fishcord</string>
	<key>CFBundleIdentifier</key><string>$2</string>
	<key>CFBundleName</key><string>$3</string>
	<key>CFBundleDisplayName</key><string>$3</string>
	<key>CFBundleIconFile</key><string>Fishcord</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$VERSION</string>
	<key>CFBundleVersion</key><string>$VERSION</string>
	<key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
	<key>NSHighResolutionCapable</key><true/>
	<!-- Only for macOS versions where Discord has to be started directly; see src/macos.rs. -->
	<key>NSMicrophoneUsageDescription</key><string>Discord, started by Fishcord, uses the microphone in calls.</string>
	<key>NSCameraUsageDescription</key><string>Discord, started by Fishcord, uses the camera in video calls.</string>
	$4
</dict>
</plist>
PLIST
    plutil -lint "$1/Contents/Info.plist"
}

bundle "$APP" io.github.oakdz.fishcord "Fishcord" ""
# The menu bar icon is its own app; see HELPER in src/macos.rs for why.
bundle "$HELPER" io.github.oakdz.fishcord.menubar "Fishcord Menu Bar" "<key>LSUIElement</key><true/>"
cp LICENSE THIRD_PARTY_LICENSES.md "$APP/Contents/Resources/"

# Inside out: the outer signature covers the helper's.
codesign --force --options runtime --sign "$IDENTITY" "$HELPER"
codesign --force --options runtime --sign "$IDENTITY" "$APP"
codesign --verify --strict --deep "$APP"
"$APP/Contents/MacOS/fishcord" --version

ditto -c -k --keepParent "$APP" dist/Fishcord-macos-universal.zip
echo "==> dist/Fishcord-macos-universal.zip"
