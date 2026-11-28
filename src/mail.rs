//! Mail-Kern: IMAP-Abruf in einem Hintergrund-Thread pro Konto, SMTP-Versand,
//! Zerlegen von Nachrichten. Die Oberfläche spricht mit den Threads nur über
//! Befehle (`Cmd`) und Ereignisse (`Ev`).

use crate::config::Account;
use mail_parser::{MessageParser, MimeHeaders};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

type Session = imap::Session<imap::Connection>;

/// Wie viele der neuesten Nachrichten pro Postfach geladen werden.
pub const LIST_LIMIT: u32 = 200;
/// Für so viele Nachrichten wird der Inhalt gleich mitgeladen (Vorschau + schnelles Öffnen).
const PREFETCH: usize = 40;
const PREFETCH_MAX_SIZE: u32 = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Junk,
    Trash,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// Name auf dem Server (für Befehle).
    pub name: String,
    /// Anzeigename.
    pub label: String,
    pub role: Role,
    pub depth: u32,
    pub unseen: u32,
    pub total: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub uid: u32,
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
    pub date: i64,
    pub preview: String,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub attach: bool,
    pub size: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Full {
    pub uid: u32,
    pub from_name: String,
    pub from_addr: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub reply_to: String,
    pub subject: String,
    pub date: i64,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub message_id: String,
    pub references: String,
    /// HTML-Fassung (nur wenn die Mail wirklich HTML enthält)
    pub html: Option<String>,
    /// eingebettete Teile (Bilder mit Content-ID)
    pub inline: Vec<crate::html::Inline>,
}

impl Full {
    /// Bild-Anhänge, die nicht schon eingebettet im HTML stehen.
    pub fn image_attachments(&self) -> Vec<(String, Vec<u8>)> {
        self.attachments
            .iter()
            .filter(|a| crate::html::is_image(&a.mime.to_lowercase()))
            // eingebettete Bilder (per cid oder direkt im Text) nicht doppelt zeigen
            .filter(|a| !self.inline.iter().any(|i| i.data == a.data))
            .map(|a| (a.mime.to_lowercase(), a.data.clone()))
            .collect()
    }
}

/// Original-Mail, die als HTML unter Antwort/Weiterleitung mitgeschickt wird.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    /// Zeile im Text, ab der das Zitat beginnt („Am … schrieb …:“ bzw. „---------- Weitergeleitete …“)
    pub header_plain: String,
    /// dieselbe Kopfzeile(n) als HTML
    pub header_html: String,
    /// Original-HTML (entschärft, Bilder per cid:)
    pub html: String,
    /// Bilder des Originals
    pub inline: Vec<crate::html::Inline>,
    /// true = eingerückt zitieren (Antwort), false = vollständig (Weiterleitung)
    pub cite: bool,
}

impl Quote {
    /// HTML-Block mit Kopfzeile und Original.
    pub fn block(&self) -> String {
        if self.cite {
            format!(
                "<div style=\"margin-top:18px\">{}</div><blockquote type=\"cite\" style=\"margin:6px 0 0 .8ex;border-left:2px solid #bdbdbf;padding-left:1.2ex\">{}</blockquote>",
                self.header_html, self.html
            )
        } else {
            format!("<div style=\"margin-top:18px\">{}</div><div>{}</div>", self.header_html, self.html)
        }
    }
}

/// Original als HTML aufbereiten: entschärfen, direkt eingebettete Bilder (data:)
/// wieder als eigene Bild-Teile (cid:) anhängen – das zeigen alle Mailprogramme an.
fn quote_from(m: &Full, header_plain: String, header_html: String, cite: bool) -> Option<Quote> {
    let src = m.html.as_ref()?;
    let mut html = crate::html::sanitize_for_resend(src);
    let mut inline = vec![];
    let lower = html.to_ascii_lowercase();
    for i in m.inline.iter().filter(|i| !i.cid.is_empty()) {
        if lower.contains(&format!("cid:{}", i.cid.to_ascii_lowercase())) {
            inline.push(i.clone());
        }
    }
    for (n, i) in m.inline.iter().filter(|i| i.cid.is_empty()).enumerate() {
        let uri = format!("data:{};base64,{}", i.mime, crate::html::base64(&i.data));
        if html.contains(&uri) {
            let cid = format!("orig{n}.{}@thisismade-mail-1", m.uid);
            html = html.replace(&uri, &format!("cid:{cid}"));
            inline.push(crate::html::Inline {
                cid,
                mime: i.mime.clone(),
                data: i.data.clone(),
            });
        }
    }
    Some(Quote {
        header_plain,
        header_html,
        html,
        inline,
        cite,
    })
}

/// Fertiges HTML für Antwort/Weiterleitung: eigener Teil (bereits HTML) + Original.
/// Gibt (HTML-Dokument, alle Bilder) zurück.
pub fn html_with_quote(user_html: &str, user_inline: Vec<crate::html::Inline>, q: &Quote) -> (String, Vec<crate::html::Inline>) {
    let mut inline = user_inline;
    for i in &q.inline {
        if !inline.iter().any(|u| u.cid == i.cid) {
            inline.push(i.clone());
        }
    }
    (crate::html::wrap_document(&format!("{user_html}{}", q.block())), inline)
}

/// Eigener Text vor dem Zitat (für die Schnellantwort und Tests).
pub fn split_at_quote<'a>(body: &'a str, q: &Quote) -> Option<(&'a str, &'a str)> {
    body.find(&q.header_plain).map(|i| (&body[..i], &body[i..]))
}

/// Eine zu sendende Nachricht.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub body: String,
    pub in_reply_to: String,
    pub references: String,
    pub attachments: Vec<Attachment>,
    /// Nachricht, auf die geantwortet wird (Ordner, UID) – wird nach dem Senden als beantwortet markiert.
    pub answers: Option<(String, u32)>,
    /// Gestaltete Fassung mit Bildern im Text (verweist per cid: auf `inline`)
    pub html: Option<String>,
    /// Bilder im Text
    pub inline: Vec<crate::html::Inline>,
    /// Original als HTML (Antwort/Weiterleitung)
    pub quote: Option<Quote>,
}

pub enum Cmd {
    /// Ordner + Zähler neu laden.
    Sync,
    /// Postfach öffnen und Liste laden.
    Open(String),
    /// Inhalt einer Nachricht laden.
    Body(String, u32),
    /// Flag setzen/entfernen, z. B. ("\\Seen", true).
    Flag(String, u32, &'static str, bool),
    /// In ein Postfach mit dieser Rolle verschieben (Archiv, Werbung, Papierkorb).
    MoveRole(String, u32, Role),
    /// Ordner anlegen (übergeordneter Ordner oder oberste Ebene, Anzeigename)
    CreateFolder(Option<String>, String),
    /// Ordner umbenennen (Servername, neuer Anzeigename)
    RenameFolder(String, String),
    /// Ordner löschen (Servername)
    DeleteFolder(String),
    /// In einen bestimmten Ordner verschieben (von, UID, nach)
    Move(String, u32, String),
    /// Löschen: in den Papierkorb bzw. im Papierkorb endgültig.
    Delete(String, u32),
    /// Gesendete Nachricht im Ordner „Gesendet“ ablegen.
    StoreSent(Vec<u8>),
    Quit,
}

/// Ereignis mit der Generation des Threads, der es geschickt hat. Nach einem
/// Neustart der Konten verwirft die Oberfläche Ereignisse alter Threads – so
/// können Daten eines gelöschten Kontos nie bei einem anderen landen.
pub type Tagged = (u64, Ev);

pub enum Ev {
    Busy(usize, bool),
    Online(usize, bool),
    Folders(usize, Vec<Folder>),
    /// Konto, Ordner, Nachrichten, UIDVALIDITY
    List(usize, String, Vec<Summary>, Option<u32>),
    Bodies(usize, String, Vec<Full>),
    Body(usize, String, Full),
    NewMail(usize, u32, String, String),
    /// Ordner umbenannt (alt, neu), gelöscht, angelegt – die Oberfläche passt sich an
    FolderRenamed(usize, String, String),
    FolderDeleted(usize, String),
    FolderCreated(usize, String),
    Error(usize, String),
}

// ------------------------------------------------------------------ Zerlegen

fn addr_strings(a: Option<&mail_parser::Address>) -> Vec<String> {
    let Some(a) = a else { return vec![] };
    a.iter()
        .filter_map(|x| {
            let addr = x.address()?;
            Some(format_mailbox(x.name().unwrap_or(""), addr))
        })
        .collect()
}

fn first_from(m: &mail_parser::Message) -> (String, String) {
    let f = m.from().and_then(|a| a.first());
    let addr = f.and_then(|x| x.address()).unwrap_or("").to_string();
    let name = f
        .and_then(|x| x.name())
        .map(|n| n.trim().trim_matches('"').to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| addr.clone());
    (name, addr)
}

fn has_attachment_type(m: &mail_parser::Message) -> bool {
    m.content_type()
        .map(|ct| ct.ctype().eq_ignore_ascii_case("multipart") && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed")))
        .unwrap_or(false)
}

pub fn parse_summary(uid: u32, header: &[u8], size: u32) -> Summary {
    let mut s = Summary {
        uid,
        size,
        ..Default::default()
    };
    if let Some(m) = MessageParser::default().parse(header) {
        let (n, a) = first_from(&m);
        s.from_name = n;
        s.from_addr = a;
        s.subject = m.subject().unwrap_or("").trim().to_string();
        s.date = m.date().map(|d| d.to_timestamp()).unwrap_or(0);
        s.attach = has_attachment_type(&m);
    }
    if s.subject.is_empty() {
        s.subject = "(kein Betreff)".into();
    }
    s
}

pub fn parse_full(uid: u32, raw: &[u8]) -> Full {
    let mut f = Full { uid, ..Default::default() };
    let Some(m) = MessageParser::default().parse(raw) else {
        f.text = String::from_utf8_lossy(raw).into_owned();
        return f;
    };
    let (n, a) = first_from(&m);
    f.from_name = n;
    f.from_addr = a;
    f.to = addr_strings(m.to());
    f.cc = addr_strings(m.cc());
    f.reply_to = addr_strings(m.reply_to()).into_iter().next().unwrap_or_default();
    f.subject = m.subject().unwrap_or("").trim().to_string();
    if f.subject.is_empty() {
        f.subject = "(kein Betreff)".into();
    }
    f.date = m.date().map(|d| d.to_timestamp()).unwrap_or(0);
    f.text = m.body_text(0).map(|c| c.into_owned()).unwrap_or_default();
    f.text = f.text.replace("\r\n", "\n");
    f.message_id = m.message_id().map(|s| s.to_string()).unwrap_or_default();
    if let Some(list) = m.references().as_text_list() {
        f.references = list.iter().map(|r| format!("<{r}>")).collect::<Vec<_>>().join(" ");
    }
    let (html, inline) = crate::html::extract(&m);
    f.html = html;
    f.inline = inline;
    if f.text.trim().is_empty() {
        if let Some(h) = &f.html {
            // reine HTML-Mail ohne Textteil: Text für Vorschau/Zitat aus dem HTML
            f.text = m.body_text(0).map(|c| c.into_owned()).unwrap_or_else(|| h.clone());
        }
    }
    for part in m.attachments() {
        let name = part.attachment_name().unwrap_or("anhang").to_string();
        let mime = part
            .content_type()
            .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
            .unwrap_or_else(|| "application/octet-stream".into());
        f.attachments.push(Attachment {
            name,
            mime,
            data: part.contents().to_vec(),
        });
    }
    f
}

/// Kurze Vorschau: ohne Zitate, Signaturen und Leerraum.
pub fn preview_of(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let l = line.trim();
        if l == "--" || l.starts_with("-- ") {
            break;
        }
        if l.is_empty() || l.starts_with('>') {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&l.split_whitespace().collect::<Vec<_>>().join(" "));
        if out.chars().count() > 240 {
            break;
        }
    }
    out.chars().take(240).collect()
}

/// IMAP-Ordnernamen sind „modified UTF-7“ kodiert (RFC 3501), z. B. „Entw&APw-rfe“.
/// Gegenstück zu `decode_utf7`: Ordnernamen mit Umlauten für den Server kodieren.
pub fn encode_utf7(s: &str) -> String {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";
    let mut out = String::new();
    let mut pending: Vec<u16> = vec![];
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if pending.is_empty() {
            return;
        }
        let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
        out.push('&');
        let (mut bits, mut n) = (0u32, 0);
        for b in bytes {
            bits = (bits << 8) | b as u32;
            n += 8;
            while n >= 6 {
                n -= 6;
                out.push(B64[((bits >> n) & 63) as usize] as char);
            }
        }
        if n > 0 {
            out.push(B64[((bits << (6 - n)) & 63) as usize] as char);
        }
        out.push('-');
        pending.clear();
    };
    for c in s.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut pending, &mut out);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

