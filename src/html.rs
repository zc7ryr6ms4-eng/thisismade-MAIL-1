//! HTML-Mails: Teile zusammensetzen, eingebettete Bilder (cid:) einbinden,
//! externe Inhalte erkennen und per Content-Security-Policy sperren.
//!
//! Sicherheit: Die Anzeige läuft ohne JavaScript; die CSP verbietet Skripte,
//! Formulare, Frames und – solange nicht erlaubt – jeden Abruf aus dem Netz
//! (Tracking-Pixel). Erlaubt sind nur eingebettete Daten (data:).

use mail_parser::{Message, MimeHeaders};

/// In der Mail eingebettetes Bild bzw. eingebettete Datei (per Content-ID referenziert).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub cid: String,
    pub mime: String,
    pub data: Vec<u8>,
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn mime_of(p: &mail_parser::MessagePart) -> String {
    p.content_type()
        .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")).to_lowercase())
        .unwrap_or_else(|| "application/octet-stream".into())
}

/// Bildformate, die Browser bzw. GTK sicher anzeigen (bewusst ohne SVG: kann Skripte enthalten).
pub fn is_image(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/bmp"
    )
}

/// HTML-Fassung der Mail (nur wenn sie wirklich HTML enthält) und alle eingebetteten
/// Bilder. Bilder, die direkt im Text stehen (ohne cid), werden mit leerer cid
/// vermerkt, damit sie nicht zusätzlich als Anhang erscheinen.
pub fn extract(m: &Message) -> (Option<String>, Vec<Inline>) {
    let mut inline = vec![];
    for p in m.parts.iter() {
        if let Some(cid) = p.content_id() {
            let mime = mime_of(p);
            if p.is_binary() && is_image(&mime) {
                let cid = cid.trim().trim_start_matches('<').trim_end_matches('>').to_string();
                if !cid.is_empty() {
                    inline.push(Inline {
                        cid,
                        mime,
                        data: p.contents().to_vec(),
                    });
                }
            }
        }
    }
    if !m.html_bodies().any(|p| p.is_text_html()) {
        return (None, inline);
    }
    // Teile in Reihenfolge zusammensetzen (Apple Mail mischt Text, HTML und Bilder)
    let mut html = String::new();
    for p in m.html_bodies() {
        if p.is_text_html() {
            html.push_str(p.text_contents().unwrap_or(""));
        } else if p.is_text() {
            html.push_str(&format!(
                "<pre style=\"white-space:pre-wrap;font:inherit\">{}</pre>",
                escape(p.text_contents().unwrap_or(""))
            ));
        } else {
            let mime = mime_of(p);
            if is_image(&mime) {
                html.push_str(&format!("<p><img src=\"data:{mime};base64,{}\"></p>", base64(p.contents())));
                inline.push(Inline {
                    cid: String::new(),
                    mime,
                    data: p.contents().to_vec(),
                });
            }
        }
    }
    (Some(html), inline)
}

/// Verweist das HTML auf Inhalte im Netz (Bilder, Stylesheets, Schriften)?
pub fn has_remote(html: &str) -> bool {
    let l = html.to_ascii_lowercase();
    let compact: String = l.chars().filter(|c| !c.is_whitespace()).collect();
    [
        "src=\"http",
        "src='http",
        "src=http",
        "url(http",
        "url('http",
        "url(\"http",
        "background=\"http",
        "srcset=\"http",
        "href=\"http",
    ]
    .iter()
    .filter(|p| **p != "href=\"http" || compact.contains("<link"))
    .any(|p| compact.contains(p))
        || compact.contains("src=\"//")
        || compact.contains("url(//")
}

/// Höchstens so viele Bytes dürfen durch eingebettete Bilder dazukommen (Schutz vor
/// Mails, die ein großes Bild tausendfach referenzieren).
const MAX_EXPANSION: usize = 64 * 1024 * 1024;

