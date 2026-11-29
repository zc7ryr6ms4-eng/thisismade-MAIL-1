## thisismade MAIL-1 1.6.1

**Neu in 1.6.1**
- Versionsnummer wird oben links neben dem Namen angezeigt

## Version 1.6.0

**Neu in 1.6.0**
- Ordner verwalten: Rechtsklick auf einen Ordner → „Neuer Unterordner“, „Umbenennen …“, „Löschen …“; Rechtsklick auf die Kontozeile oder Knopf „+ ordner“ → neuer Ordner
- Umlaute in Ordnernamen werden korrekt für den Server kodiert; Standardordner (Eingang, Gesendet, Papierkorb …) sind geschützt
- Löschen eines Ordners nur nach Rückfrage

## Version 1.5.0

**Neu in 1.5.0**
- E-Mails in jeden Ordner verschieben: Knopf „verschieben“ (Ordnerliste) oder Mail aus der Liste auf einen Ordner in der Seitenleiste ziehen
- Installation per Einzeiler (Repository ist öffentlich)

## Version 1.4.0

**Neu in 1.4.0**
- Antworten und Weiterleiten schicken die Original-Mail als HTML mit – mit Layout und allen Bildern (wie Apple Mail). Antworten zitieren eingerückt, Weiterleitungen vollständig.
- Skripte, Frames, Formulare und automatische Weiterleitungen aus dem Original werden dabei entfernt.

## Version 1.3.0

**Neu in 1.3.0**
- Bilder direkt im Text versenden: Knopf „bild“ im Verfassen-Fenster oder Bild in den Text ziehen
- Versand als HTML mit eingebetteten Bildern (wie Apple Mail) plus Textfassung; Dateien, die keine Bilder sind, werden beim Hineinziehen zu Anhängen

## Version 1.2.1

**Behoben in 1.2.1**
- Antworten wurden nicht gesendet, wenn der Name des Absenders Sonderzeichen enthielt (z. B. „Müller, Jürgen“, „Dr. Max“, „(Firma)“) – Adressen werden jetzt robust verarbeitet
- Senden fehlgeschlagen? Jetzt erscheint ein deutliches Fenster mit Grund und Lösungshinweis

## Version 1.2.0

**Neu in 1.2.0**
- HTML-Mails werden gestaltet angezeigt – mit Layout, Farben und Bildern (Ubuntu/Debian: WebKitGTK, ohne JavaScript)
- Eingebettete Bilder und Bild-Anhänge erscheinen direkt in der Nachricht (auch auf macOS)
- Externe Bilder (Tracking-Schutz) erst nach Klick: „laden“ / „immer laden“; Umschalten im Menü
- Links in Mails öffnen im Standardbrowser; macOS: „im browser“ zeigt die gestaltete Fassung

## Version 1.1.0

**Neu in 1.1.0**
- IMAP/SMTP nur verschlüsselt, Verschlüsselung pro Server wählbar (SSL/TLS | STARTTLS), STARTTLS ist Pflicht
- Zeitlimits für Verbindungen, sichere Wiederverbindung ohne doppelte Ablagen
- Löschen immer über den Papierkorb, endgültig nur mit Rückfrage
- Signatur mehrzeilig, auch in der Schnellantwort; korrekt über Zitaten
- Anmeldung mit Umlaut-Passwörtern (AUTHENTICATE PLAIN)
- Fehler aus einem unabhängigen Code-Review behoben


E-Mail-Programm in Rust (GTK4) im thisismade-Design: Aufbau wie Apple Mail, Gerätefront wie der thisismade CDP-2.

### Downloads
| System | Datei |
|---|---|
| **Ubuntu 26.04 LTS** (GNOME 50) | `thisismade-mail-1_*_ubuntu26.04_amd64.deb` – doppelt anklicken oder `sudo apt install ./datei.deb` |
| **Debian 13** (Trixie) | `thisismade-mail-1_*_debian13_amd64.deb` |
| **macOS 14+** (Apple Silicon) | `.dmg` (App auf „Programme“ ziehen) oder `.pkg` (Installer) |

**Ubuntu/Debian im Terminal** (ein Befehl):
```bash
wget -qO- https://raw.githubusercontent.com/zc7ryr6ms4-eng/thisismade-MAIL-1/main/install.sh | bash
```

**macOS, erster Start:** Die App ist nicht von Apple notarisiert → im Finder Rechtsklick auf die App → „Öffnen“.

Ohne Konto ausprobieren: `thisismade-mail-1 --demo`