/// Prüft einen neuen Ordnernamen (ein einzelner Name, keine Pfadangabe).
pub fn check_folder_name(name: &str, delim: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Bitte einen Namen eingeben.".into());
    }
    if n.contains(['*', '%', '"', '\\']) || (!delim.is_empty() && n.contains(delim)) || n.chars().any(|c| c.is_control()) {
        return Err(format!("Der Name darf keine der Zeichen * % \" \\ {delim} enthalten."));
    }
    if n.eq_ignore_ascii_case("INBOX") {
        return Err("„INBOX“ ist reserviert.".into());
    }
    Ok(n.to_string())
}

pub fn decode_utf7(s: &str) -> String {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";
    let mut out = String::new();
    let mut it = s.split('&');
    if let Some(first) = it.next() {
        out.push_str(first);
    }
    for chunk in it {
        let Some((enc, rest)) = chunk.split_once('-') else {
            out.push('&');
            out.push_str(chunk);
            continue;
        };
        if enc.is_empty() {
            out.push('&');
            out.push_str(rest);
            continue;
        }
        let mut bits: u32 = 0;
        let mut nbits = 0;
        let mut units: Vec<u16> = vec![];
        let mut bytes: Vec<u8> = vec![];
        for c in enc.bytes() {
            let Some(v) = B64.iter().position(|&b| b == c) else { continue };
            bits = (bits << 6) | v as u32;
            nbits += 6;
            if nbits >= 8 {
                nbits -= 8;
                bytes.push((bits >> nbits) as u8);
                bits &= (1 << nbits) - 1;
            }
        }
        for pair in bytes.chunks(2) {
            if pair.len() == 2 {
                units.push(u16::from_be_bytes([pair[0], pair[1]]));
            }
        }
        out.push_str(&String::from_utf16_lossy(&units));
        out.push_str(rest);
    }
    out
}

fn role_of(name: &str, attrs: &str) -> Role {
    let a = attrs.to_lowercase();
    if name.eq_ignore_ascii_case("INBOX") {
        return Role::Inbox;
    }
    for (key, role) in [
        ("sent", Role::Sent),
        ("trash", Role::Trash),
        ("junk", Role::Junk),
        ("drafts", Role::Drafts),
        ("archive", Role::Archive),
    ] {
        if a.contains(key) {
            return role;
        }
    }
    let last = decode_utf7(name.rsplit(['/', '.']).next().unwrap_or(name)).to_lowercase();
    match last.as_str() {
        "sent" | "sent items" | "sent messages" | "sent mail" | "gesendet" | "gesendete objekte" | "gesendete elemente" => Role::Sent,
        "trash"
        | "deleted"
        | "deleted items"
        | "deleted messages"
        | "papierkorb"
        | "gelöscht"
        | "gelöschte elemente"
        | "gelöschte objekte"
        | "bin" => Role::Trash,
        "junk" | "spam" | "junk e-mail" | "junk-e-mail" | "bulk mail" => Role::Junk,
        "drafts" | "entwürfe" | "entwurf" => Role::Drafts,
        "archive" | "archiv" | "archives" => Role::Archive,
        _ => Role::Other,
    }
}

pub fn role_label(role: Role) -> Option<&'static str> {
    Some(match role {
        Role::Inbox => "Eingang",
        Role::Drafts => "Entwürfe",
        Role::Sent => "Gesendet",
        Role::Archive => "Archiv",
        Role::Junk => "Werbung",
        Role::Trash => "Papierkorb",
        Role::Other => return None,
    })
}

fn is_gmail(acc: &Account) -> bool {
    acc.imap_host.to_lowercase().contains("gmail")
}

// ------------------------------------------------------------------ IMAP-Thread

struct E {
    msg: String,
    lost: bool,
}

impl From<imap::Error> for E {
    fn from(e: imap::Error) -> Self {
        // Nur echte Server-Antworten (NO/BAD) lassen die Verbindung intakt; nach allem
        // anderen (Ein-/Ausgabe, TLS, Parserfehler …) ist der Datenstrom nicht mehr sicher.
        let lost = !matches!(e, imap::Error::No(_) | imap::Error::Bad(_) | imap::Error::Validate(_));
        E { msg: e.to_string(), lost }
    }
}

impl From<String> for E {
    fn from(msg: String) -> Self {
        E { msg, lost: false }
    }
}

/// Zeitlimits: Verbindungsaufbau und jede einzelne Lese-/Schreiboperation.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
pub const IO_TIMEOUT: Duration = Duration::from_secs(90);

/// AUTHENTICATE PLAIN (RFC 4616) – für Zugangsdaten mit Umlauten u. Ä.,
/// die im IMAP-Befehl LOGIN nicht zuverlässig übertragen werden.
struct Plain<'a> {
    user: &'a str,
    pw: &'a str,
}

impl imap::Authenticator for Plain<'_> {
    type Response = Vec<u8>;
    fn process(&self, _challenge: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.user.len() + self.pw.len() + 2);
        v.push(0);
        v.extend_from_slice(self.user.as_bytes());
        v.push(0);
        v.extend_from_slice(self.pw.as_bytes());
        v
    }
}

fn tcp_connect(host: &str, port: u16) -> Result<TcpStream, String> {
    if host.is_empty() {
        return Err("Kein Server angegeben".into());
    }
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("Server {host} nicht gefunden – {e}"))?
        .collect();
    let mut last = format!("Server {host} nicht gefunden");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;
                tcp.set_write_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;
                let _ = tcp.set_nodelay(true);
                return Ok(tcp);
            }
            Err(e) => last = format!("Keine Verbindung zu {host}:{port} – {e}"),
        }
    }
    Err(last)
}

fn tls_connector(insecure: bool) -> Result<native_tls::TlsConnector, String> {
    native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .danger_accept_invalid_certs(insecure)
        .danger_accept_invalid_hostnames(insecure)
        .build()
        .map_err(|e| format!("TLS nicht verfügbar – {e}"))
}

/// Unverschlüsselter Teil von STARTTLS (RFC 3501 6.2.1): Begrüßung lesen,
/// CAPABILITY prüfen, STARTTLS anfordern. Danach darf der Server nichts mehr
/// unverschlüsselt geschickt haben (Schutz gegen eingeschleuste Antworten).
fn starttls_handshake(tcp: TcpStream, host: &str, port: u16) -> Result<TcpStream, String> {
    use std::io::{BufRead, BufReader, Write};
    let not_imap = |e: std::io::Error| format!("{host}:{port} antwortet nicht wie ein IMAP-Server – {e}");
    let mut reader = BufReader::new(tcp);
    // Zeilen vor der Verschlüsselung begrenzen (Schutz gegen endlose Zeilen)
    fn read_limited(reader: &mut BufReader<TcpStream>, out: &mut String) -> std::io::Result<usize> {
        use std::io::Read;
        let mut buf = Vec::new();
        let n = reader.by_ref().take(8192).read_until(b'\n', &mut buf)?;
        out.push_str(&String::from_utf8_lossy(&buf));
        Ok(n)
    }
    let mut greeting = String::new();
    read_limited(&mut reader, &mut greeting).map_err(not_imap)?;
    if !greeting.starts_with("* OK") {
        return Err(format!("{host}:{port} antwortet nicht wie ein IMAP-Server ({})", greeting.trim()));
    }
    let send = |reader: &mut BufReader<TcpStream>, tag: &str, cmd: &str| -> Result<Vec<String>, String> {
        reader
            .get_mut()
            .write_all(format!("{tag} {cmd}\r\n").as_bytes())
            .map_err(not_imap)?;
        let mut lines = vec![];
        loop {
            let mut l = String::new();
            if read_limited(reader, &mut l).map_err(not_imap)? == 0 {
                return Err(format!("{host}:{port} hat die Verbindung beendet"));
            }
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                if rest.to_ascii_uppercase().starts_with("OK") {
                    return Ok(lines);
                }
                return Err(format!("{cmd} abgelehnt: {}", rest.trim()));
            }
            lines.push(l);
            if lines.len() > 1000 {
                return Err(format!("{host}:{port}: unerwartete Antwort auf {cmd}"));
            }
        }
    };
    let caps = send(&mut reader, "m1", "CAPABILITY")?.join(" ").to_ascii_uppercase();
    if !caps.split_whitespace().any(|c| c == "STARTTLS") {
        return Err(format!(
            "{host}:{port} bietet kein STARTTLS an – unverschlüsselt wird nicht verbunden."
        ));
    }
    send(&mut reader, "m2", "STARTTLS")?;
    if !reader.buffer().is_empty() {
        return Err(format!(
            "{host}:{port}: unerwartete Daten vor der Verschlüsselung – Verbindung abgebrochen."
        ));
    }
    Ok(reader.into_inner())
}

/// Baut eine verschlüsselte IMAP-Verbindung auf. Es gibt keinen unverschlüsselten
/// Weg: Bietet ein Server bei STARTTLS dieses nicht an, wird abgebrochen.
pub fn open_client(acc: &Account) -> Result<imap::Client<imap::Connection>, String> {
    let host = acc.imap_host.trim();
    let port = acc.imap_port;
    let tcp = tcp_connect(host, port)?;
    let tls = tls_connector(acc.insecure)?;
    let tls_err = |e: native_tls::HandshakeError<TcpStream>| format!("TLS-Verbindung zu {host}:{port} fehlgeschlagen – {e}");
    if acc.imap_starttls() {
        let tcp = starttls_handshake(tcp, host, port)?;
        let stream = tls.connect(host, tcp).map_err(tls_err)?;
        let mut client = imap::Client::new(Box::new(stream) as imap::Connection);
        client.greeting_read = true; // nach STARTTLS folgt keine neue Begrüßung
        Ok(client)
    } else {
        let stream = tls.connect(host, tcp).map_err(tls_err)?;
        let mut client = imap::Client::new(Box::new(stream) as imap::Connection);
        client
            .read_greeting()
            .map_err(|e| format!("{host}:{port} antwortet nicht wie ein IMAP-Server – {e}"))?;
        Ok(client)
    }
}

