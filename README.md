# thisismade MAIL-1

<img src="data/icon-512.png" width="128" alt="thisismade MAIL-1 Icon">

E-Mail-Programm in Rust für Ubuntu/GNOME im thisismade-Design.

![Vorschau thisismade MAIL-1](docs/vorschau.jpg)

<details><summary>Echter Screenshot (Ubuntu 26.04 LTS, Wayland, automatisch von GitHub Actions erzeugt)</summary>

![Screenshot Ubuntu 26.04](docs/screenshot-ubuntu26.04.png)
</details>

## Installieren

Fertige Pakete liegen unter **Releases**:

- **Ubuntu 26.04 LTS:** `thisismade-mail-1_*_ubuntu26.04_amd64.deb` doppelt anklicken (oder `sudo apt install ./datei.deb`)
- **Debian 13:** `thisismade-mail-1_*_debian13_amd64.deb`
- **macOS 14+ (Apple Silicon):** `.dmg` öffnen und die App auf „Programme“ ziehen, oder den `.pkg`-Installer starten. Beim ersten Start Rechtsklick → „Öffnen“ (nicht notarisiert).
- Terminal (Ubuntu/Debian): `bash install.sh` – nutzt `gh`, weil das Repository privat ist.

Ohne Konto ausprobieren: `thisismade-mail-1 --demo`

## Funktionen

- Mehrere IMAP-Konten (SSL/TLS oder STARTTLS), Serverdaten bekannter Anbieter werden automatisch eingetragen (Gmail, GMX, WEB.DE, Posteo, mailbox.org, iCloud, Telekom, Yahoo, Fastmail …)
- Drei Spalten wie Apple Mail: Postfächer · Nachrichtenliste mit Vorschau · Leseansicht
- Antworten, Allen antworten, Weiterleiten, Schnellantwort direkt unter der Nachricht
- Anhänge senden und speichern, Links anklickbar
- Archivieren, Löschen (Papierkorb), Werbung, Markieren, Filter „ungelesen“ / „markiert“, Suche
- Rotes LED-Display: ungelesen / gesamt, Abrufstatus, Lauflicht beim Synchronisieren
- Abruf alle 2 Minuten, GNOME-Benachrichtigung bei neuen E-Mails
- Passwörter im GNOME-Schlüsselbund bzw. macOS-Schlüsselbund
- Startet maximiert mit GNOME-Titelleiste, F11 = Vollbild

## Tastatur

| Taste | Aktion |
|---|---|
| Strg+N | Neue E-Mail |
| Strg+R / Strg+Umschalt+R | Antworten / Allen antworten |
| Strg+Umschalt+F | Weiterleiten |
| Strg+Umschalt+A | Archivieren |
| Strg+Umschalt+L | Markieren |
| Entf (in der Liste) | Löschen |
| Strg+Umschalt+N, F5 | Abrufen |
| Strg+F | Suchen |
| F11 | Vollbild |
| Strg+Q | Beenden |

## Selbst bauen

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libssl-dev libdbus-1-dev librsvg2-bin
cargo build --release
bash build-deb.sh        # → dist/thisismade-mail-1_*_ubuntu26.04_amd64.deb
```

macOS: `brew install gtk4 pkg-config dylibbundler librsvg && cargo build --release && bash packaging/macos/build-macos.sh`

## Aufbau

| Datei | Inhalt |
|---|---|
| `src/ui.rs` | Hauptfenster (Postfächer, Liste, Leseansicht, Tasten) |
| `src/mail.rs` | IMAP-Thread pro Konto, SMTP-Versand, Nachrichten zerlegen |
| `src/compose.rs` | Verfassen-Fenster |
| `src/account.rs` | Konto-Dialog |
| `src/display.rs` | rotes LED-Display (7-Segment) |
| `src/icons.rs` | Strich-Icons, mit Cairo gezeichnet |
| `src/style.rs` | thisismade-Stylesheet |
| `.github/workflows/build.yml` | baut + testet auf Ubuntu 26.04, Debian 13, macOS; erstellt das Release |

Lizenz: BSD 3-Clause