fn replace_cids(html: &str, inline: &[Inline]) -> String {
    let mut parts: Vec<&Inline> = inline.iter().filter(|i| !i.cid.is_empty()).collect();
    // längste zuerst, damit „cid:a“ nicht in „cid:ab“ ersetzt wird
    parts.sort_by(|a, b| b.cid.len().cmp(&a.cid.len()));
    let mut out = html.to_string();
    let mut added = 0usize;
    for i in parts {
        let needle = format!("cid:{}", i.cid.to_ascii_lowercase());
        let hits: Vec<usize> = out.to_ascii_lowercase().match_indices(&needle).map(|(p, _)| p).collect();
        if hits.is_empty() {
            continue; // nicht referenziert → gar nicht erst kodieren
        }
        let uri = format!("data:{};base64,{}", i.mime, base64(&i.data));
        let mut res = String::with_capacity(out.len());
        let mut last = 0;
        for p in hits {
            if added + uri.len() > MAX_EXPANSION {
                break;
            }
            res.push_str(&out[last..p]);
            res.push_str(&uri);
            added += uri.len();
            last = p + needle.len();
        }
        res.push_str(&out[last..]);
        out = res;
    }
    out
}

/// Macht Steuer-Tags des Absenders wirkungslos: <meta> (Weiterleitung, eigene
/// Richtlinien), <base> und – solange Netzinhalte gesperrt sind – <link>
/// (prefetch/preconnect/dns-prefetch, Stylesheets aus dem Netz).
pub fn neutralize(html: &str, allow_remote: bool) -> String {
    let mut tags = vec!["<meta", "<base"];
    if !allow_remote {
        tags.push("<link");
    }
    neutralize_tags(html, &tags)
}

/// Ersetzt die genannten Start-Tags (Groß/Klein egal) durch wirkungslose <x-…>-Tags.
pub fn neutralize_tags(html: &str, tags: &[&str]) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() + 64);
    let mut i = 0;
    while i < html.len() {
        match tags.iter().filter_map(|t| lower[i..].find(t).map(|p| (p, *t))).min_by_key(|x| x.0) {
            Some((p, t)) => {
                out.push_str(&html[i..i + p]);
                out.push_str("<x-");
                out.push_str(&html[i + p + 1..i + p + t.len()]);
                i += p + t.len();
            }
            None => {
                out.push_str(&html[i..]);
                break;
            }
        }
    }
    out
}

/// Original-HTML zum Mitsenden (Antwort/Weiterleitung): Skripte, Frames, Objekte,
/// Formulare und Steuer-Tags (meta/base) werden entschärft; Stylesheet-Links bleiben.
pub fn sanitize_for_resend(html: &str) -> String {
    neutralize_tags(
        html,
        &[
            "<script", "<iframe", "<frame", "<object", "<embed", "<form", "<meta", "<base", "<applet",
        ],
    )
}

/// Vollständiges HTML-Dokument für den Versand.
pub fn wrap_document(body: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head>\
         <body style=\"font-family:-apple-system,'Helvetica Neue',Arial,sans-serif;font-size:14px;line-height:1.5\">{body}</body></html>"
    )
}

/// Fertiges Dokument für die Anzeige. `extra_images`: Bild-Anhänge, die im HTML
/// nicht vorkommen, werden unten angehängt.
pub fn prepare(html: &str, inline: &[Inline], extra_images: &[(String, Vec<u8>)], allow_remote: bool) -> String {
    let remote = if allow_remote { " https: http:" } else { "" };
    let csp = format!(
        "default-src 'none'; img-src data:{remote}; style-src 'unsafe-inline' data:{remote}; \
         font-src data:{remote}; media-src data:; form-action 'none'; base-uri 'none'; frame-src 'none'"
    );
    let mut body = replace_cids(&neutralize(html, allow_remote), inline);
    for (mime, data) in extra_images {
        body.push_str(&format!(
            "<p class=\"mail1-att\"><img src=\"data:{mime};base64,{}\"></p>",
            base64(data)
        ));
    }
    format!(
        "<!DOCTYPE html><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         <meta name=\"color-scheme\" content=\"light\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <style>\
         html{{background:#fbfbfa}}\
         body{{margin:0;padding:4px 2px 24px;font-family:Inter,'SF Pro Text','Helvetica Neue',Cantarell,sans-serif;\
         font-size:15px;line-height:1.55;color:#2a2a2c;word-wrap:break-word;overflow-wrap:anywhere}}\
         img{{max-width:100%;height:auto}}\
         table{{max-width:100%}}\
         a{{color:#ff6600}}\
         blockquote{{margin:8px 0;padding-left:12px;border-left:2px solid #bdbdbf;color:#5a5a5e}}\
         pre{{white-space:pre-wrap}}\
         .mail1-att img{{border:1px solid #d6d6d6;border-radius:8px;margin-top:12px}}\
         </style>{body}"
    )
}

