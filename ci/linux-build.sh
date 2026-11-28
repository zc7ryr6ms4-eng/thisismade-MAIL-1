#!/usr/bin/env bash
# Bauen, testen, Screenshot unter Wayland, .deb bauen und Installation prüfen.
# Läuft in GitHub Actions im Container (Ubuntu 26.04 bzw. Debian 13).
set -euxo pipefail
. /etc/os-release
echo "== $PRETTY_NAME · GTK $(pkg-config --modversion gtk4)"
export GSK_RENDERER=cairo LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1
# WebKit im Docker-Container: kein Namespace-Sandbox, kein GPU-Puffer (nur CI!)
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1

cargo build --release
cargo test --release

desktop-file-validate data/io.github.thisismade.mail1.desktop
appstreamcli validate --no-net data/io.github.thisismade.mail1.metainfo.xml || true

# IMAP-Selbsttest gegen echten Server (GreenMail-Dienst des Workflows)
if [[ -n "${IMAP_TEST:-}" ]]; then
  # Konto mit Umlaut-Passwort über die JSON-API anlegen (UTF-8 garantiert)
  if [[ -n "${MAIL1_SELFTEST_UMLAUT:-}" ]]; then
    U="${MAIL1_SELFTEST_UMLAUT%%:*}"; P="${MAIL1_SELFTEST_UMLAUT#*:}"
    for i in $(seq 1 30); do curl -sf http://greenmail:8080/api/service/readiness >/dev/null && break; sleep 1; done
    curl -sS -X POST -H 'Content-Type: application/json; charset=utf-8' \
      --data "{\"email\":\"$U@localhost\",\"login\":\"$U\",\"password\":\"$P\"}" \
      http://greenmail:8080/api/user; echo
  fi
  MAIL1_SELFTEST_IMAP="$IMAP_TEST" ./target/release/thisismade-mail-1
fi

# Wayland (wie GNOME 50): Weston headless
export XDG_RUNTIME_DIR="$(mktemp -d)"
chmod 700 "$XDG_RUNTIME_DIR"
weston --backend=headless --socket=wayland-mail1 --width=1700 --height=1100 &
WPID=$!
for i in $(seq 1 50); do [[ -S "$XDG_RUNTIME_DIR/wayland-mail1" ]] && break; sleep 0.2; done
SHOT="screenshot-${ID}${VERSION_ID}.png"
WAYLAND_DISPLAY=wayland-mail1 GDK_BACKEND=wayland MAIL1_SCREENSHOT="$PWD/$SHOT" \
  timeout 90 dbus-run-session -- ./target/release/thisismade-mail-1 --demo
kill $WPID || true

# Paket bauen und installieren
REBUILD=0 bash build-deb.sh
apt-get install -y ./dist/*.deb
thisismade-mail-1 --version
test -f /usr/share/applications/io.github.thisismade.mail1.desktop
test -f /usr/share/icons/hicolor/scalable/apps/io.github.thisismade.mail1.svg
# installiertes Programm unter X11/XWayland-Ersatz starten
MAIL1_SCREENSHOT="$PWD/installed-${ID}.png" timeout 90 \
  dbus-run-session -- xvfb-run -a -s "-screen 0 1700x1100x24" thisismade-mail-1 --demo
ls -la dist *.png

# Screenshot zusätzlich als Text ins Log (zum Ansehen ohne Artefakt-Download)
set +x
echo "B64BEGIN $SHOT"; base64 "$SHOT" | sed 's/^/B64 /'; echo "B64END"