pub fn login_user(acc: &Account) -> &str {
    if acc.user.trim().is_empty() {
        acc.email.trim()
    } else {
        acc.user.trim()
    }
}

pub fn connect(acc: &Account, pw: &str) -> Result<Session, String> {
    let client = open_client(acc)?;
    let user = login_user(acc);
    let refused = |e: imap::Error| match e {
        imap::Error::No(_) | imap::Error::Bad(_) => {
            "Anmeldung abgelehnt – Benutzername oder Passwort falsch (bei Gmail/iCloud/Yahoo ein App-Passwort verwenden).".to_string()
        }
        other => format!("Anmeldung fehlgeschlagen – {other}"),
    };
    if user.is_ascii() && pw.is_ascii() {
        return client.login(user, pw).map_err(|(e, _)| refused(e));
    }
    // Umlaute u. Ä.: zuerst AUTHENTICATE PLAIN (UTF-8, RFC 4616), manche Server
    // können das auch ohne es anzukündigen; lehnt der Server ab → LOGIN versuchen.
    match client.authenticate("PLAIN", &Plain { user, pw }) {
        Ok(sess) => Ok(sess),
        Err((imap::Error::No(_) | imap::Error::Bad(_), client)) => client.login(user, pw).map_err(|(e, _)| refused(e)),
        Err((e, _)) => Err(refused(e)),
    }
}

pub struct Worker {
    idx: usize,
    gen: u64,
    acc: Account,
    pw: String,
    tx: async_channel::Sender<Tagged>,
    session: Option<Session>,
    selected: Option<String>,
    folders: Vec<Folder>,
    caps: Option<(bool, bool)>,
    last_inbox_uid: Option<u32>,
    /// Trennzeichen der Ordnerhierarchie (aus LIST)
    delimiter: Option<String>,
    /// Zeitpunkt des letzten Befehls (für die Verbindungsprobe)
    last_used: std::time::Instant,
}

impl Worker {
    pub fn new(idx: usize, gen: u64, acc: Account, pw: String, tx: async_channel::Sender<Tagged>) -> Self {
        Worker {
            idx,
            gen,
            acc,
            pw,
            tx,
            session: None,
            selected: None,
            folders: vec![],
            caps: None,
            last_inbox_uid: None,
            delimiter: None,
            last_used: std::time::Instant::now(),
        }
    }

    fn send(&self, ev: Ev) {
        let _ = self.tx.send_blocking((self.gen, ev));
    }

    fn sess(&mut self) -> Result<&mut Session, E> {
        if self.session.is_none() {
            let s = connect(&self.acc, &self.pw)?;
            self.session = Some(s);
            self.selected = None;
            self.caps = None;
            self.send(Ev::Online(self.idx, true));
        }
        Ok(self.session.as_mut().expect("Sitzung"))
    }

    /// SELECT; liefert (Anzahl, UIDVALIDITY). Schlägt SELECT fehl, ist laut RFC 3501
    /// kein Ordner mehr ausgewählt – das wird hier ebenso vermerkt.
    fn select(&mut self, folder: &str) -> Result<(u32, Option<u32>), E> {
        self.selected = None;
        let sess = self.sess()?;
        let mb = sess.select(folder)?;
        self.selected = Some(folder.to_string());
        Ok((mb.exists, mb.uid_validity))
    }

    fn ensure_selected(&mut self, folder: &str) -> Result<(), E> {
        if self.selected.as_deref() != Some(folder) {
            self.select(folder)?;
        }
        Ok(())
    }

    /// (MOVE, UIDPLUS)
    fn caps(&mut self) -> Result<(bool, bool), E> {
        if let Some(c) = self.caps {
            return Ok(c);
        }
        let caps = self.sess()?.capabilities()?;
        let c = (caps.has_str("MOVE"), caps.has_str("UIDPLUS"));
        self.caps = Some(c);
        Ok(c)
    }

    pub fn exec(&mut self, cmd: &Cmd) -> Result<(), String> {
        // Nur Befehle, die man gefahrlos wiederholen kann, werden nach einem
        // Verbindungsabbruch automatisch erneut ausgeführt. Ablegen/Verschieben/Löschen
        // könnten auf dem Server schon geklappt haben → keine Doppelungen riskieren.
        let retry = matches!(cmd, Cmd::Sync | Cmd::Open(_) | Cmd::Body(..) | Cmd::Flag(..));
        // Vor Befehlen, die nicht wiederholt werden dürfen: nach längerer Pause
        // (Standby, Netzwechsel) erst mit NOOP prüfen, ob die Verbindung noch lebt.
        if !retry && self.session.is_some() && self.last_used.elapsed() > Duration::from_secs(60) {
            let alive = self.session.as_mut().map(|s| s.noop().is_ok()).unwrap_or(false);
            if !alive {
                self.session = None;
                self.selected = None;
            }
        }
        self.last_used = std::time::Instant::now();
        match self.exec_once(cmd) {
            Ok(()) => Ok(()),
            Err(e) if e.lost => {
                self.session = None;
                self.selected = None;
                if !retry {
                    self.send(Ev::Online(self.idx, false));
                    return Err(format!("{} (Verbindung unterbrochen – bitte Ordner prüfen)", e.msg));
                }
                self.exec_once(cmd).map_err(|e| {
                    if e.lost {
                        self.session = None;
                        self.selected = None;
                        self.send(Ev::Online(self.idx, false));
                    }
                    e.msg
                })
            }
            Err(e) => {
                if self.session.is_none() {
                    self.send(Ev::Online(self.idx, false));
                }
                Err(e.msg)
            }
        }
    }

