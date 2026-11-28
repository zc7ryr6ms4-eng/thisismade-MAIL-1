//! Konten und Einstellungen. Passwörter liegen im Schlüsselbund des Systems
//! (GNOME-Schlüsselbund bzw. macOS-Schlüsselbund); nur wenn dieser fehlt,
//! werden sie in der Konfigurationsdatei (Rechte 0600) gespeichert.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const KEYRING_SERVICE: &str = "thisismade-mail-1";

/// Verschlüsselung einer Verbindung. Unverschlüsselt gibt es bewusst nicht.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Security {
    /// aus dem Port abgeleitet (ältere Konfigurationen)
    #[default]
    Auto,
    /// SSL/TLS ab dem ersten Byte (IMAP 993, SMTP 465)
    Tls,
    /// erst unverschlüsselt verbinden, dann STARTTLS – ist Pflicht, sonst Abbruch
    StartTls,
}

impl Security {
    pub fn label(self) -> &'static str {
        match self {
            Security::Tls => "SSL/TLS",
            Security::StartTls => "STARTTLS",
            Security::Auto => "automatisch",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub email: String,
    pub user: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub imap_security: Security,
    pub smtp_security: Security,
    /// Nur für Tests mit selbstsignierten Zertifikaten (nicht in der Oberfläche).
    pub insecure: bool,
    /// Nur gesetzt, wenn kein Schlüsselbund verfügbar war.
    pub plain_password: Option<String>,
    pub signature: String,
}

impl Account {
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.email.clone()
        } else {
            self.name.clone()
        }
    }
    /// IMAP: STARTTLS statt direktem TLS?
    pub fn imap_starttls(&self) -> bool {
        match self.imap_security {
            Security::StartTls => true,
            Security::Tls => false,
            Security::Auto => self.imap_port == 143,
        }
    }
    /// SMTP: direktes TLS (statt STARTTLS)?
    pub fn smtp_tls(&self) -> bool {
        match self.smtp_security {
            Security::Tls => true,
            Security::StartTls => false,
            Security::Auto => self.smtp_port == 465,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub accounts: Vec<Account>,
    /// Bilder aus dem Netz in HTML-Mails laden (Standard: nein – Tracking-Schutz)
    pub load_remote_images: bool,
}

pub fn config_dir() -> PathBuf {
    gtk::glib::user_config_dir().join("thisismade-mail-1")
}

fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load() -> Config {
    std::fs::read_to_string(config_file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Speichert atomar: erst in eine Temporärdatei (Rechte 0600 ab dem Anlegen),
/// dann umbenennen – ein Absturz hinterlässt nie eine halbe Konfiguration.
pub fn save(cfg: &Config) -> Result<(), String> {
    use std::io::Write;
    let dir = config_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let path = config_file();
    let tmp = dir.join("config.json.tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
    f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

/// true, wenn das Passwort im Schlüsselbund liegt (und nicht in der Datei).
pub fn uses_keyring(acc: &Account) -> bool {
    acc.plain_password.is_none()
}

pub fn new_id() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("acc-{t:x}")
}

pub fn get_password(acc: &Account) -> Option<String> {
    if let Some(p) = &acc.plain_password {
        return Some(p.clone());
    }
    keyring::Entry::new(KEYRING_SERVICE, &acc.id).ok()?.get_password().ok()
}

/// Speichert das Passwort im Schlüsselbund; ohne Schlüsselbund in der Konfiguration.
pub fn set_password(acc: &mut Account, pw: &str) {
    let ok = keyring::Entry::new(KEYRING_SERVICE, &acc.id)
        .and_then(|e| e.set_password(pw))
        .is_ok();
    acc.plain_password = if ok { None } else { Some(pw.to_string()) };
}

pub fn delete_password(acc: &Account) {
    if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, &acc.id) {
        let _ = e.delete_credential();
    }
}

/// Serverdaten bekannter Anbieter: (IMAP-Server, Port, SMTP-Server, Port, Hinweis).
pub fn preset(email: &str) -> (String, u16, String, u16, &'static str) {
    let domain = email.rsplit_once('@').map(|(_, d)| d.trim().to_lowercase()).unwrap_or_default();
    let p = |i: &str, ip: u16, s: &str, sp: u16, hint: &'static str| (i.to_string(), ip, s.to_string(), sp, hint);
    match domain.as_str() {
        "gmail.com" | "googlemail.com" => p(
            "imap.gmail.com",
            993,
            "smtp.gmail.com",
            465,
            "Gmail: Bitte ein App-Passwort verwenden (Google-Konto → Sicherheit → App-Passwörter).",
        ),
        "gmx.de" | "gmx.net" | "gmx.at" | "gmx.ch" => p(
            "imap.gmx.net",
            993,
            "mail.gmx.net",
            587,
            "GMX: IMAP muss in den GMX-Einstellungen unter „POP3/IMAP Abruf“ aktiviert sein.",
        ),
        "web.de" => p(
            "imap.web.de",
            993,
            "smtp.web.de",
            587,
            "WEB.DE: IMAP muss in den WEB.DE-Einstellungen unter „POP3/IMAP Abruf“ aktiviert sein.",
        ),
        "posteo.de" | "posteo.net" => p("posteo.de", 993, "posteo.de", 465, ""),
        "mailbox.org" => p("imap.mailbox.org", 993, "smtp.mailbox.org", 465, ""),
        "icloud.com" | "me.com" | "mac.com" => p(
            "imap.mail.me.com",
            993,
            "smtp.mail.me.com",
            587,
            "iCloud: Bitte ein app-spezifisches Passwort verwenden (account.apple.com).",
        ),
        "t-online.de" | "magenta.de" => p(
            "secureimap.t-online.de",
            993,
            "securesmtp.t-online.de",
            465,
            "Telekom: Bitte das E-Mail-Passwort (nicht das Kundencenter-Passwort) verwenden.",
        ),
        "yahoo.com" | "yahoo.de" => p(
            "imap.mail.yahoo.com",
            993,
            "smtp.mail.yahoo.com",
            465,
            "Yahoo: Bitte ein App-Passwort verwenden.",
        ),
        "fastmail.com" | "fastmail.fm" => p(
            "imap.fastmail.com",
            993,
            "smtp.fastmail.com",
            465,
            "Fastmail: Bitte ein App-Passwort verwenden.",
        ),
        "outlook.com" | "outlook.de" | "hotmail.com" | "hotmail.de" | "live.com" | "live.de" | "msn.com" => p(
            "outlook.office365.com",
            993,
            "smtp-mail.outlook.com",
            587,
            "Microsoft-Konten erlauben die Anmeldung per Passwort oft nicht mehr (nur OAuth).",
        ),
        "freenet.de" => p("mx.freenet.de", 993, "mx.freenet.de", 587, ""),
        "" => p("", 993, "", 587, ""),
        d => (format!("imap.{d}"), 993, format!("smtp.{d}"), 587, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets() {
        let (i, ip, s, sp, _) = preset("Jemand@GMX.de");
        assert_eq!((i.as_str(), ip, s.as_str(), sp), ("imap.gmx.net", 993, "mail.gmx.net", 587));
        let (i, _, s, _, _) = preset("a@example.org");
        assert_eq!((i.as_str(), s.as_str()), ("imap.example.org", "smtp.example.org"));
    }

    #[test]
    fn config_roundtrip() {
        let cfg = Config {
            load_remote_images: false,
            accounts: vec![Account {
                id: "x".into(),
                email: "a@b.c".into(),
                imap_port: 993,
                ..Default::default()
            }],
        };
        let s = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back.accounts[0], cfg.accounts[0]);
    }

    #[test]
    fn security() {
        let mut a = Account {
            imap_port: 993,
            smtp_port: 587,
            ..Default::default()
        };
        assert!(!a.imap_starttls() && !a.smtp_tls());
        a.imap_port = 143;
        a.smtp_port = 465;
        assert!(a.imap_starttls() && a.smtp_tls());
        // ungewöhnliche Ports: ausdrückliche Wahl gewinnt
        a.imap_port = 3993;
        a.smtp_port = 3465;
        a.imap_security = Security::Tls;
        a.smtp_security = Security::Tls;
        assert!(!a.imap_starttls() && a.smtp_tls());
        // alte Konfiguration ohne Felder → Auto
        let old: Account = serde_json::from_str(r#"{"imap_port":143,"smtp_port":587}"#).unwrap();
        assert_eq!(old.imap_security, Security::Auto);
        assert!(old.imap_starttls() && !old.smtp_tls());
    }
}
