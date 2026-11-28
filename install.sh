#!/usr/bin/env bash
# thisismade MAIL-1 – Installer für Ubuntu 26.04 LTS und Debian 13
#
#   bash install.sh
#
# Reihenfolge:
#   1. Liegt eine passende .deb-Datei neben diesem Skript (oder in dist/), wird sie installiert.
#   2. Sonst wird das neueste Release von GitHub geladen (privates Repository: per `gh`,
#      vorher einmal `gh auth login`).
#   3. Im Quellordner mit Rust/cargo wird das Paket selbst gebaut.
set -euo pipefail

REPO="zc7ryr6ms4-eng/thisismade-MAIL-1"
PKG=thisismade-mail-1
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
HERE="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || echo .)"

if ! command -v apt-get >/dev/null; then
  echo "Dieses Skript ist für Ubuntu/Debian (apt) gedacht." >&2
  exit 1
fi
ARCH="$(dpkg --print-architecture)"
ID="$(. /etc/os-release; echo "$ID")"
case "$ID" in
  ubuntu) FLAVOR=ubuntu ;;
  debian) FLAVOR=debian ;;
  *) FLAVOR=ubuntu; echo "Hinweis: $ID wird wie Ubuntu behandelt." ;;
esac

pick() { ls "$@" 2>/dev/null | sort -V | tail -1 || true; }
DEB="$(pick "$HERE"/${PKG}_*_${FLAVOR}*_"$ARCH".deb "$HERE"/dist/${PKG}_*_${FLAVOR}*_"$ARCH".deb)"

if [[ -z "$DEB" ]] && command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  echo "==> Lade neuestes Release von github.com/$REPO"
  gh release download --repo "$REPO" --pattern "${PKG}_*_${FLAVOR}*_${ARCH}.deb" --dir "$TMP" --clobber || true
  DEB="$(pick "$TMP"/*.deb)"
fi

if [[ -z "$DEB" ]]; then
  URL="$(wget -qO- "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null \
        | grep -o "\"browser_download_url\": *\"[^\"]*_${FLAVOR}[^\"]*_${ARCH}\.deb\"" | head -1 | cut -d'"' -f4 || true)"
  if [[ -n "$URL" ]]; then
    DEB="$TMP/$(basename "$URL")"
    wget -q --show-progress -O "$DEB" "$URL"
  fi
fi

if [[ -z "$DEB" && -f "$HERE/build-deb.sh" && -f "$HERE/Cargo.toml" ]] && command -v cargo >/dev/null; then
  echo "==> Baue Paket aus dem Quellordner"
  sudo apt-get install -y libgtk-4-dev libwebkitgtk-6.0-dev libssl-dev libdbus-1-dev pkg-config librsvg2-bin
  bash "$HERE/build-deb.sh"
  DEB="$(pick "$HERE"/dist/${PKG}_*_"$ARCH".deb)"
fi

if [[ -z "$DEB" ]]; then
  cat >&2 <<MSG
Kein Paket gefunden. Das Repository ist privat – so geht es:
  • .deb aus dem GitHub-Release herunterladen und doppelt anklicken, oder
  • einmal  gh auth login  ausführen und dieses Skript erneut starten.
MSG
  exit 1
fi

echo "==> Installiere $(basename "$DEB") (fragt nach deinem Passwort)"
cp "$DEB" "$TMP/pkg.deb"
chmod 644 "$TMP/pkg.deb"
sudo apt-get update -qq || true
sudo apt-get install -y "$TMP/pkg.deb"

echo
echo "Fertig! „thisismade MAIL-1“ findest du jetzt in der GNOME-Übersicht."
echo "Im Terminal: $PKG   (Beispieldaten: $PKG --demo)"