    fn exec_once(&mut self, cmd: &Cmd) -> Result<(), E> {
        match cmd {
            Cmd::Sync => self.sync(),
            Cmd::Open(f) => self.open(f),
            Cmd::Body(f, uid) => {
                self.ensure_selected(f)?;
                let fetches = self.sess()?.uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])")?;
                if let Some(raw) = fetches.iter().find_map(|x| x.body()) {
                    let full = parse_full(*uid, raw);
                    self.send(Ev::Body(self.idx, f.clone(), full));
                }
                Ok(())
            }
            Cmd::Flag(f, uid, flag, on) => {
                self.ensure_selected(f)?;
                let q = format!("{}FLAGS.SILENT ({})", if *on { "+" } else { "-" }, flag);
                self.sess()?.uid_store(uid.to_string(), q)?;
                Ok(())
            }
            Cmd::Move(f, uid, dest) => {
                if f == dest {
                    return Ok(());
                }
                if !self.folders.iter().any(|x| &x.name == dest) {
                    self.sync()?;
                    if !self.folders.iter().any(|x| &x.name == dest) {
                        return Err(E::from(format!("Ordner „{dest}“ gibt es nicht (mehr)")));
                    }
                }
                self.move_to(f, *uid, dest)
            }
            Cmd::MoveRole(f, uid, role) => {
                let dest = self.folder_for(*role)?;
                if &dest == f {
                    return Ok(());
                }
                self.move_to(f, *uid, &dest)
            }
            Cmd::Delete(f, uid) => {
                // immer erst in den Papierkorb (wird bei Bedarf angelegt);
                // endgültig nur, wenn die Nachricht schon im Papierkorb liegt
                let trash = self.folder_for(Role::Trash)?;
                if &trash == f {
                    self.expunge(f, *uid)
                } else {
                    self.move_to(f, *uid, &trash)
                }
            }
            Cmd::StoreSent(raw) => {
                if is_gmail(&self.acc) {
                    return Ok(()); // Gmail legt Gesendetes selbst ab
                }
                let dest = self.folder_for(Role::Sent)?;
                self.sess()?.append(&dest, raw).flag(imap::types::Flag::Seen).finish()?;
                Ok(())
            }
            Cmd::CreateFolder(parent, label) => {
                if self.folders.is_empty() {
                    self.sync()?;
                }
                let delim = self.delimiter.clone().unwrap_or_else(|| ".".into());
                let label = check_folder_name(label, &delim).map_err(E::from)?;
                let enc = encode_utf7(&label);
                let full = match parent {
                    Some(p) => format!("{p}{delim}{enc}"),
                    None => enc.clone(),
                };
                if self.folders.iter().any(|f| f.name == full) {
                    return Err(E::from(format!("Ordner „{label}“ gibt es schon.")));
                }
                let created = match self.sess()?.create(&full) {
                    Ok(()) => full,
                    // manche Server erlauben oben nur Ordner unter „INBOX.“
                    Err(imap::Error::No(_)) | Err(imap::Error::Bad(_)) if parent.is_none() => {
                        let alt = format!("INBOX{delim}{enc}");
                        self.sess()?.create(&alt)?;
                        alt
                    }
                    Err(e) => return Err(e.into()),
                };
                let _ = self.sess()?.subscribe(&created);
                self.sync()?;
                self.send(Ev::FolderCreated(self.idx, created));
                Ok(())
            }
            Cmd::RenameFolder(from, label) => {
                let delim = self.delimiter.clone().unwrap_or_else(|| ".".into());
                let label = check_folder_name(label, &delim).map_err(E::from)?;
                let prefix = from
                    .rsplit_once(delim.as_str())
                    .map(|(p, _)| format!("{p}{delim}"))
                    .unwrap_or_default();
                let to = format!("{prefix}{}", encode_utf7(&label));
                if &to == from {
                    return Ok(());
                }
                if self.selected.as_deref() == Some(from.as_str()) {
                    self.select("INBOX")?;
                }
                self.sess()?.rename(from, &to)?;
                let _ = self.sess()?.subscribe(&to);
                self.sync()?;
                self.send(Ev::FolderRenamed(self.idx, from.clone(), to));
                Ok(())
            }
            Cmd::DeleteFolder(name) => {
                if name.eq_ignore_ascii_case("INBOX") {
                    return Err(E::from("Der Eingang kann nicht gelöscht werden.".to_string()));
                }
                if self.selected.as_deref() == Some(name.as_str()) {
                    self.select("INBOX")?;
                }
                let _ = self.sess()?.unsubscribe(name);
                self.sess()?.delete(name)?;
                self.sync()?;
                self.send(Ev::FolderDeleted(self.idx, name.clone()));
                Ok(())
            }
            Cmd::Quit => Ok(()),
        }
    }

    fn folder_for(&mut self, role: Role) -> Result<String, E> {
        if self.folders.is_empty() {
            self.sync()?;
        }
        if let Some(f) = self.folders.iter().find(|x| x.role == role) {
            return Ok(f.name.clone());
        }
        // Gmail: „Alle Nachrichten“ dient als Archiv
        if role == Role::Archive {
            if let Some(f) = self
                .folders
                .iter()
                .find(|x| x.name.ends_with("/All Mail") || x.name.ends_with("/Alle Nachrichten"))
            {
                return Ok(f.name.clone());
            }
        }
        let name = match role {
            Role::Archive => "Archive",
            Role::Junk => "Junk",
            Role::Trash => "Trash",
            Role::Sent => "Sent",
            Role::Drafts => "Drafts",
            _ => return Err(E::from("Kein passendes Postfach".to_string())),
        };
        // Manche Server (Courier, manche Dovecot) erlauben Ordner nur unter „INBOX.“
        let name = match self.sess()?.create(name) {
            Ok(()) => name.to_string(),
            Err(imap::Error::No(_)) | Err(imap::Error::Bad(_)) => {
                let delim = self.delimiter.clone().unwrap_or_else(|| ".".into());
                let alt = format!("INBOX{delim}{name}");
                self.sess()?.create(&alt)?;
                alt
            }
            Err(e) => return Err(e.into()),
        };
        self.sync()?;
        Ok(name)
    }

    fn move_to(&mut self, from: &str, uid: u32, dest: &str) -> Result<(), E> {
        self.ensure_selected(from)?;
        let (has_move, uidplus) = self.caps()?;
        let sess = self.sess()?;
        if has_move {
            sess.uid_mv(uid.to_string(), dest)?;
        } else {
            sess.uid_copy(uid.to_string(), dest)?;
            sess.uid_store(uid.to_string(), "+FLAGS.SILENT (\\Deleted)")?;
            // Ohne UIDPLUS würde EXPUNGE auch fremde \Deleted-Nachrichten entfernen →
            // dann nur markieren (MAIL-1 blendet markierte Nachrichten aus).
            if uidplus {
                sess.uid_expunge(uid.to_string())?;
            }
        }
        Ok(())
    }

    fn expunge(&mut self, folder: &str, uid: u32) -> Result<(), E> {
        self.ensure_selected(folder)?;
        let (_, uidplus) = self.caps()?;
        let sess = self.sess()?;
        sess.uid_store(uid.to_string(), "+FLAGS.SILENT (\\Deleted)")?;
        if uidplus {
            sess.uid_expunge(uid.to_string())?;
        } else {
            // nur im Papierkorb aufgerufen: dort ist das Leeren gelöschter Nachrichten gewollt
            sess.expunge()?;
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), E> {
        let mut list: Vec<Folder> = vec![];
        {
            let sess = self.sess()?;
            let names = sess.list(Some(""), Some("*"))?;
            for n in names.iter() {
                let attrs = format!("{:?}", n.attributes());
                if attrs.to_lowercase().contains("noselect") || attrs.to_lowercase().contains("nonexistent") {
                    continue;
                }
                let name = n.name().to_string();
                let delim = n.delimiter().unwrap_or("/").to_string();
                if name.eq_ignore_ascii_case("INBOX") || self.delimiter.is_none() {
                    self.delimiter = n.delimiter().map(|d| d.to_string());
                }
                let depth = if delim.is_empty() {
                    0
                } else {
                    name.matches(delim.as_str()).count() as u32
                };
                let role = role_of(&name, &attrs);
                let last = if delim.is_empty() {
                    name.clone()
                } else {
                    name.rsplit(delim.as_str()).next().unwrap_or(&name).to_string()
                };
                let label = role_label(role).map(|s| s.to_string()).unwrap_or_else(|| decode_utf7(&last));
                list.push(Folder {
                    name,
                    label,
                    role,
                    depth,
                    unseen: 0,
                    total: 0,
                });
            }
        }
        // Pro Rolle nur ein Ordner (z. B. Gmail „[Gmail]/Gesendet“ statt eigener Ordner)
        let mut seen_roles = std::collections::HashSet::new();
        for f in list.iter_mut() {
            if f.role != Role::Other && !seen_roles.insert(f.role) {
                f.role = Role::Other;
                f.label = decode_utf7(f.name.rsplit(['/', '.']).next().unwrap_or(&f.name));
            }
        }
        // Gmail: Ordner unter „[Gmail]“ flach darstellen
        for f in list.iter_mut() {
            if f.name.starts_with("[Gmail]") || f.name.starts_with("[Google Mail]") {
                f.depth = 0;
            }
        }
        list.retain(|f| f.name != "[Gmail]" && f.name != "[Google Mail]");
        list.sort_by(|a, b| a.role.cmp(&b.role).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        let selected = self.selected.clone();
        for f in list.iter_mut() {
            let sess = self.sess()?;
            let st = match sess.status(&f.name, "(MESSAGES UNSEEN UIDNEXT)") {
                Ok(st) => st,
                Err(e) => {
                    let e = E::from(e);
                    if e.lost {
                        return Err(e); // Verbindung weg → nicht jeden Ordner einzeln abwarten
                    }
                    continue; // Ordner lässt sich nicht abfragen → überspringen
                }
            };
            f.total = st.exists;
            f.unseen = st.unseen.unwrap_or(0);
            // Ist der Eingang gerade geöffnet, meldet open() neue Nachrichten (mit Absender).
            if f.role == Role::Inbox && Some(f.name.as_str()) != selected.as_deref() {
                if let Some(next) = st.uid_next {
                    let newest = next.saturating_sub(1);
                    if let Some(last) = self.last_inbox_uid {
                        if newest > last {
                            self.send(Ev::NewMail(self.idx, newest - last, String::new(), String::new()));
                        }
                    }
                    self.last_inbox_uid = Some(newest.max(self.last_inbox_uid.unwrap_or(0)));
                }
            }
        }
        self.folders = list.clone();
        self.send(Ev::Folders(self.idx, list));
        Ok(())
    }

    fn open(&mut self, folder: &str) -> Result<(), E> {
        let (exists, validity) = self.select(folder)?;
        if exists == 0 {
            self.send(Ev::List(self.idx, folder.to_string(), vec![], validity));
            return Ok(());
        }
        let lo = exists.saturating_sub(LIST_LIMIT - 1).max(1);
        let mut items: Vec<Summary> = vec![];
        {
            let sess = self.sess()?;
            let fetches = sess.fetch(format!("{lo}:{exists}"), "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])")?;
            for f in fetches.iter() {
                let Some(uid) = f.uid else { continue };
                let mut s = parse_summary(uid, f.header().unwrap_or(b""), f.size.unwrap_or(0));
                if f.flags().iter().any(|fl| matches!(fl, imap::types::Flag::Deleted)) {
                    continue; // zum Löschen markiert → nicht anzeigen
                }
                for fl in f.flags() {
                    match fl {
                        imap::types::Flag::Seen => s.seen = true,
                        imap::types::Flag::Flagged => s.flagged = true,
                        imap::types::Flag::Answered => s.answered = true,
                        _ => {}
                    }
                }
                items.push(s);
            }
        }
        items.sort_by(|a, b| b.date.cmp(&a.date).then(b.uid.cmp(&a.uid)));

        let is_inbox = self.folders.iter().any(|f| f.name == folder && f.role == Role::Inbox) || folder.eq_ignore_ascii_case("INBOX");
        if is_inbox {
            let newest = items.iter().map(|s| s.uid).max().unwrap_or(0);
            if let Some(last) = self.last_inbox_uid {
                let fresh: Vec<&Summary> = items.iter().filter(|s| s.uid > last && !s.seen).collect();
                if let Some(first) = fresh.first() {
                    self.send(Ev::NewMail(
                        self.idx,
                        fresh.len() as u32,
                        first.from_name.clone(),
                        first.subject.clone(),
                    ));
                }
            }
            self.last_inbox_uid = Some(newest.max(self.last_inbox_uid.unwrap_or(0)));
        }

        let pre: Vec<u32> = items
            .iter()
            .filter(|s| s.size <= PREFETCH_MAX_SIZE)
            .take(PREFETCH)
            .map(|s| s.uid)
            .collect();
        self.send(Ev::List(self.idx, folder.to_string(), items, validity));

        if !pre.is_empty() {
            let set = pre.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
            let sess = self.sess()?;
            let fetches = sess.uid_fetch(set, "(UID BODY.PEEK[])")?;
            let bodies: Vec<Full> = fetches.iter().filter_map(|f| Some(parse_full(f.uid?, f.body()?))).collect();
            self.send(Ev::Bodies(self.idx, folder.to_string(), bodies));
        }
        Ok(())
    }

    fn logout(&mut self) {
        if let Some(s) = self.session.as_mut() {
            let _ = s.logout();
        }
        self.session = None;
    }
}

/// Griff auf einen IMAP-Thread: Befehle schicken, sofort stoppen.
pub struct WorkerHandle {
    tx: mpsc::Sender<Cmd>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl WorkerHandle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
    /// Beendet den Thread: noch wartende Befehle werden übersprungen.
    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Quit);
    }
}

/// Startet den IMAP-Thread eines Kontos.
pub fn spawn(idx: usize, gen: u64, acc: Account, pw: String, tx: async_channel::Sender<Tagged>) -> WorkerHandle {
    let (ctx, crx) = mpsc::channel::<Cmd>();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::Builder::new()
        .name(format!("imap-{idx}"))
        .spawn(move || {
            let mut w = Worker::new(idx, gen, acc, pw, tx);
            for cmd in crx {
                if matches!(cmd, Cmd::Quit) || stop2.load(std::sync::atomic::Ordering::SeqCst) {
                    w.logout();
                    break;
                }
                w.send(Ev::Busy(idx, true));
                if let Err(e) = w.exec(&cmd) {
                    w.send(Ev::Error(idx, e));
                    // Fehlgeschlagene Änderung (Löschen/Verschieben/Flag): Liste vom Server
                    // neu laden, damit die Anzeige wieder dem echten Stand entspricht.
                    if let Cmd::MoveRole(f, ..) | Cmd::Move(f, ..) | Cmd::Delete(f, _) | Cmd::Flag(f, ..) = &cmd {
                        if !stop2.load(std::sync::atomic::Ordering::SeqCst) {
                            let _ = w.exec(&Cmd::Open(f.clone()));
                        }
                    }
                }
                w.send(Ev::Busy(idx, false));
            }
        })
        .expect("IMAP-Thread");
    WorkerHandle { tx: ctx, stop }
}

// ------------------------------------------------------------------ SMTP

/// Zerlegt eine Empfängerliste an Komma/Semikolon – aber nicht innerhalb von
/// "…" oder <…> (Namen wie „Müller, Jürgen“ bleiben zusammen).
pub fn split_recipients(list: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let (mut quoted, mut angle) = (false, false);
    let mut chars = list.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                continue;
            }
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && !angle => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Ein Empfänger „Name <adresse>“, „"Name, X" <adresse>“ oder nur „adresse“.
/// Der Name darf beliebige Zeichen enthalten (wird beim Senden korrekt kodiert).
pub fn parse_mailbox(s: &str) -> Result<lettre::message::Mailbox, String> {
    let s = s.trim();
    let (name, addr) = match (s.rfind('<'), s.rfind('>')) {
        (Some(a), Some(b)) if a < b => (s[..a].trim(), s[a + 1..b].trim()),
        _ => ("", s),
    };
    let name = name.trim_matches('"').replace("\\\"", "\"").trim().to_string();
    let address: lettre::Address = addr.parse().map_err(|_| format!("Ungültige Adresse: {s}"))?;
    Ok(lettre::message::Mailbox::new(
        if name.is_empty() { None } else { Some(name) },
        address,
    ))
}

fn mailboxes(list: &str) -> Result<Vec<lettre::message::Mailbox>, String> {
    split_recipients(list).iter().map(|s| parse_mailbox(s)).collect()
}

/// Anzeige-/Bearbeitungsform „Name <adresse>“; Namen mit Sonderzeichen in Anführungszeichen.
pub fn format_mailbox(name: &str, addr: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name == addr {
        return addr.to_string();
    }
    if name.contains([',', ';', '"', '<', '>', '@', ':']) {
        format!("\"{}\" <{addr}>", name.replace('"', "\\\""))
    } else {
        format!("{name} <{addr}>")
    }
}

