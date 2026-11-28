//! Demo-Modus (`thisismade-mail-1 --demo`): zeigt die Oberfläche mit
//! erfundenen Beispieldaten, ohne Konto und ohne Netzwerk.

use crate::config::{Account, Config};
use crate::mail::{Attachment, Folder, Full, Role, Summary};
use crate::ui::App;
use std::rc::Rc;

fn folder(name: &str, label: &str, role: Role, unseen: u32, total: u32) -> Folder {
    Folder {
        name: name.into(),
        label: label.into(),
        role,
        depth: 0,
        unseen,
        total,
    }
}

fn ts(days_ago: i64, h: i64, m: i64) -> i64 {
    let now = gtk::glib::DateTime::now_local().map(|d| d.to_unix()).unwrap_or(0);
    let today = gtk::glib::DateTime::now_local()
        .and_then(|d| gtk::glib::DateTime::new(&d.timezone(), d.year(), d.month(), d.day_of_month(), 0, 0, 0.0))
        .map(|d| d.to_unix())
        .unwrap_or(now);
    today - days_ago * 86400 + h * 3600 + m * 60
}

pub fn load(app: &Rc<App>) {
    let cfg = Config {
        accounts: vec![
            Account {
                id: "demo1".into(),
                name: "privat".into(),
                email: "ich@mail.example".into(),
                ..Default::default()
            },
            Account {
                id: "demo2".into(),
                name: "studio".into(),
                email: "studio@thisismade.example".into(),
                ..Default::default()
            },
        ],
    };
    let folders = vec![
        vec![
            folder("INBOX", "Eingang", Role::Inbox, 9, 248),
            folder("Drafts", "Entwürfe", Role::Drafts, 0, 2),
            folder("Sent", "Gesendet", Role::Sent, 0, 512),
            folder("Archive", "Archiv", Role::Archive, 0, 1830),
            folder("Junk", "Werbung", Role::Junk, 4, 4),
            folder("Trash", "Papierkorb", Role::Trash, 0, 31),
            folder("Reisen", "Reisen", Role::Other, 0, 12),
        ],
        vec![
            folder("INBOX", "Eingang", Role::Inbox, 3, 64),
            folder("Sent", "Gesendet", Role::Sent, 0, 120),
            folder("Projekte", "Projekte", Role::Other, 0, 40),
        ],
    ];
    app.demo_set(cfg, folders);
    app.rebuild_sidebar();
    app.open_folder(0, "INBOX");
}

pub fn open(app: &Rc<App>, folder: &str) {
    if folder != "INBOX" {
        app.demo_list(vec![], vec![]);
        return;
    }
    let msgs: Vec<(&str, &str, &str, &str, i64, bool, bool, bool)> = vec![
        ("Lena Hartmann", "lena@thisismade.example", "MAIL-1 · Finale Gerätefront und Farbmuster",
         "Hi,\n\nanbei die finalen Renderings der Front. Das Orange haben wir noch einmal nachgezogen, damit es neben dem roten Display nicht zu warm wirkt. Die Punktraster-Fläche bleibt bei 16 px, die Beschriftungen laufen jetzt durchgehend nummeriert von 01 bis 05.\n\nOffen ist nur noch die Frage, ob die Tasten unten eckig bleiben oder wie die Zifferntasten rund werden. Ich tendiere zu eckig, weil sie sich so klarer vom Rest absetzen. Kannst du bis Dienstag kurz drüberschauen?\n\nViele Grüße\nLena",
         ts(0, 18, 42), false, true, true),
        ("Jonas Weber", "jonas@werkstatt.example", "Re: Termin Werkstatt Dienstag",
         "Passt mir gut. Ich bringe die Prototypen der Drehregler mit, dann können wir die Rastung direkt am Gehäuse testen.\n\nJonas",
         ts(0, 17, 15), false, false, false),
        ("Bahn Reiseservice", "service@bahn.example", "Ihre Fahrkarte Berlin → Hamburg",
         "Vielen Dank für Ihre Buchung. Ihr Ticket für den 02.12. finden Sie im Anhang dieser Nachricht.\n\nhttps://www.bahn.example/buchung",
         ts(0, 16, 3), false, false, false),
        ("Mira Okafor", "mira@typo.example", "Typografie-Test: Inter vs. Mono-Labels",
         "Ich habe beide Varianten ausgedruckt. Die Mono-Labels lesen sich bei 9 pt besser, gerade auf dem Display-Rand.",
         ts(0, 14, 28), true, false, true),
        ("Paul Schneider", "paul@mail.example", "Mittagessen nächste Woche?",
         "Hey! Lange nicht gesehen. Hast du Mittwoch oder Donnerstag Zeit? Ich kenne einen neuen Laden am Kanal.",
         ts(0, 12, 50), true, false, false),
        ("GitHub", "noreply@github.example", "[mail-1] Pull request #42 merged",
         "feat(imap): Wiederverbindung nach Standby. 3 files changed, 214 insertions.",
         ts(0, 11, 7), true, false, false),
        ("Anna Becker", "anna@gehaeuse.example", "Angebot Gehäusefertigung",
         "Wie besprochen das Angebot für 500 Stück, pulverbeschichtet in Warmgrau. Lieferzeit ca. sechs Wochen.",
         ts(1, 9, 30), true, true, false),
        ("Newsletter Klangwerk", "news@klangwerk.example", "Neu im Shop: Vintage-CD-Decks",
         "Diese Woche frisch restauriert: drei Decks aus den Achtzigern, komplett überholt und mit Garantie.",
         ts(3, 8, 0), true, false, false),
    ];
    let mut items = vec![];
    let mut bodies = vec![];
    for (i, (name, addr, subject, text, date, seen, flagged, attach)) in msgs.into_iter().enumerate() {
        let uid = 100 - i as u32;
        let attachments = if attach {
            vec![
                Attachment {
                    name: "mail1_front_final.pdf".into(),
                    mime: "application/pdf".into(),
                    data: vec![0; 2_400_000],
                },
                Attachment {
                    name: "farbmuster_v3.png".into(),
                    mime: "image/png".into(),
                    data: vec![0; 860_000],
                },
                Attachment {
                    name: "assets_svg.zip".into(),
                    mime: "application/zip".into(),
                    data: vec![0; 1_150_000],
                },
            ]
        } else {
            vec![]
        };
        items.push(Summary {
            uid,
            from_name: name.into(),
            from_addr: addr.into(),
            subject: subject.into(),
            date,
            preview: crate::mail::preview_of(text),
            seen,
            flagged,
            answered: false,
            attach,
            size: 0,
        });
        bodies.push((
            "INBOX".to_string(),
            Full {
                uid,
                from_name: name.into(),
                from_addr: addr.into(),
                to: vec!["Ich <ich@mail.example>".into()],
                cc: if i == 0 {
                    vec!["Jonas Weber <jonas@werkstatt.example>".into()]
                } else {
                    vec![]
                },
                subject: subject.into(),
                date,
                text: text.into(),
                attachments,
                message_id: format!("demo-{uid}@thisismade.example"),
                ..Default::default()
            },
        ));
    }
    app.demo_list(items, bodies);
}