/// Reine Textmail als HTML (damit Bild-Anhänge in derselben Ansicht erscheinen).
pub fn text_to_html(text: &str) -> String {
    let mut out = String::from("<div style=\"white-space:pre-wrap\">");
    let mut rest = text;
    loop {
        let pos = [rest.find("https://"), rest.find("http://")].into_iter().flatten().min();
        let Some(p) = pos else {
            out.push_str(&escape(rest));
            break;
        };
        out.push_str(&escape(&rest[..p]));
        let tail = &rest[p..];
        let mut end = tail
            .find(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"')
            .unwrap_or(tail.len());
        while end > 0 && tail[..end].ends_with(['.', ',', ';', ':', '!', '?', ')']) {
            end -= 1;
        }
        let url = escape(&tail[..end]);
        out.push_str(&format!("<a href=\"{url}\">{url}</a>"));
        rest = &tail[end..];
    }
    out.push_str("</div>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn remote() {
        assert!(has_remote("<img src=\"https://t.example/p.gif\">"));
        assert!(has_remote("<td style=\"background: url( 'http://x/y.png')\">"));
        assert!(has_remote("<link rel=stylesheet href=\"https://x/s.css\">"));
        assert!(!has_remote("<a href=\"https://example.org\">Link</a><img src=\"cid:logo\">"));
    }

    #[test]
    fn csp_and_cid() {
        let inl = vec![Inline {
            cid: "logo@x".into(),
            mime: "image/png".into(),
            data: b"PNG".to_vec(),
        }];
        let out = prepare("<p>Hi<img src=\"cid:logo@x\"></p>", &inl, &[], false);
        assert!(out.contains("src=\"data:image/png;base64,UE5H\""));
        assert!(!out.contains("cid:"));
        assert!(out.contains("default-src 'none'"));
        assert!(!out.contains("img-src data: https:"));
        assert!(prepare("x", &[], &[], true).contains("img-src data: https: http:"));
    }

    #[test]
    fn hostile_html() {
        let evil = "<META http-equiv=refresh content=\"0;url=https://t.example\"><link rel=dns-prefetch href=//t.example><BASE href=https://t.example/>";
        let out = prepare(evil, &[], &[], false).to_ascii_lowercase();
        assert!(!out.contains("<meta http-equiv=refresh"));
        assert!(!out.contains("<link rel=dns"));
        assert!(!out.contains("<base href"));
        // unsere eigene CSP steht ganz vorne
        assert!(out.starts_with("<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"content-security-policy\""));
        // mit erlaubten Netzinhalten bleiben Stylesheets, meta wird trotzdem entschärft
        let ok = prepare(
            "<link rel=stylesheet href=https://x/s.css><meta http-equiv=refresh>",
            &[],
            &[],
            true,
        );
        assert!(ok.contains("<link rel=stylesheet") && ok.contains("<x-meta http-equiv=refresh>"));
    }

    #[test]
    fn cid_prefix_and_case() {
        let inl = vec![
            Inline {
                cid: "a".into(),
                mime: "image/png".into(),
                data: b"A".to_vec(),
            },
            Inline {
                cid: "ab".into(),
                mime: "image/png".into(),
                data: b"B".to_vec(),
            },
        ];
        let out = prepare("<img src=\"CID:ab\"><img src=\"cid:a\">", &inl, &[], false);
        let want = format!(
            "data:image/png;base64,{}\"><img src=\"data:image/png;base64,{}",
            base64(b"B"),
            base64(b"A")
        );
        assert!(out.contains(&want));
    }

    #[test]
    fn plain() {
        assert_eq!(
            text_to_html("a<b> https://x.de."),
            "<div style=\"white-space:pre-wrap\">a&lt;b&gt; <a href=\"https://x.de\">https://x.de</a>.</div>"
        );
    }
}