pub fn build_message(acc: &Account, d: &Draft) -> Result<lettre::Message, String> {
    use lettre::message::{header::ContentType, Attachment as LAtt, MultiPart, SinglePart};
    let from_addr: lettre::Address = acc
        .email
        .trim()
        .parse()
        .map_err(|_| format!("Ungültige Absenderadresse: {}", acc.email))?;
    // Anzeigename: leer, gleich der Adresse oder selbst eine Adresse → weglassen
    let name = acc.name.trim();
    let name = if name.is_empty() || name.contains('@') || name.eq_ignore_ascii_case(acc.email.trim()) {
        None
    } else {
        Some(name.to_string())
    };
    let from = lettre::message::Mailbox::new(name, from_addr);
    let to = mailboxes(&d.to)?;
    let cc = mailboxes(&d.cc)?;
    if to.is_empty() && cc.is_empty() {
        return Err("Bitte mindestens einen Empfänger angeben.".into());
    }
    let mut b = lettre::Message::builder().from(from).subject(d.subject.clone());
    for t in to {
        b = b.to(t);
    }
    for c in cc {
        b = b.cc(c);
    }
    if !d.in_reply_to.trim().is_empty() {
        b = b.in_reply_to(d.in_reply_to.trim().to_string());
    }
    if !d.references.trim().is_empty() {
        b = b.references(d.references.trim().to_string());
    }
    let ct_of = |mime: &str| ContentType::parse(mime).unwrap_or(ContentType::parse("application/octet-stream").expect("mime"));
    // Bilder im Text: multipart/alternative( Text , multipart/related( HTML , Bilder ) )
    let body_part: Option<MultiPart> = d.html.as_ref().map(|html| {
        let mut related = MultiPart::related().singlepart(SinglePart::html(html.clone()));
        for i in &d.inline {
            related = related.singlepart(LAtt::new_inline(i.cid.clone()).body(i.data.clone(), ct_of(&i.mime)));
        }
        MultiPart::alternative()
            .singlepart(SinglePart::plain(d.body.clone()))
            .multipart(related)
    });
    let msg = match (body_part, d.attachments.is_empty()) {
        (None, true) => b.header(ContentType::TEXT_PLAIN).body(d.body.clone()),
        (Some(alt), true) => b.multipart(alt),
        (body, false) => {
            let mut mp = match body {
                Some(alt) => MultiPart::mixed().multipart(alt),
                None => MultiPart::mixed().singlepart(SinglePart::plain(d.body.clone())),
            };
            for a in &d.attachments {
                mp = mp.singlepart(LAtt::new(a.name.clone()).body(a.data.clone(), ct_of(&a.mime)));
            }
            b.multipart(mp)
        }
    };
    msg.map_err(|e| e.to_string())
}

fn transport(acc: &Account, pw: &str) -> Result<lettre::SmtpTransport, String> {
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    let host = acc.smtp_host.trim();
    let user = login_user(acc);
    let tls = TlsParameters::builder(host.to_string())
        .dangerous_accept_invalid_certs(acc.insecure)
        .build()
        .map_err(|e| e.to_string())?;
    let tls = if acc.smtp_tls() { Tls::Wrapper(tls) } else { Tls::Required(tls) };
    Ok(lettre::SmtpTransport::builder_dangerous(host)
        .port(acc.smtp_port)
        .tls(tls)
        .credentials(Credentials::new(user.to_string(), pw.to_string()))
        .timeout(Some(Duration::from_secs(60)))
        .build())
}

/// Sendet die Nachricht und gibt die Rohdaten (für „Gesendet“) zurück.
pub fn send(acc: &Account, pw: &str, d: &Draft) -> Result<Vec<u8>, String> {
    use lettre::Transport;
    let msg = build_message(acc, d)?;
    let raw = msg.formatted();
    transport(acc, pw)?.send(&msg).map_err(|e| format!("Senden fehlgeschlagen – {e}"))?;
    Ok(raw)
}

/// Prüft IMAP-Anmeldung und SMTP-Verbindung (für den Konto-Dialog).
pub fn test_account(acc: &Account, pw: &str) -> Result<(), String> {
    let mut s = connect(acc, pw)?;
    let _ = s.logout();
    let ok = transport(acc, pw)?
        .test_connection()
        .map_err(|e| format!("SMTP-Server {}:{} – {e}", acc.smtp_host, acc.smtp_port))?;
    if !ok {
        return Err(format!("SMTP-Server {}:{} antwortet nicht.", acc.smtp_host, acc.smtp_port));
    }
    Ok(())
}

// ------------------------------------------------------------------ Signatur

/// Bereinigt eine Signatur: Zeilenenden vereinheitlichen, einen vom Nutzer
/// selbst getippten Trenner „-- “ entfernen, Leerzeilen am Rand kürzen.
pub fn clean_signature(sig: &str) -> String {
    let sig = sig.replace("\r\n", "\n");
    let mut lines: Vec<&str> = sig.lines().collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.first().is_some_and(|l| l.trim_end() == "--") {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
}

/// Text + Signatur + Rest (z. B. Zitat). Bei neuen Nachrichten steht die Signatur
/// mit dem Standard-Trenner „-- “ am Ende. Folgt noch ein Zitat (Antwort,
/// Weiterleitung), steht sie darüber – dann ohne Trenner, denn laut RFC 3676 gilt
/// alles nach „-- “ als Signatur und würde beim Empfänger samt Zitat ausgeblendet.
pub fn with_signature(top: &str, rest: &str, sig: &str) -> String {
    let sig = clean_signature(sig);
    if sig.is_empty() {
        return format!("{top}{rest}");
    }
    let top = top.trim_end();
    let block = if rest.trim().is_empty() { format!("-- \n{sig}") } else { sig };
    if top.is_empty() {
        format!("\n\n{block}{rest}")
    } else {
        format!("{top}\n\n{block}{rest}")
    }
}

/// Tauscht beim Absenderwechsel nur den Signaturblock aus, nicht zufällige
/// Treffer im eigenen Text: „-- \nalt“ am Ende bzw. „alt“ direkt vor dem Zitat.
pub fn swap_signature(text: &str, old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }
    let quote_starts = ["\n\nAm ", "\n\n---------- Weitergeleitete Nachricht"];
    let quote_pos = quote_starts.iter().filter_map(|q| text.find(q)).min();
    if !old.is_empty() {
        let trimmed = text.trim_end();
        let dashed = format!("-- \n{old}");
        if trimmed.ends_with(&dashed) {
            let head = trimmed[..trimmed.len() - dashed.len()].trim_end();
            return Some(if new.is_empty() {
                head.to_string()
            } else {
                format!("{head}\n\n-- \n{new}")
            });
        }
        if let Some(q) = quote_pos {
            if text[..q].ends_with(old) {
                let start = q - old.len();
                return Some(format!("{}{new}{}", &text[..start], &text[q..]));
            }
        }
        return None; // Signatur wurde bearbeitet → nichts anfassen
    }
    if new.is_empty() {
        return None;
    }
    // bisher keine Signatur → neue an der richtigen Stelle einsetzen
    Some(match quote_pos {
        Some(q) => with_signature(&text[..q], &text[q..], new),
        None => with_signature(text, "", new),
    })
}

// ------------------------------------------------------------------ Antworten / Weiterleiten

fn strip_prefixes(subject: &str) -> &str {
    let mut s = subject.trim();
    loop {
        let lower = s.to_lowercase();
        let cut = ["re:", "aw:", "fw:", "fwd:", "wg:"]
            .iter()
            .find(|p| lower.starts_with(*p))
            .map(|p| p.len());
        match cut {
            Some(n) => s = s[n..].trim_start(),
            None => return s,
        }
    }
}

