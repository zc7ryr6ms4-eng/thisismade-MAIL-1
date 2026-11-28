#!/usr/bin/env bash
# Baut auf macOS (Apple Silicon) aus dem Release-Binary:
#   dist/thisismade MAIL-1.app
#   dist/thisismade-mail-1_<version>_macos_<arch>.dmg
#   dist/thisismade-mail-1_<version>_macos_<arch>.pkg
#
# Voraussetzung: brew install gtk4 pkg-config dylibbundler librsvg
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
BIN=thisismade-mail-1
APP_ID=io.github.thisismade.mail1
NAME="thisismade MAIL-1"
ARCH="$(uname -m)"
BREW="$(brew --prefix)"

[[ -x target/release/$BIN ]] || cargo build --release

rm -rf dist/macos && mkdir -p dist/macos
APP="dist/macos/$NAME.app"
C="$APP/Contents"
mkdir -p "$C/MacOS" "$C/Resources" "$C/Frameworks"
cp "target/release/$BIN" "$C/MacOS/$BIN"

# --- Icon (.icns)
ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  rsvg-convert -w $s -h $s data/$APP_ID.svg -o "$ICONSET/icon_${s}x${s}.png"
  rsvg-convert -w $((s*2)) -h $((s*2)) data/$APP_ID.svg -o "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$C/Resources/AppIcon.icns"

# --- Info.plist
cat > "$C/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>de</string>
  <key>CFBundleExecutable</key><string>$BIN</string>
  <key>CFBundleIdentifier</key><string>$APP_ID</string>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>© 2026 thisismade · BSD-3-Clause</string>
</dict>
</plist>
PLIST

# --- GTK-Bibliotheken ins Bundle kopieren und Pfade umschreiben
dylibbundler -od -b -cd -ns \
  -x "$C/MacOS/$BIN" \
  -d "$C/Frameworks/" \
  -p "@executable_path/../Frameworks/" \
  -s "$BREW/lib"

# --- GTK-Laufzeitdaten (GSettings-Schemas, Icons)
SHARE="$C/Resources/share"
mkdir -p "$SHARE/glib-2.0/schemas" "$SHARE/icons/hicolor/256x256/apps" "$SHARE/icons/hicolor/512x512/apps"
cp "$BREW"/share/glib-2.0/schemas/*.xml "$SHARE/glib-2.0/schemas/" 2>/dev/null || true
glib-compile-schemas "$SHARE/glib-2.0/schemas"
[[ -f "$BREW/share/icons/hicolor/index.theme" ]] && cp "$BREW/share/icons/hicolor/index.theme" "$SHARE/icons/hicolor/"
rsvg-convert -w 256 -h 256 data/$APP_ID.svg -o "$SHARE/icons/hicolor/256x256/apps/$APP_ID.png"
rsvg-convert -w 512 -h 512 data/$APP_ID.svg -o "$SHARE/icons/hicolor/512x512/apps/$APP_ID.png"

# --- Ad-hoc-Signatur (nötig auf Apple Silicon, nachdem dylibbundler die Bibliotheken geändert hat)
find "$C/Frameworks" -name "*.dylib" -exec codesign --force --sign - {} \;
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

# --- DMG (App + Verknüpfung zu „Programme“)
STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Programme"
cp packaging/macos/LIESMICH.txt "$STAGE/LIESMICH.txt"
DMG="dist/${BIN}_${VERSION}_macos_${ARCH}.dmg"
rm -f "$DMG"
hdiutil create -volname "$NAME" -srcfolder "$STAGE" -ov -format UDZO "$DMG"

# --- PKG (installiert nach /Programme)
PKGROOT="$(mktemp -d)"
mkdir -p "$PKGROOT/Applications"
cp -R "$APP" "$PKGROOT/Applications/"
COMP="$(mktemp -d)/component.pkg"
pkgbuild --root "$PKGROOT" --identifier "$APP_ID" --version "$VERSION" --install-location / "$COMP"
PKG="dist/${BIN}_${VERSION}_macos_${ARCH}.pkg"
productbuild --package "$COMP" "$PKG"

ls -la dist
echo "Gebaut: $DMG und $PKG"
