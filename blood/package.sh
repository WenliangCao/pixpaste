#!/bin/sh
# Builds build/Pixpaste Blood.app, signed so that the permissions it is given last.
set -eu
cd "$(dirname "$0")"
app="build/Pixpaste Blood.app"
mkdir -p "$app/Contents/MacOS"
blood build app.main -o "$app/Contents/MacOS/PixpasteBlood" --lto thin --opt 3
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>PixpasteBlood</string>
  <key>CFBundleIdentifier</key><string>io.pixpaste.blood</string>
  <key>CFBundleName</key><string>Pixpaste Blood</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.2.1</string>
  <key>CFBundleVersion</key><string>3</string>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleLocalizations</key><array><string>zh-Hans</string><string>en</string></array>
  <key>LSMinimumSystemVersion</key><string>15.2</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --options runtime --sign "Apple Development" "$app"