fn quote(text: &str) -> String {
    text.lines()
        .map(|l| if l.starts_with('>') { format!(">{l}") } else { format!("> {l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn reply_draft(m: &Full, own: &str, all: bool, when: &str) -> Draft {
    let to = if m.reply_to.is_empty() {
        format_mailbox(&m.from_name, &m.from_addr)
    } else {
        m.reply_to.clone()
    };
    let own_l = own.to_lowercase();
    let cc = if all {
        m.to.iter()
            .chain(m.cc.iter())
            .filter(|a| !a.to_lowercase().contains(&own_l) && !a.to_lowercase().contains(&m.from_addr.to_lowercase()))
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        String::new()
    };
    let refs = if m.message_id.is_empty() {
        m.references.clone()
    } else {
        format!("{} <{}>", m.references, m.message_id).trim().to_string()
    };
    let header_plain = format!("Am {when} schrieb {}:", m.from_name);
    let header_html = format!(
        "Am {} schrieb {} &lt;{}&gt;:",
        crate::html::escape(when),
        crate::html::escape(&m.from_name),
        crate::html::escape(&m.from_addr)
    );
    let q = quote_from(m, header_plain.clone(), header_html, true);
    Draft {
        to,
        cc,
        subject: format!("Re: {}", strip_prefixes(&m.subject)),
        body: format!("\n\n{header_plain}\n{}\n", quote(&m.text)),
        quote: q,
        in_reply_to: if m.message_id.is_empty() {
            String::new()
        } else {
            format!("<{}>", m.message_id)
        },
        references: refs,
        attachments: vec![],
        answers: None,
        html: None,
        inline: vec![],
    }
}

pub fn forward_draft(m: &Full, when: &str) -> Draft {
    let header_plain = "---------- Weitergeleitete Nachricht ----------".to_string();
    let e = crate::html::escape;
    let header_html = format!(
        "<b>---------- Weitergeleitete Nachricht ----------</b><br>Von: {} &lt;{}&gt;<br>Datum: {}<br>Betreff: {}<br>An: {}",
        e(&m.from_name),
        e(&m.from_addr),
        e(when),
        e(&m.subject),
        e(&m.to.join(", "))
    );
    let q = quote_from(m, header_plain.clone(), header_html, false);
    // Bilder, die schon im Original-HTML stehen, nicht zusätzlich als Anhang schicken
    let attachments = m
        .attachments
        .iter()
        .filter(|a| !q.as_ref().is_some_and(|q| q.inline.iter().any(|i| i.data == a.data)))
        .cloned()
        .collect();
    Draft {
        subject: format!("Fwd: {}", strip_prefixes(&m.subject)),
        body: format!(
            "\n\n{header_plain}\nVon: {} <{}>\nDatum: {when}\nBetreff: {}\nAn: {}\n\n{}\n",
            m.from_name,
            m.from_addr,
            m.subject,
            m.to.join(", "),
            m.text
        ),
        attachments,
        quote: q,
        ..Default::default()
    }
}

// ------------------------------------------------------------------ Selbsttest (CI, echter Server)

/// Wartet (bis ~10 s), bis eine Mail mit diesem Betreff im Eingang liegt, und lädt sie.
fn wait_for(w: &mut Worker, rx: &async_channel::Receiver<Tagged>, subject: &str) -> Result<Full, String> {
    for _ in 0..20 {
        w.exec(&Cmd::Open("INBOX".into()))?;
        let mut uid = None;
        let mut found = None;
        for ev in drain(rx) {
            match ev {
                Ev::List(_, _, items, _) => uid = items.iter().find(|s| s.subject == subject).map(|s| s.uid),
                Ev::Bodies(_, _, b) => {
                    if let Some(f) = b.into_iter().find(|f| f.subject == subject) {
                        found = Some(f);
                    }
                }
                _ => {}
            }
        }
        if found.is_none() {
            if let Some(u) = uid {
                w.exec(&Cmd::Body("INBOX".into(), u))?;
                for ev in drain(rx) {
                    if let Ev::Body(_, _, f) = ev {
                        found = Some(f);
                    }
                }
            }
        }
        if let Some(f) = found {
            return Ok(f);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("FEHLER: Mail „{subject}“ kam nicht an"))
}

fn drain(rx: &async_channel::Receiver<Tagged>) -> Vec<Ev> {
    let mut v = vec![];
    while let Ok((_, ev)) = rx.try_recv() {
        v.push(ev);
    }
    v
}

fn check(ok: bool, what: &str, log: &mut Vec<String>) -> Result<(), String> {
    if ok {
        println!("ok   {what}");
        log.push(format!("ok   {what}"));
        Ok(())
    } else {
        Err(format!("FEHLER: {what}"))
    }
}

/// MAIL1_SELFTEST_IMAP=host:imapport:user:pass  (IMAP mit SSL/TLS)
/// optional MAIL1_SELFTEST_SMTP=port            (SMTP mit SSL/TLS, z. B. 3465)
/// optional MAIL1_SELFTEST_STARTTLS=imapport    (IMAP-Port für den STARTTLS-Test, z. B. 3143)
/// optional MAIL1_SELFTEST_UMLAUT=user:pass     (zweites Konto mit Umlaut-Passwort)
///
/// Prüft gegen einen echten Server (GreenMail in der CI): Anmelden, falsches Passwort,
/// Zertifikatsprüfung, STARTTLS-Pflicht, Ordner, Ablegen, Liste, Inhalt, Anhang,
/// Flags, Verschieben ins Archiv, SMTP-Versand mit Signatur und Empfang.
pub fn selftest_imap(spec: &str) -> Result<String, String> {
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    if parts.len() != 4 {
        return Err("Format: host:port:user:pass".into());
    }
    let mut log: Vec<String> = vec![];
    let host = parts[0];
    let acc = Account {
        id: "selftest".into(),
        name: "Selbst Test".into(),
        email: format!("{}@localhost", parts[2]),
        user: parts[2].into(),
        imap_host: host.into(),
        imap_port: parts[1].parse().map_err(|_| "Port")?,
        imap_security: crate::config::Security::Tls,
        smtp_host: host.into(),
        smtp_port: std::env::var("MAIL1_SELFTEST_SMTP")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(3465),
        smtp_security: crate::config::Security::Tls,
        insecure: true,
        signature: "Selbsttest-Signatur\nthisismade MAIL-1".into(),
        ..Default::default()
    };
    let pw = parts[3];

    // --- Sicherheit: Zertifikat wird geprüft (selbstsigniert → muss scheitern)
    let strict = Account {
        insecure: false,
        ..acc.clone()
    };
    match connect(&strict, pw) {
        Err(e) => check(e.contains("TLS"), &format!("ungültiges Zertifikat abgelehnt ({e})"), &mut log)?,
        Ok(_) => return Err("FEHLER: Verbindung trotz ungültigem Zertifikat aufgebaut".into()),
    }
    // --- falsches Passwort → klare Ablehnung
    match connect(&acc, "falsches-passwort") {
        Err(e) => check(
            e.contains("abgelehnt") || e.contains("fehlgeschlagen"),
            &format!("falsches Passwort abgelehnt ({e})"),
            &mut log,
        )?,
        Ok(_) => return Err("FEHLER: Anmeldung mit falschem Passwort akzeptiert".into()),
    }
    // --- STARTTLS: entweder verschlüsselt oder Abbruch – nie unverschlüsselt weiter
    if let Some(p) = std::env::var("MAIL1_SELFTEST_STARTTLS").ok().and_then(|p| p.parse::<u16>().ok()) {
        let st = Account {
            imap_port: p,
            imap_security: crate::config::Security::StartTls,
            ..acc.clone()
        };
        match connect(&st, pw) {
            Ok(mut s) => {
                let _ = s.logout();
                println!("ok   STARTTLS: verschlüsselt verbunden und angemeldet");
                log.push("ok   STARTTLS: verschlüsselt verbunden und angemeldet".into());
            }
            Err(e) => check(
                e.contains("kein STARTTLS") || e.contains("TLS"),
                &format!("STARTTLS nicht möglich → kein unverschlüsselter Fallback ({e})"),
                &mut log,
            )?,
        }
    }
    // --- Umlaut-Passwort (AUTHENTICATE PLAIN)
    let mut caps_plain = false;
    if let Ok(mut c) = open_client(&acc) {
        if let Ok(caps) = c.capabilities() {
            caps_plain = caps.has_str("AUTH=PLAIN");
            println!("info Server bietet AUTH=PLAIN: {caps_plain}");
        }
    }
    if let Ok(u) = std::env::var("MAIL1_SELFTEST_UMLAUT") {
        if let Some((user, upw)) = u.split_once(':') {
            let ua = Account {
                user: user.into(),
                email: format!("{user}@localhost"),
                ..acc.clone()
            };
            // SMTP (AUTH PLAIN, UTF-8) zeigt, ob der Server das Passwort korrekt kennt
            let smtp_ok = send(
                &ua,
                upw,
                &Draft {
                    to: ua.email.clone(),
                    subject: "Umlaut".into(),
                    body: "x".into(),
                    ..Default::default()
                },
            );
            println!(
                "info SMTP mit Umlaut-Passwort: {}",
                match &smtp_ok {
                    Ok(_) => "ok".to_string(),
                    Err(e) => e.clone(),
                }
            );
            match connect(&ua, upw) {
                Ok(mut s) => {
                    let _ = s.logout();
                    println!("ok   IMAP-Anmeldung mit Umlaut-Passwort");
                    log.push("ok   IMAP-Anmeldung mit Umlaut-Passwort".into());
                }
                Err(e) if smtp_ok.is_ok() && !caps_plain => {
                    // Server kennt das Passwort (SMTP klappt), bietet für IMAP aber nur LOGIN,
                    // das laut RFC 3501 keine Umlaute übertragen kann → Grenze des Servers.
                    println!("info IMAP-Umlaut-Passwort vom Server abgelehnt (kein AUTH=PLAIN): {e}");
                    log.push("info IMAP-Umlaut: Server ohne AUTH=PLAIN (Servergrenze)".into());
                }
                Err(e) => return Err(format!("FEHLER: Umlaut-Passwort – {e}")),
            }
        }
    }

    let (tx, rx) = async_channel::unbounded();
    let mut w = Worker::new(0, 1, acc.clone(), pw.into(), tx);
    let subject = "MAIL-1 Selbsttest Übermorgen";
    let d = Draft {
        to: "test@localhost".into(),
        subject: subject.into(),
        body: "Hallo,\n\ndas ist ein Test mit Umlauten: äöü ß.".into(),
        attachments: vec![Attachment {
            name: "notiz.txt".into(),
            mime: "text/plain".into(),
            data: b"Anhang-Inhalt".to_vec(),
        }],
        ..Default::default()
    };
    let raw = build_message(&acc, &d)?.formatted();
    {
        let s = w.sess().map_err(|e| e.msg)?;
        s.append("INBOX", &raw).finish().map_err(|e| e.to_string())?;
    }
    log.push("ok   Anmeldung (SSL/TLS) und Nachricht ablegen".into());
    w.exec(&Cmd::Sync)?;
    w.exec(&Cmd::Open("INBOX".into()))?;
    let mut uid = None;
    let mut got_body = false;
    for ev in drain(&rx) {
        match ev {
            Ev::List(_, _, items, _) => uid = items.iter().find(|s| s.subject == subject).map(|s| (s.uid, s.attach)),
            Ev::Bodies(_, _, b) => got_body = b.iter().any(|f| f.text.contains("äöü") && f.attachments.len() == 1),
            Ev::Error(_, e) => return Err(e),
            _ => {}
        }
    }
    let (uid, attach) = uid.ok_or("FEHLER: Testnachricht nicht in der Liste")?;
    check(attach, "Anhang in der Liste erkannt", &mut log)?;
    check(got_body, "Inhalt mit Umlauten und Anhang geladen", &mut log)?;
    w.exec(&Cmd::Flag("INBOX".into(), uid, "\\Flagged", true))?;
    w.exec(&Cmd::Body("INBOX".into(), uid))?;
    w.exec(&Cmd::MoveRole("INBOX".into(), uid, Role::Archive))?;
    w.exec(&Cmd::Sync)?;
    let archive = w
        .folders
        .iter()
        .find(|f| f.role == Role::Archive)
        .map(|f| f.name.clone())
        .ok_or("Kein Archiv")?;
    w.exec(&Cmd::Open(archive.clone()))?;
    let archived = drain(&rx)
        .into_iter()
        .any(|ev| matches!(ev, Ev::List(_, f, items, _) if f == archive && items.iter().any(|s| s.subject == subject && s.flagged)));
    check(archived, "markiert + ins Archiv verschoben", &mut log)?;
    // in einen eigenen Ordner verschieben
    {
        let s = w.sess().map_err(|e| e.msg)?;
        let _ = s.create("Projekte"); // existiert evtl. schon
    }
    w.exec(&Cmd::Sync)?;
    w.exec(&Cmd::Move(archive.clone(), uid, "Projekte".into()))?;
    w.exec(&Cmd::Open("Projekte".into()))?;
    let moved = drain(&rx)
        .into_iter()
        .any(|ev| matches!(ev, Ev::List(_, f, items, _) if f == "Projekte" && items.iter().any(|s| s.subject == subject)));
    check(moved, "in eigenen Ordner „Projekte“ verschoben", &mut log)?;
    check(
        w.exec(&Cmd::Move("Projekte".into(), 1, "GibtEsNicht".into())).is_err(),
        "Verschieben in fehlenden Ordner wird abgelehnt",
        &mut log,
    )?;
    // Ordnerverwaltung: anlegen, Unterordner mit Umlauten, umbenennen, löschen
    w.exec(&Cmd::CreateFolder(None, "Kunden".into()))?;
    let kunden = w
        .folders
        .iter()
        .find(|f| f.label == "Kunden")
        .map(|f| f.name.clone())
        .ok_or("FEHLER: Ordner Kunden fehlt")?;
    w.exec(&Cmd::CreateFolder(Some(kunden.clone()), "Müller GmbH".into()))?;
    let sub = w
        .folders
        .iter()
        .find(|f| f.label == "Müller GmbH")
        .cloned()
        .ok_or("FEHLER: Unterordner fehlt")?;
    check(
        sub.depth >= 1 && sub.name.starts_with(&kunden),
        &format!("Unterordner mit Umlaut angelegt ({})", sub.name),
        &mut log,
    )?;
    check(
        w.exec(&Cmd::CreateFolder(Some(kunden.clone()), "Müller GmbH".into())).is_err(),
        "doppelter Ordnername wird abgelehnt",
        &mut log,
    )?;
    w.exec(&Cmd::Move("Projekte".into(), uid, sub.name.clone()))?;
    w.exec(&Cmd::RenameFolder(sub.name.clone(), "Müller AG".into()))?;
    let renamed = w
        .folders
        .iter()
        .find(|f| f.label == "Müller AG")
        .cloned()
        .ok_or("FEHLER: Umbenennen")?;
    check(
        !w.folders.iter().any(|f| f.label == "Müller GmbH"),
        "Unterordner umbenannt",
        &mut log,
    )?;
    w.exec(&Cmd::Open(renamed.name.clone()))?;
    let kept = drain(&rx)
        .into_iter()
        .any(|ev| matches!(ev, Ev::List(_, f, items, _) if f == renamed.name && items.iter().any(|s| s.subject == subject)));
    check(kept, "Nachricht bleibt beim Umbenennen erhalten", &mut log)?;
    w.exec(&Cmd::DeleteFolder(renamed.name.clone()))?;
    w.exec(&Cmd::DeleteFolder(kunden.clone()))?;
    check(
        !w.folders.iter().any(|f| f.label == "Kunden" || f.label == "Müller AG"),
        "Ordner gelöscht",
        &mut log,
    )?;
    check(
        w.exec(&Cmd::DeleteFolder("INBOX".into())).is_err(),
        "Eingang ist vor dem Löschen geschützt",
        &mut log,
    )?;

    // Verbindungsabbruch simulieren: Sitzung wegwerfen, nächster Befehl muss neu verbinden
    w.session = None;
    w.exec(&Cmd::Open("INBOX".into()))?;
    check(
        !drain(&rx).iter().any(|e| matches!(e, Ev::Error(..))),
        "Wiederverbindung nach Abbruch",
        &mut log,
    )?;

    // --- SMTP: verschlüsselt senden (mit Signatur), dann per IMAP empfangen
    if std::env::var("MAIL1_SELFTEST_SMTP").is_ok() {
        let smtp_subject = "MAIL-1 SMTP-Test Grüße";
        let sd = Draft {
            to: acc.email.clone(),
            subject: smtp_subject.into(),
            body: with_signature("Gesendet über SMTP mit SSL/TLS. äöü", "", &acc.signature),
            ..Default::default()
        };
        // falsches Passwort muss scheitern
        check(
            send(&acc, "falsches-passwort", &sd).is_err(),
            "SMTP lehnt falsches Passwort ab",
            &mut log,
        )?;
        // ungültiges Zertifikat muss scheitern
        check(send(&strict, pw, &sd).is_err(), "SMTP verweigert ungültiges Zertifikat", &mut log)?;
        if let Some(p) = std::env::var("MAIL1_SELFTEST_SMTP_STARTTLS")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
        {
            let st = Account {
                smtp_port: p,
                smtp_security: crate::config::Security::StartTls,
                ..acc.clone()
            };
            match send(
                &st,
                pw,
                &Draft {
                    subject: "STARTTLS-Test".into(),
                    ..sd.clone()
                },
            ) {
                Ok(_) => {
                    println!("ok   SMTP STARTTLS: verschlüsselt gesendet");
                    log.push("ok   SMTP STARTTLS: verschlüsselt gesendet".into());
                }
                Err(e) => check(
                    e.to_lowercase().contains("tls"),
                    &format!("SMTP ohne STARTTLS → Abbruch statt unverschlüsselt ({e})"),
                    &mut log,
                )?,
            }
        }
        let sent_raw = send(&acc, pw, &sd)?;
        log.push("ok   SMTP-Versand (SSL/TLS, Anmeldung)".into());
        w.exec(&Cmd::StoreSent(sent_raw))?;
        let mut found: Option<Full> = None;
        for _ in 0..20 {
            w.exec(&Cmd::Open("INBOX".into()))?;
            let mut list_uid = None;
            for ev in drain(&rx) {
                match ev {
                    Ev::List(_, _, items, _) => list_uid = items.iter().find(|s| s.subject == smtp_subject).map(|s| s.uid),
                    Ev::Bodies(_, _, b) => {
                        if let Some(f) = b.into_iter().find(|f| f.subject == smtp_subject) {
                            found = Some(f);
                        }
                    }
                    _ => {}
                }
            }
            if found.is_none() {
                if let Some(u) = list_uid {
                    w.exec(&Cmd::Body("INBOX".into(), u))?;
                    for ev in drain(&rx) {
                        if let Ev::Body(_, _, f) = ev {
                            found = Some(f);
                        }
                    }
                }
            }
            if found.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let f = found.ok_or("FEHLER: per SMTP gesendete Mail kam nicht an")?;
        check(f.text.contains("äöü"), "empfangene Mail: Umlaute korrekt", &mut log)?;
        check(
            f.text.contains("-- \nSelbsttest-Signatur\nthisismade MAIL-1"),
            "empfangene Mail: Signatur mit Trenner „-- “",
            &mut log,
        )?;
        check(f.from_name == "Selbst Test", "empfangene Mail: Absendername", &mut log)?;
        // --- Bilder im Text senden und empfangen
        let img = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 7, 7, 7];
        let i_subject = "Bild im Text";
        send(
            &acc,
            pw,
            &Draft {
                to: acc.email.clone(),
                subject: i_subject.into(),
                body: "Oben\n[Bild: foto.png]\nUnten".into(),
                html: Some("<div>Oben</div><div><img src=\"cid:bild1@test\"></div><div>Unten</div>".into()),
                inline: vec![crate::html::Inline {
                    cid: "bild1@test".into(),
                    mime: "image/png".into(),
                    data: img.clone(),
                }],
                ..Default::default()
            },
        )?;
        let got = wait_for(&mut w, &rx, i_subject)?;
        let doc = crate::html::prepare(got.html.as_deref().unwrap_or(""), &got.inline, &got.image_attachments(), false);
        check(
            doc.contains(&crate::html::base64(&img)) && doc.find("Oben") < doc.find(&crate::html::base64(&img)),
            "Mail mit Bild im Text gesendet und Bild an der richtigen Stelle empfangen",
            &mut log,
        )?;

        // --- Antwort auf die gestaltete Mail: Original als HTML mit Bild mitsenden
        let mut rd = reply_draft(&got, "niemand@localhost", false, "heute");
        let q = rd.quote.clone().ok_or("FEHLER: kein HTML-Zitat erzeugt")?;
        rd.body = with_signature("Danke für das Bild!", &rd.body, &acc.signature);
        let (user, _) = split_at_quote(&rd.body, &q).ok_or("FEHLER: Zitat-Kopf fehlt")?;
        let (doc, inline) = html_with_quote(&crate::html::text_to_html(user), vec![], &q);
        rd.html = Some(doc);
        rd.inline = inline;
        send(&acc, pw, &rd).map_err(|e| format!("FEHLER: HTML-Antwort senden – {e}"))?;
        let back = wait_for(&mut w, &rx, &format!("Re: {i_subject}"))?;
        let bdoc = crate::html::prepare(back.html.as_deref().unwrap_or(""), &back.inline, &back.image_attachments(), false);
        check(
            bdoc.contains("Danke für das Bild!")
                && bdoc.contains("blockquote")
                && bdoc.contains("Oben")
                && bdoc.contains(&crate::html::base64(&img)),
            "Antwort enthält das Original als HTML mit Bild",
            &mut log,
        )?;
        let fd = forward_draft(&got, "heute");
        let fq = fd.quote.clone().ok_or("FEHLER: kein HTML beim Weiterleiten")?;
        let (fdoc, finline) = html_with_quote(&crate::html::text_to_html("Schau mal:"), vec![], &fq);
        send(
            &acc,
            pw,
            &Draft {
                to: acc.email.clone(),
                html: Some(fdoc),
                inline: finline,
                ..fd
            },
        )
        .map_err(|e| format!("FEHLER: HTML-Weiterleitung – {e}"))?;
        let fw = wait_for(&mut w, &rx, &format!("Fwd: {i_subject}"))?;
        let fwdoc = crate::html::prepare(fw.html.as_deref().unwrap_or(""), &fw.inline, &fw.image_attachments(), false);
        check(
            fwdoc.contains("Weitergeleitete Nachricht") && fwdoc.contains(&crate::html::base64(&img)),
            "Weiterleitung enthält das Original als HTML mit Bild",
            &mut log,
        )?;

        // --- Antworten: auf eine Mail eines Absenders mit Komma/Klammern im Namen
        let tricky = Account {
            name: "Müller, Jürgen (Studio) Dr.".into(),
            ..acc.clone()
        };
        let q_subject = "Frage zur Gerätefront";
        send(
            &tricky,
            pw,
            &Draft {
                to: acc.email.clone(),
                subject: q_subject.into(),
                body: "Passt das so?".into(),
                ..Default::default()
            },
        )?;
        let original = wait_for(&mut w, &rx, q_subject)?;
        check(
            original.from_name == "Müller, Jürgen (Studio) Dr.",
            "Name mit Komma/Klammern korrekt empfangen",
            &mut log,
        )?;
        let mut rd = reply_draft(&original, "niemand@localhost", false, "heute");
        rd.body = with_signature("Ja, passt.", &rd.body, &acc.signature);
        println!("info Antwort an: {}", rd.to);
        send(&acc, pw, &rd).map_err(|e| format!("FEHLER: Antwort senden – {e}"))?;
        let reply = wait_for(&mut w, &rx, &format!("Re: {q_subject}"))?;
        check(
            reply.text.contains("Ja, passt.") && reply.text.contains("> Passt das so?"),
            "Antwort gesendet und empfangen (mit Zitat)",
            &mut log,
        )?;
        check(
            reply.references.contains(&original.message_id),
            "Antwort verweist auf das Original (References)",
            &mut log,
        )?;
        // Allen antworten mit Kopie
        let ra = reply_draft(&original, "niemand@localhost", true, "heute");
        send(
            &acc,
            pw,
            &Draft {
                cc: acc.email.clone(),
                ..ra
            },
        )
        .map_err(|e| format!("FEHLER: Allen antworten – {e}"))?;
        log.push("ok   Allen antworten gesendet".into());

        w.exec(&Cmd::Sync)?;
        let sent_ok = w.folders.iter().any(|x| x.role == Role::Sent && x.total > 0);
        check(sent_ok, "Kopie im Ordner „Gesendet“", &mut log)?;
    }
    w.logout();
    Ok(format!("\n{}", log.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf7() {
        assert_eq!(decode_utf7("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(decode_utf7("Gel&APY-scht"), "Gelöscht");
        assert_eq!(decode_utf7("A&-B"), "A&B");
        assert_eq!(decode_utf7("INBOX"), "INBOX");
        for s in ["Entwürfe", "Müller & Söhne", "Bestätigungen 2026", "日本語", "A&B", "Emoji 📬 Post"] {
            assert_eq!(decode_utf7(&encode_utf7(s)), s, "{s}");
        }
        assert_eq!(encode_utf7("Entwürfe"), "Entw&APw-rfe");
        assert_eq!(encode_utf7("A&B"), "A&-B");
        assert!(check_folder_name("Kunden", ".").is_ok());
        assert!(check_folder_name("a.b", ".").is_err());
        assert!(check_folder_name("  ", "/").is_err());
        assert!(check_folder_name("inbox", "/").is_err());
    }

    #[test]
    fn roles() {
        assert_eq!(role_of("INBOX", "[]"), Role::Inbox);
        assert_eq!(role_of("[Gmail]/Gesendet", "[Extension(\"\\\\Sent\")]"), Role::Sent);
        assert_eq!(role_of("Papierkorb", "[]"), Role::Trash);
        assert_eq!(role_of("INBOX.Entw&APw-rfe", "[]"), Role::Drafts);
        assert_eq!(role_of("Projekte", "[]"), Role::Other);
    }

    const RAW: &[u8] = b"From: \"Lena Hartmann\" <lena@example.org>\r\nTo: ich@example.org, Jonas <jonas@example.org>\r\nSubject: =?UTF-8?Q?Gr=C3=BC=C3=9Fe?=\r\nDate: Sat, 28 Nov 2026 18:42:00 +0100\r\nMessage-ID: <abc@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHallo,\r\n\r\n> zitat\r\nwie geht's?\r\n-- \r\nLena\r\n";

    #[test]
    fn parse() {
        let s = parse_summary(7, RAW, 100);
        assert_eq!(s.from_name, "Lena Hartmann");
        assert_eq!(s.subject, "Grüße");
        assert!(s.date > 0);
        let f = parse_full(7, RAW);
        assert_eq!(f.to.len(), 2);
        assert_eq!(f.message_id, "abc@example.org");
        assert_eq!(preview_of(&f.text), "Hallo, wie geht's?");
    }

    #[test]
    fn reply() {
        let f = parse_full(7, RAW);
        let r = reply_draft(&f, "ich@example.org", true, "Sa 28.11.2026 18:42");
        assert_eq!(r.subject, "Re: Grüße");
        assert_eq!(r.to, "Lena Hartmann <lena@example.org>");
        assert_eq!(r.cc, "Jonas <jonas@example.org>");
        assert_eq!(r.in_reply_to, "<abc@example.org>");
        assert!(r.body.contains("> Hallo,"));
        assert_eq!(forward_draft(&f, "x").subject, "Fwd: Grüße");
    }

    #[test]
    fn signature() {
        assert_eq!(clean_signature("-- \r\nLena\r\nStudio  \n\n"), "Lena\nStudio");
        assert_eq!(with_signature("", "", "  "), "");
        assert_eq!(with_signature("", "", "Lena"), "\n\n-- \nLena");
        assert_eq!(
            with_signature("Danke!\n", "\n\nAm X schrieb Y:\n> a\n", "Lena\nStudio"),
            "Danke!\n\nLena\nStudio\n\nAm X schrieb Y:\n> a\n" // Antwort: ohne Trenner über dem Zitat
        );
        // Vorschau schneidet die Signatur ab
        assert_eq!(preview_of(&with_signature("Hallo", "", "Lena")), "Hallo");
    }

    #[test]
    fn signature_swap() {
        // neue Mail: Block am Ende
        assert_eq!(
            swap_signature("Hallo Max\n\n-- \nMax", "Max", "Lena").as_deref(),
            Some("Hallo Max\n\n-- \nLena")
        );
        // Antwort: Signatur direkt vor dem Zitat; der Name im eigenen Text bleibt
        assert_eq!(
            swap_signature("Danke Max\n\nMax\n\nAm X schrieb Y:\n> a", "Max", "Lena").as_deref(),
            Some("Danke Max\n\nLena\n\nAm X schrieb Y:\n> a")
        );
        // bearbeitete Signatur bleibt unangetastet
        assert_eq!(swap_signature("Text\n\n-- \nMax (geändert)", "Max", "Lena"), None);
        // vorher keine Signatur → einsetzen
        assert_eq!(swap_signature("Text", "", "Lena").as_deref(), Some("Text\n\n-- \nLena"));
        // auf leere Signatur wechseln → Trenner verschwindet
        assert_eq!(swap_signature("Text\n\n-- \nMax", "Max", "").as_deref(), Some("Text"));
    }

    #[test]
    fn html_with_inline_image() {
        use lettre::message::{header::ContentType, Attachment as LAtt, MultiPart, SinglePart};
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let msg = lettre::Message::builder()
            .from("A <a@example.org>".parse().unwrap())
            .to("b@example.org".parse().unwrap())
            .subject("Newsletter")
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain("Hallo Text".to_string()))
                    .multipart(
                        MultiPart::related()
                            .singlepart(SinglePart::html("<h1>Hallo</h1><img src=\"cid:logo123\">".to_string()))
                            .singlepart(LAtt::new_inline("logo123".into()).body(png.clone(), ContentType::parse("image/png").unwrap())),
                    ),
            )
            .unwrap();
        let f = parse_full(1, &msg.formatted());
        let html = f.html.clone().expect("HTML erkannt");
        assert!(html.contains("<h1>Hallo</h1>"));
        let cids: Vec<_> = f.inline.iter().filter(|i| !i.cid.is_empty()).collect();
        assert_eq!(cids.len(), 1);
        assert_eq!(cids[0].cid, "logo123");
        assert_eq!(cids[0].data, png);
        let doc = crate::html::prepare(&html, &f.inline, &f.image_attachments(), false);
        assert!(doc.contains(&format!("data:image/png;base64,{}", crate::html::base64(&png))));
        assert!(!doc.contains("cid:logo123"));
        // eingebettetes Logo wird nicht zusätzlich als Anhangbild angezeigt
        assert!(f.image_attachments().is_empty());
        // reine Textmail: kein HTML
        assert!(parse_full(2, RAW).html.is_none());
    }

    #[test]
    fn send_inline_images() {
        let png = vec![0x89, b'P', b'N', b'G', 9, 9, 9];
        let d = Draft {
            to: "a@example.org".into(),
            subject: "Bilder".into(),
            body: "Hallo\n[Bild: foto.png]\nTschüss".into(),
            html: Some("<div>Hallo</div><img src=\"cid:img1@mail1\"><div>Tschüss</div>".into()),
            inline: vec![crate::html::Inline {
                cid: "img1@mail1".into(),
                mime: "image/png".into(),
                data: png.clone(),
            }],
            attachments: vec![Attachment {
                name: "doc.txt".into(),
                mime: "text/plain".into(),
                data: b"x".to_vec(),
            }],
            ..Default::default()
        };
        let acc = Account {
            email: "ich@example.org".into(),
            ..Default::default()
        };
        let raw = build_message(&acc, &d).unwrap().formatted();
        let f = parse_full(1, &raw);
        assert!(f.text.contains("Hallo"));
        let html = f.html.clone().expect("HTML-Teil");
        assert!(html.contains("cid:img1@mail1"));
        let doc = crate::html::prepare(&html, &f.inline, &f.image_attachments(), false);
        assert!(doc.contains(&crate::html::base64(&png)), "Bild steht im Text");
        // das Bild im Text erscheint nicht zusätzlich als Bild-Anhang, das echte Dokument bleibt Anhang
        assert!(f.image_attachments().is_empty());
        assert!(f.attachments.iter().any(|a| a.name == "doc.txt"));
    }

    #[test]
    fn reply_and_forward_keep_html() {
        use lettre::message::{header::ContentType, Attachment as LAtt, MultiPart, SinglePart};
        let png = vec![0x89, b'P', b'N', b'G', 4, 4];
        let orig = lettre::Message::builder()
            .from("Studio <news@x.example>".parse().unwrap())
            .to("ich@example.org".parse().unwrap())
            .subject("Newsletter")
            .message_id(Some("<n1@x.example>".into()))
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain("Text".to_string()))
                    .multipart(
                        MultiPart::related()
                            .singlepart(SinglePart::html(
                                "<h1 style=\"color:#f60\">Gestaltet</h1><img src=\"cid:logo\"><script>alert(1)</script>".to_string(),
                            ))
                            .singlepart(LAtt::new_inline("logo".into()).body(png.clone(), ContentType::parse("image/png").unwrap())),
                    ),
            )
            .unwrap();
        let f = parse_full(1, &orig.formatted());
        let acc = Account {
            email: "ich@example.org".into(),
            ..Default::default()
        };
        for (d, cite) in [
            (reply_draft(&f, "ich@example.org", false, "heute"), true),
            (forward_draft(&f, "heute"), false),
        ] {
            let q = d.quote.clone().expect("Zitat als HTML");
            assert_eq!(q.cite, cite);
            let (user, _) = split_at_quote(&d.body, &q).expect("Kopfzeile im Text");
            assert!(user.trim().is_empty());
            let (html, inline) = html_with_quote(&crate::html::text_to_html("Meine Antwort"), vec![], &q);
            let mut sd = d.clone();
            sd.to = "a@example.org".into();
            sd.html = Some(html);
            sd.inline = inline;
            let got = parse_full(2, &build_message(&acc, &sd).unwrap().formatted());
            let h = got.html.clone().expect("HTML gesendet");
            assert!(h.contains("Meine Antwort") && h.contains("Gestaltet") && h.contains("color:#f60"));
            assert!(!h.to_ascii_lowercase().contains("<script"), "Skript entschärft");
            let doc = crate::html::prepare(&h, &got.inline, &got.image_attachments(), false);
            assert!(doc.contains(&crate::html::base64(&png)), "Originalbild mitgeschickt");
            assert!(got.image_attachments().is_empty(), "Bild nicht doppelt als Anhang");
        }
        // reine Textmail: kein HTML-Zitat
        assert!(reply_draft(&parse_full(3, RAW), "x@y", false, "heute").quote.is_none());
    }

    #[test]
    fn sender_name_variants() {
        let d = Draft {
            to: "a@example.org".into(),
            subject: "x".into(),
            body: "y".into(),
            ..Default::default()
        };
        for name in ["online@thisismade.de", "", "Dr. Max (privat)", "Müller, Jürgen", "thisismade"] {
            let acc = Account {
                name: name.into(),
                email: " online@thisismade.de ".into(),
                ..Default::default()
            };
            let raw = String::from_utf8(build_message(&acc, &d).unwrap_or_else(|e| panic!("{name}: {e}")).formatted()).unwrap();
            assert!(raw.contains("online@thisismade.de"), "{name}");
        }
        let acc = Account {
            email: "kein-at".into(),
            ..Default::default()
        };
        assert!(build_message(&acc, &d).unwrap_err().contains("Absenderadresse"));
    }

    #[test]
    fn recipients() {
        assert_eq!(
            split_recipients("\"Müller, Jürgen\" <j@x.de>, Dr. Max (Firma) <m@x.de>; a@b.c"),
            vec!["\"Müller, Jürgen\" <j@x.de>", "Dr. Max (Firma) <m@x.de>", "a@b.c"]
        );
        for s in [
            "\"Müller, Jürgen\" <j@x.de>",
            "Dr. Max (Firma) <m@x.de>",
            "a@b.c",
            "Jürgen <j@x.de>",
        ] {
            assert!(parse_mailbox(s).is_ok(), "{s}");
        }
        assert!(parse_mailbox("kein-at-zeichen").is_err());
        let mb = parse_mailbox("\"Müller, Jürgen\" <j@x.de>").unwrap();
        assert_eq!(mb.name.as_deref(), Some("Müller, Jürgen"));
        assert_eq!(format_mailbox("Müller, Jürgen", "j@x.de"), "\"Müller, Jürgen\" <j@x.de>");
        // Antwort auf Absender mit Komma im Namen lässt sich bauen
        let raw = b"From: \"Doe, John (Firma)\" <john@example.org>\r\nTo: ich@example.org\r\nSubject: Frage\r\nMessage-ID: <q1@example.org>\r\n\r\nHallo?\r\n";
        let f = parse_full(1, raw);
        let d = reply_draft(&f, "ich@example.org", true, "heute");
        let acc = Account {
            name: "Ich, Selbst".into(),
            email: "ich@example.org".into(),
            ..Default::default()
        };
        let msg = build_message(&acc, &d).expect("Antwort muss sich bauen lassen");
        let out = String::from_utf8(msg.formatted()).unwrap();
        assert!(out.contains("In-Reply-To: <q1@example.org>"));
        assert!(out.contains("john@example.org"));
    }

    #[test]
    fn build() {
        let acc = Account {
            name: "Ich".into(),
            email: "ich@example.org".into(),
            ..Default::default()
        };
        let d = Draft {
            to: "a@example.org; B <b@example.org>".into(),
            subject: "Test".into(),
            body: "Hallo".into(),
            ..Default::default()
        };
        let raw = String::from_utf8(build_message(&acc, &d).unwrap().formatted()).unwrap();
        assert!(raw.contains("Subject: Test"));
        assert!(build_message(&acc, &Draft::default()).is_err());
    }
}
