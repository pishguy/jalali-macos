#!/usr/bin/env bash
# Build a release binary and wrap it in a proper macOS .app bundle.
set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="Jalali Calendar"
APP_DIR="dist/${APP_NAME}.app"
BIN="jalali-menu-bar"

cargo build --release

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources/fonts"

cp "target/release/${BIN}" "$APP_DIR/Contents/MacOS/${BIN}"
# The fonts are embedded in the binary as well; shipping them in Resources
# lets AppKit register them at launch through ATSApplicationFontsPath.
cp resources/fonts/*.ttf "$APP_DIR/Contents/Resources/fonts/"
# App icon (generated from resources/AppIcon.svg, see the README).
cp resources/AppIcon.icns "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>fa</string>
    <key>CFBundleExecutable</key>
    <string>jalali-menu-bar</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>dev.jalali.menubar</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Jalali Calendar</string>
    <key>CFBundleDisplayName</key>
    <string>Jalali Calendar</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>ATSApplicationFontsPath</key>
    <string>fonts</string>
</dict>
</plist>
PLIST

plutil -lint "$APP_DIR/Contents/Info.plist" >/dev/null
# Ad-hoc signature keeps macOS happy for a locally built, non-distributed app.
codesign --force --sign - "$APP_DIR" >/dev/null

echo "Built: $APP_DIR"
