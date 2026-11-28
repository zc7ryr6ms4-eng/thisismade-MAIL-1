//! Konto hinzufügen / bearbeiten. Serverdaten bekannter Anbieter werden
//! automatisch eingetragen; vor dem Speichern wird die Verbindung geprüft.

use crate::config::{self, Account, Security};
use crate::mail;
use crate::ui::{label, pill, section, App};
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;

/// Umschalter „SSL/TLS | STARTTLS“ – unverschlüsselt gibt es nicht.
fn security_switch(initial: Security) -> (gtk::Box, Rc<Cell<Security>>, Rc<dyn Fn(Security)>) {
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
    bx.append(&label("VERSCHLÜSSELUNG", "field-label"));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let tls = pill("SSL/TLS", None, &["small"]);
    let stls = pill("STARTTLS", None, &["small"]);
    row.append(&tls);
    row.append(&stls);
    bx.append(&row);
    let state = Rc::new(Cell::new(initial));
    let set: Rc<dyn Fn(Security)> = {
        let (state, tls, stls) = (state.clone(), tls.clone(), stls.clone());
        Rc::new(move |sec: Security| {
            state.set(sec);
            let (on, off) = if sec == Security::StartTls { (&stls, &tls) } else { (&tls, &stls) };
            on.add_css_class("accent");
            off.remove_css_class("accent");
        })
    };
    set(initial);
    {
        let set = set.clone();
        tls.connect_clicked(move |_| set(Security::Tls));
    }
    {
        let set = set.clone();
        stls.connect_clicked(move |_| set(Security::StartTls));
    }
    (bx, state, set)
}
use std::rc::Rc;

fn entry(grid: &gtk::Grid, row: i32, col: i32, width: i32, text: &str, value: &str, placeholder: &str) -> gtk::Entry {
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
    bx.append(&label(&text.to_uppercase(), "field-label"));
    let e = gtk::Entry::new();
    e.add_css_class("field");
    e.set_text(value);
    e.set_placeholder_text(Some(placeholder));
    e.set_hexpand(true);
    bx.append(&e);
    grid.attach(&bx, col, row, width, 1);
    e
}

