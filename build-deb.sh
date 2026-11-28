#!/usr/bin/env bash
# Baut das Paket dist/thisismade-mail-1_<version>_<distro>_<arch>.deb
#
#   bash build-deb.sh            # Distribution wird erkannt (ubuntu26.04, debian13, …)
#   DISTRO=debian13 bash build-deb.sh
#
# Voraussetzung: cargo, libgtk-4-dev, libssl-dev, libdbus-1-dev, pkg-config
set -euo pipefail
cd "$(dirname "$0")"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
PKG=thisismade-mail-1
APP_ID=io.github.thisismade.mail1
ARCH="$(dpkg --print-architecture)"
if [[ -z "${DISTRO:-}" ]]; then
  DISTRO="$(. /etc/os-release; echo "${ID}${VERSION_ID}")"
fi

if [[ ! -x target/release/$PKG || "${REBUILD:-1}" == 1 ]]; then
  cargo build --release --locked 2>/dev/null || cargo build --release
fi

ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT
chmod 755 "$ROOT"

install -d "$ROOT/DEBIAN" "$ROOT/usr/bin" "$ROOT/usr/share/applications" "$ROOT/usr/share/metainfo" \
           "$ROOT/usr/share/icons/hicolor/scalable/apps" "$ROOT/usr/share/doc/$PKG"
for s in 48 128 256 512; do install -d "$ROOT/usr/share/icons/hicolor/${s}x${s}/apps"; done

install -m755 "target/release/$PKG" "$ROOT/usr/bin/$PKG"
install -m644 data/$APP_ID.desktop "$ROOT/usr/share/applications/"
install -m644 data/$APP_ID.metainfo.xml "$ROOT/usr/share/metainfo/"
install -m644 data/$APP_ID.svg "$ROOT/usr/share/icons/hicolor/scalable/apps/"
if command -v rsvg-convert >/dev/null; then
  for s in 48 128 256 512; do
    rsvg-convert -w $s -h $s data/$APP_ID.svg -o "$ROOT/usr/share/icons/hicolor/${s}x${s}/apps/$APP_ID.png"
  done
fi
install -m644 LICENSE "$ROOT/usr/share/doc/$PKG/copyright"

SIZE=$(du -sk "$ROOT/usr" | cut -f1)
cat > "$ROOT/DEBIAN/control" <<CTRL
Package: $PKG
Version: $VERSION
Section: mail
Priority: optional
Architecture: $ARCH
Installed-Size: $SIZE
Maintainer: thisismade <noreply@github.com>
Homepage: https://github.com/zc7ryr6ms4-eng/thisismade-MAIL-1
Depends: libc6, libgtk-4-1 (>= 4.12), libwebkitgtk-6.0-4, libglib2.0-0t64 | libglib2.0-0, libcairo2, libpango-1.0-0, libgdk-pixbuf-2.0-0, libssl3t64 | libssl3, libdbus-1-3, ca-certificates
Recommends: gnome-keyring, fonts-inter, fonts-dejavu-core
Description: E-Mail-Programm im thisismade-Design (Rust, GTK4)
 thisismade MAIL-1 ist ein E-Mail-Programm für GNOME. Aufbau wie Apple
 Mail (Postfächer, Liste, Leseansicht), gestaltet wie die Gerätefront des
 thisismade CDP-2 mit rotem LED-Display. IMAP und SMTP, mehrere Konten,
 HTML-Mails mit Bildern, Anhänge, Schnellantwort, Passwörter im GNOME-Schlüsselbund.
CTRL

cat > "$ROOT/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null; then gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true; fi
if command -v update-desktop-database >/dev/null; then update-desktop-database -q /usr/share/applications || true; fi
POST
chmod 755 "$ROOT/DEBIAN/postinst"

mkdir -p dist
OUT="dist/${PKG}_${VERSION}_${DISTRO}_${ARCH}.deb"
dpkg-deb --root-owner-group -Zxz --build "$ROOT" "$OUT"
echo "Gebaut: $OUT"