pub fn open(app: &Rc<App>, edit: Option<usize>) {
    let existing: Option<Account> = edit.and_then(|i| app.st.borrow().cfg.accounts.get(i).cloned());
    let acc = existing.clone().unwrap_or_default();

    let win = gtk::Window::builder()
        .title(if existing.is_some() {
            "Konto bearbeiten"
        } else {
            "Konto hinzufügen"
        })
        .default_width(760)
        .modal(true)
        .transient_for(&app.win)
        .resizable(false)
        .build();
    win.add_css_class("mail1");
    win.add_css_class("mail1-dialog");
    if cfg!(target_os = "macos") {
        win.add_css_class("macos");
    }
    let hb = gtk::HeaderBar::new();
    hb.add_css_class("mail1-hb");
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let brand = gtk::Box::new(gtk::Orientation::Vertical, 1);
    brand.set_valign(gtk::Align::Center);
    brand.append(&label(
        if existing.is_some() {
            "Konto bearbeiten"
        } else {
            "Konto hinzufügen"
        },
        "brand-title",
    ));
    brand.append(&label("MAIL-1 / KONTO", "brand-sub"));
    hb.pack_start(&brand);
    win.set_titlebar(Some(&hb));

    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.add_css_class("dots");
    body.set_margin_top(0);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 14);
    inner.set_margin_top(22);
    inner.set_margin_bottom(22);
    inner.set_margin_start(28);
    inner.set_margin_end(28);
    body.append(&inner);

    inner.append(&section("01", "absender"));
    let g1 = gtk::Grid::new();
    g1.set_row_spacing(10);
    g1.set_column_spacing(12);
    let name = entry(&g1, 0, 0, 2, "Name", &acc.name, "Vor- und Nachname");
    let email = entry(&g1, 1, 0, 2, "E-Mail-Adresse", &acc.email, "name@example.de");
    let pw = entry(
        &g1,
        2,
        0,
        2,
        "Passwort",
        "",
        if existing.is_some() {
            "unverändert lassen = altes Passwort"
        } else {
            "Passwort bzw. App-Passwort"
        },
    );
    pw.set_visibility(false);
    pw.set_input_purpose(gtk::InputPurpose::Password);
    inner.append(&g1);

    inner.append(&section("02", "server"));
    let g2 = gtk::Grid::new();
    g2.set_row_spacing(10);
    g2.set_column_spacing(12);
    g2.set_column_homogeneous(false);
    let port_str = |p: u16| if p == 0 { String::new() } else { p.to_string() };
    let imap = entry(&g2, 0, 0, 3, "IMAP-Server (Empfang)", &acc.imap_host, "imap.example.de");
    let imap_port = entry(&g2, 0, 3, 1, "Port", &port_str(acc.imap_port), "993");
    let smtp = entry(&g2, 1, 0, 3, "SMTP-Server (Versand)", &acc.smtp_host, "smtp.example.de");
    let smtp_port = entry(&g2, 1, 3, 1, "Port", &port_str(acc.smtp_port), "587");
    let user = entry(
        &g2,
        2,
        0,
        4,
        "Benutzername (falls nicht die E-Mail-Adresse)",
        &acc.user,
        "leer = E-Mail-Adresse",
    );
    imap_port.set_width_chars(6);
    smtp_port.set_width_chars(6);
    // Verschlüsselung je Server ausdrücklich festlegen („Auto“ aus alten Konfigurationen auflösen)
    let imap_init = if acc.imap_port == 0 {
        Security::Tls
    } else if acc.imap_starttls() {
        Security::StartTls
    } else {
        Security::Tls
    };
    let smtp_init = if acc.smtp_port == 0 {
        Security::StartTls
    } else if acc.smtp_tls() {
        Security::Tls
    } else {
        Security::StartTls
    };
    let (imap_sec_box, imap_sec, set_imap_sec) = security_switch(imap_init);
    let (smtp_sec_box, smtp_sec, set_smtp_sec) = security_switch(smtp_init);
    g2.attach(&imap_sec_box, 4, 0, 1, 1);
    g2.attach(&smtp_sec_box, 4, 1, 1, 1);
    inner.append(&g2);
    let sec_hint = label("Üblich: IMAP 993 = SSL/TLS, 143 = STARTTLS · SMTP 465 = SSL/TLS, 587 = STARTTLS. Unverschlüsselte Verbindungen sind nicht möglich, Zertifikate werden immer geprüft.", "hint");
    sec_hint.set_wrap(true);
    inner.append(&sec_hint);
    // Port geändert → passende Verschlüsselung vorschlagen
    {
        let set = set_imap_sec.clone();
        imap_port.connect_changed(move |e| match e.text().trim() {
            "143" => set(Security::StartTls),
            "993" => set(Security::Tls),
            _ => {}
        });
    }
    {
        let set = set_smtp_sec.clone();
        smtp_port.connect_changed(move |e| match e.text().trim() {
            "465" => set(Security::Tls),
            "587" | "25" | "2525" => set(Security::StartTls),
            _ => {}
        });
    }

    inner.append(&section("03", "signatur"));
    let sig_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sig_box.add_css_class("quick");
    let sig = gtk::TextView::new();
    sig.add_css_class("plain");
    sig.set_wrap_mode(gtk::WrapMode::WordChar);
    sig.set_top_margin(6);
    sig.set_bottom_margin(6);
    sig.buffer().set_text(&acc.signature);
    sig.set_size_request(-1, 84);
    sig.set_accepts_tab(false);
    sig_box.append(&sig);
    inner.append(&sig_box);
    inner.append(&label(
        "Mehrzeilig möglich. Wird mit dem Trenner „-- “ unter jede neue Mail, Antwort, Weiterleitung und Schnellantwort gesetzt.",
        "hint",
    ));

    let hint = label("", "hint");
    hint.set_wrap(true);
    inner.append(&hint);
    let status = label("", "error");
    status.set_wrap(true);
    status.set_selectable(true);
    inner.append(&status);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_margin_top(6);
    let del = pill("konto löschen", Some("trash"), &[]);
    del.set_visible(existing.is_some());
    row.append(&del);
    let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    row.append(&sp);
    let cancel = pill("abbrechen", None, &[]);
    let force = pill("ohne prüfung speichern", None, &[]);
    force.set_visible(false);
    let save = pill("verbinden & speichern", None, &["primary"]);
    row.append(&cancel);
    row.append(&force);
    row.append(&save);
    inner.append(&row);
    win.set_child(Some(&body));

    // Server automatisch vorschlagen, solange sie nicht von Hand geändert wurden
    let manual = Rc::new(Cell::new(existing.is_some()));
    let filling = Rc::new(Cell::new(false));
    {
        let (imap, imap_port, smtp, smtp_port, hint) = (imap.clone(), imap_port.clone(), smtp.clone(), smtp_port.clone(), hint.clone());
        let (manual, filling) = (manual.clone(), filling.clone());
        email.connect_changed(move |e| {
            let (ih, ip, sh, spt, h) = config::preset(&e.text());
            hint.set_text(h);
            if manual.get() {
                return;
            }
            filling.set(true);
            imap.set_text(&ih);
            imap_port.set_text(&ip.to_string());
            smtp.set_text(&sh);
            smtp_port.set_text(&spt.to_string());
            filling.set(false);
        });
    }
    for e in [&imap, &imap_port, &smtp, &smtp_port] {
        let (manual, filling) = (manual.clone(), filling.clone());
        e.connect_changed(move |_| {
            if !filling.get() {
                manual.set(true);
            }
        });
    }

    let collect = {
        let (name, email, user, imap, imap_port, smtp, smtp_port, sig) = (
            name.clone(),
            email.clone(),
            user.clone(),
            imap.clone(),
            imap_port.clone(),
            smtp.clone(),
            smtp_port.clone(),
            sig.clone(),
        );
        let (imap_sec, smtp_sec) = (imap_sec.clone(), smtp_sec.clone());
        let base = acc.clone();
        move || -> Result<Account, String> {
            let mut a = base.clone();
            if a.id.is_empty() {
                a.id = config::new_id();
            }
            a.name = name.text().trim().to_string();
            a.email = email.text().trim().to_string();
            a.user = user.text().trim().to_string();
            a.imap_host = imap.text().trim().to_string();
            a.smtp_host = smtp.text().trim().to_string();
            let buf = sig.buffer();
            a.signature = crate::mail::clean_signature(&buf.text(&buf.start_iter(), &buf.end_iter(), false));
            a.imap_security = imap_sec.get();
            a.smtp_security = smtp_sec.get();
            a.imap_port = imap_port
                .text()
                .trim()
                .parse()
                .map_err(|_| "IMAP-Port ist keine Zahl.".to_string())?;
            a.smtp_port = smtp_port
                .text()
                .trim()
                .parse()
                .map_err(|_| "SMTP-Port ist keine Zahl.".to_string())?;
            if !a.email.contains('@') {
                return Err("Bitte eine gültige E-Mail-Adresse eingeben.".into());
            }
            if a.imap_host.is_empty() || a.smtp_host.is_empty() {
                return Err("Bitte IMAP- und SMTP-Server angeben.".into());
            }
            Ok(a)
        }
    };
    let collect = Rc::new(collect);

    let store = {
        let app = app.clone();
        let win = win.clone();
        move |mut a: Account, password: String| {
            config::set_password(&mut a, &password);
            {
                let mut st = app.st.borrow_mut();
                match edit {
                    Some(i) if i < st.cfg.accounts.len() => st.cfg.accounts[i] = a.clone(),
                    _ => st.cfg.accounts.push(a.clone()),
                }
                if let Err(e) = config::save(&st.cfg) {
                    eprintln!("Konfiguration nicht gespeichert: {e}");
                }
            }
            app.start_workers();
            if config::uses_keyring(&a) {
                app.flash(&format!("Konto {} gespeichert · Passwort im Schlüsselbund", a.email));
            } else {
                app.flash(&format!(
                    "Achtung: Kein Schlüsselbund verfügbar – Passwort für {} liegt geschützt (nur für dich lesbar) in der Konfigurationsdatei",
                    a.email
                ));
            }
            win.close();
        }
    };
    let store = Rc::new(store);

    let password_for = {
        let pw = pw.clone();
        let existing = existing.clone();
        move || -> Option<String> {
            let t = pw.text().to_string();
            if !t.is_empty() {
                return Some(t);
            }
            existing.as_ref().and_then(config::get_password)
        }
    };
    let password_for = Rc::new(password_for);

    {
        let (collect, store, password_for, status, force) =
            (collect.clone(), store.clone(), password_for.clone(), status.clone(), force.clone());
        save.connect_clicked(move |btn| {
            let a = match collect() {
                Ok(a) => a,
                Err(e) => {
                    status.set_text(&e);
                    return;
                }
            };
            let Some(password) = password_for() else {
                status.set_text("Bitte das Passwort eingeben.");
                return;
            };
            btn.set_sensitive(false);
            status.remove_css_class("error");
            status.add_css_class("hint");
            status.set_text("verbinde mit IMAP und SMTP …");
            let (tx, rx) = async_channel::bounded(1);
            let (a2, p2) = (a.clone(), password.clone());
            std::thread::spawn(move || {
                let _ = tx.send_blocking(mail::test_account(&a2, &p2));
            });
            let (store, status, force, btn) = (store.clone(), status.clone(), force.clone(), btn.clone());
            glib::spawn_future_local(async move {
                if let Ok(res) = rx.recv().await {
                    btn.set_sensitive(true);
                    match res {
                        Ok(()) => store(a, password),
                        Err(e) => {
                            status.remove_css_class("hint");
                            status.add_css_class("error");
                            status.set_text(&e);
                            force.set_visible(true);
                        }
                    }
                }
            });
        });
    }
    {
        let (collect, store, password_for, status) = (collect.clone(), store.clone(), password_for.clone(), status.clone());
        force.connect_clicked(move |_| match (collect(), password_for()) {
            (Ok(a), Some(p)) => store(a, p),
            (Err(e), _) => status.set_text(&e),
            (_, None) => status.set_text("Bitte das Passwort eingeben."),
        });
    }
    {
        let win = win.clone();
        cancel.connect_clicked(move |_| win.close());
    }
    {
        let app = app.clone();
        let win = win.clone();
        del.connect_clicked(move |_| {
            let Some(i) = edit else { return };
            {
                let mut st = app.st.borrow_mut();
                if i < st.cfg.accounts.len() {
                    let a = st.cfg.accounts.remove(i);
                    config::delete_password(&a);
                    let _ = config::save(&st.cfg);
                }
            }
            app.start_workers();
            app.flash("Konto gelöscht");
            win.close();
        });
    }

    win.present();
    if existing.is_none() {
        name.grab_focus();
    }
}
