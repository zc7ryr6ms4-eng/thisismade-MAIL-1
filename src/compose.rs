//! Fenster zum Verfassen (neu, antworten, weiterleiten).

use crate::config;
use crate::icons::icon;
use crate::mail::{self, Attachment, Draft};
use crate::ui::{label, pill, section, App};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn mime_for(name: &str) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "md" | "log" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "ics" => "text/calendar",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// Bild im Text: Vorschau im Editor + Originaldaten zum Versenden.
struct EditorImage {
    preview: gtk::gdk::Paintable,
    inline: crate::html::Inline,
    name: String,
}

/// Verkleinerte Vorschau für den Editor (das Original wird unverändert versendet).
fn preview_of(widget: &impl IsA<gtk::Widget>, tex: &gtk::gdk::Texture, max_w: i32) -> gtk::gdk::Paintable {
    let (w, h) = (tex.width(), tex.height());
    if w <= max_w {
        return tex.clone().upcast();
    }
    let nh = (h as f64 * max_w as f64 / w as f64).round() as f32;
    let snap = gtk::Snapshot::new();
    snap.append_texture(tex, &gtk::graphene::Rect::new(0.0, 0.0, max_w as f32, nh));
    if let (Some(node), Some(r)) = (snap.to_node(), widget.native().and_then(|n| n.renderer())) {
        return r.render_texture(node, None).upcast();
    }
    tex.clone().upcast()
}

/// Fügt ein Bild an der Schreibposition ein. Gibt false zurück, wenn die Datei kein
/// anzeigbares Bild ist (dann wird sie als normaler Anhang behandelt).
fn insert_image(tv: &gtk::TextView, images: &Rc<RefCell<Vec<EditorImage>>>, name: &str, data: Vec<u8>) -> bool {
    let mime = mime_for(name);
    if !crate::html::is_image(&mime) {
        return false;
    }
    let Ok(tex) = gtk::gdk::Texture::from_bytes(&glib::Bytes::from(&data)) else {
        return false;
    };
    let preview = preview_of(tv, &tex, 420);
    let n = images.borrow().len() + 1;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    let cid = format!("bild{n}.{nonce:x}@thisismade-mail-1");
    let buf = tv.buffer();
    let mut it = buf.iter_at_mark(&buf.get_insert());
    if !it.starts_line() {
        buf.insert(&mut it, "\n");
    }
    buf.insert_paintable(&mut it, &preview);
    buf.insert(&mut it, "\n");
    buf.place_cursor(&it);
    images.borrow_mut().push(EditorImage {
        preview,
        inline: crate::html::Inline { cid, mime, data },
        name: name.to_string(),
    });
    true
}

/// Liest den Editor aus: reiner Text (Bilder als „[Bild: name]“) und – falls Bilder
/// im Text stehen oder ein HTML-Original zitiert wird – ein HTML-Dokument mit
/// cid-Verweisen und den zugehörigen Bildern. Beim Zitat wird nur der eigene Teil
/// (bis zur Kopfzeile „Am … schrieb“) aus dem Editor übernommen, darunter folgt das
/// Original in seiner Gestaltung.
fn collect_body(
    buf: &gtk::TextBuffer,
    images: &[EditorImage],
    quote: Option<&mail::Quote>,
) -> (String, Option<String>, Vec<crate::html::Inline>) {
    // Position der Zitat-Kopfzeile in Zeichen (Bilder zählen als ein Zeichen)
    let slice = buf.slice(&buf.start_iter(), &buf.end_iter(), true).to_string();
    let quote_at = quote.and_then(|q| slice.find(&q.header_plain).map(|b| slice[..b].chars().count() as i32));
    let mut plain = String::new();
    let mut html = String::new();
    let mut chunk = String::new();
    let mut used: Vec<crate::html::Inline> = vec![];
    let mut it = buf.start_iter();
    while !it.is_end() {
        let in_user_part = quote_at.map(|q| it.offset() < q).unwrap_or(true);
        if let Some(p) = it.paintable() {
            if let Some(img) = images.iter().find(|e| e.preview == p) {
                plain.push_str(&format!("[Bild: {}]", img.name));
                if in_user_part {
                    html.push_str(&crate::html::text_to_html(&chunk));
                    chunk.clear();
                    html.push_str(&format!(
                        "<div><img src=\"cid:{}\" alt=\"{}\" style=\"max-width:100%;height:auto\"></div>",
                        img.inline.cid,
                        crate::html::escape(&img.name)
                    ));
                    if !used.iter().any(|u| u.cid == img.inline.cid) {
                        used.push(img.inline.clone());
                    }
                }
            }
        } else {
            let c = it.char();
            plain.push(c);
            if in_user_part {
                chunk.push(c);
            }
        }
        it.forward_char();
    }
    html.push_str(&crate::html::text_to_html(&chunk));
    if let (Some(q), Some(_)) = (quote, quote_at) {
        let (doc, inline) = mail::html_with_quote(&html, used, q);
        return (plain, Some(doc), inline);
    }
    if used.is_empty() {
        return (plain, None, used);
    }
    (plain, Some(crate::html::wrap_document(&html)), used)
}

fn field(grid: &gtk::Grid, row: i32, text: &str, value: &str) -> gtk::Entry {
    let l = label(&text.to_uppercase(), "field-label");
    l.set_valign(gtk::Align::Center);
    grid.attach(&l, 0, row, 1, 1);
    let e = gtk::Entry::new();
    e.add_css_class("field");
    e.set_text(value);
    e.set_hexpand(true);
    grid.attach(&e, 1, row, 1, 1);
    e
}

pub fn open(app: &Rc<App>, acc: usize, d: Draft, title: &str) {
    let accounts = app.st.borrow().cfg.accounts.clone();
    let win = gtk::Window::builder()
        .title(title)
        .default_width(880)
        .default_height(700)
        .transient_for(&app.win)
        .build();
    win.add_css_class("mail1");
    if cfg!(target_os = "macos") {
        win.add_css_class("macos");
    }

    let hb = gtk::HeaderBar::new();
    hb.add_css_class("mail1-hb");
    if cfg!(target_os = "macos") {
        hb.set_decoration_layout(Some("close,minimize,maximize:"));
    }
    let brand = gtk::Box::new(gtk::Orientation::Vertical, 1);
    brand.set_valign(gtk::Align::Center);
    brand.append(&label(title, "brand-title"));
    brand.append(&label("MAIL-1 / VERFASSEN", "brand-sub"));
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    hb.pack_start(&brand);
    let send_btn = pill("senden", Some("send"), &["primary"]);
    let attach_btn = pill("anhang", Some("clip"), &[]);
    let image_btn = pill("bild", Some("image"), &[]);
    image_btn.set_tooltip_text(Some("Bild an der Schreibposition einfügen (oder Bild in den Text ziehen)"));
    hb.pack_end(&send_btn);
    hb.pack_end(&attach_btn);
    hb.pack_end(&image_btn);
    win.set_titlebar(Some(&hb));

    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.add_css_class("dots");
    body.set_margin_top(0);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 14);
    inner.set_margin_top(20);
    inner.set_margin_bottom(20);
    inner.set_margin_start(28);
    inner.set_margin_end(28);
    inner.set_vexpand(true);
    body.append(&inner);

    // 01 Kopf
    inner.append(&section("01", "empfänger"));
    let acc_idx = Rc::new(Cell::new(acc.min(accounts.len().saturating_sub(1))));
    let tv_holder: Rc<RefCell<Option<gtk::TextView>>> = Rc::new(RefCell::new(None));
    let from_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let fl = label("VON", "field-label");
    fl.set_size_request(70, -1);
    from_row.append(&fl);
    let from_btn = pill("", None, &["small"]);
    let from_label = gtk::Label::new(None);
    from_btn.set_child(Some(&from_label));
    from_btn.remove_css_class("icon-only");
    let set_from = {
        let from_label = from_label.clone();
        let accounts = accounts.clone();
        move |i: usize| {
            let t = accounts
                .get(i)
                .map(|a| format!("{} <{}>", a.label(), a.email))
                .unwrap_or_else(|| "Demo <demo@thisismade.example>".into());
            from_label.set_text(&t);
        }
    };
    set_from(acc_idx.get());
    from_btn.set_sensitive(accounts.len() > 1);
    from_btn.set_tooltip_text(Some("Absenderkonto wechseln"));
    {
        let acc_idx = acc_idx.clone();
        let n = accounts.len().max(1);
        let set_from = set_from.clone();
        let accounts2 = accounts.clone();
        let tv_sig = tv_holder.clone();
        from_btn.connect_clicked(move |_| {
            let old = accounts2
                .get(acc_idx.get())
                .map(|a| mail::clean_signature(&a.signature))
                .unwrap_or_default();
            acc_idx.set((acc_idx.get() + 1) % n);
            set_from(acc_idx.get());
            // Signatur des neuen Absenders einsetzen (nur wenn die alte unverändert im Text steht)
            let new = accounts2
                .get(acc_idx.get())
                .map(|a| mail::clean_signature(&a.signature))
                .unwrap_or_default();
            if let Some(tv) = tv_sig.borrow().as_ref() {
                let buf = tv.buffer();
                let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
                if let Some(t) = mail::swap_signature(&text, &old, &new) {
                    buf.set_text(&t);
                }
            }
        });
    }
    from_row.append(&from_btn);
    inner.append(&from_row);

    let grid = gtk::Grid::new();
    grid.set_row_spacing(8);
    grid.set_column_spacing(10);
    let to = field(&grid, 0, "an", &d.to);
    let cc = field(&grid, 1, "kopie", &d.cc);
    let subject = field(&grid, 2, "betreff", &d.subject);
    if let Some(l) = grid.child_at(0, 0) {
        l.set_size_request(70, -1);
    }
    inner.append(&grid);

    // 02 Text
    inner.append(&section("02", "nachricht"));
    let tbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tbox.add_css_class("quick");
    tbox.set_vexpand(true);
    let tv = gtk::TextView::new();
    *tv_holder.borrow_mut() = Some(tv.clone());
    tv.add_css_class("plain");
    tv.add_css_class("bodytext");
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.set_top_margin(10);
    tv.set_bottom_margin(10);
    tv.set_left_margin(4);
    tv.set_right_margin(4);
    let sig = accounts.get(acc_idx.get()).map(|a| a.signature.clone()).unwrap_or_default();
    let text = mail::with_signature("", &d.body, &sig);
    tv.buffer().set_text(&text);
    tv.buffer().place_cursor(&tv.buffer().start_iter());
    let tscroll = gtk::ScrolledWindow::new();
    tscroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    tscroll.set_vexpand(true);
    tscroll.set_child(Some(&tv));
    tbox.append(&tscroll);
    let images: Rc<RefCell<Vec<EditorImage>>> = Rc::new(RefCell::new(vec![]));
    // wird unten gesetzt, sobald die Anhangsliste existiert (für gezogene Nicht-Bilder)
    let atts_holder: Rc<RefCell<Option<Box<dyn Fn(Attachment)>>>> = Rc::new(RefCell::new(None));
    {
        let (tv2, images2) = (tv.clone(), images.clone());
        image_btn.connect_clicked(move |_| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Bilder"));
            for m in ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp"] {
                filter.add_mime_type(m);
            }
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dlg = gtk::FileDialog::builder()
                .title("Bild einfügen")
                .modal(true)
                .filters(&filters)
                .build();
            let (tv3, images3) = (tv2.clone(), images2.clone());
            let parent = tv2.root().and_downcast::<gtk::Window>();
            dlg.open_multiple(parent.as_ref(), None::<&gio::Cancellable>, move |res| {
                let Ok(model) = res else { return };
                for i in 0..model.n_items() {
                    let Some(path) = model.item(i).and_downcast::<gio::File>().and_then(|f| f.path()) else {
                        continue;
                    };
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "bild".into());
                    if let Ok(data) = std::fs::read(&path) {
                        insert_image(&tv3, &images3, &name, data);
                    }
                }
                tv3.grab_focus();
            });
        });
    }
    {
        // Bilder in den Text ziehen
        let drop = gtk::DropTarget::new(gtk::gdk::FileList::static_type(), gtk::gdk::DragAction::COPY);
        let (tv2, images2, atts2) = (tv.clone(), images.clone(), atts_holder.clone());
        drop.connect_drop(move |_, value, _, _| {
            let Ok(list) = value.get::<gtk::gdk::FileList>() else {
                return false;
            };
            for f in list.files() {
                let Some(path) = f.path() else { continue };
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "datei".into());
                let Ok(data) = std::fs::read(&path) else { continue };
                if !insert_image(&tv2, &images2, &name, data.clone()) {
                    // kein Bild → als Anhang
                    if let Some(add) = atts2.borrow().as_ref() {
                        add(Attachment {
                            mime: mime_for(&name),
                            name,
                            data,
                        });
                    }
                }
            }
            true
        });
        tv.add_controller(drop);
    }
    inner.append(&tbox);

    // 03 Anhänge
    let atts: Rc<RefCell<Vec<Attachment>>> = Rc::new(RefCell::new(d.attachments.clone()));
    let att_head = section("03", "anhänge");
    inner.append(&att_head);
    let att_box = gtk::FlowBox::new();
    att_box.set_selection_mode(gtk::SelectionMode::None);
    att_box.set_column_spacing(10);
    att_box.set_row_spacing(10);
    att_box.set_max_children_per_line(5);
    inner.append(&att_box);
    let status = label("", "error");
    status.set_wrap(true);
    inner.append(&status);

    let refresh_atts: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let att_box = att_box.clone();
        let atts2 = atts.clone();
        let att_head = att_head.clone();
        let refresh2 = refresh_atts.clone();
        *refresh_atts.borrow_mut() = Some(Box::new(move || {
            while let Some(c) = att_box.first_child() {
                att_box.remove(&c);
            }
            let list = atts2.borrow().clone();
            att_head.set_visible(!list.is_empty());
            att_box.set_visible(!list.is_empty());
            for (i, a) in list.iter().enumerate() {
                let b = gtk::Button::new();
                b.add_css_class("file");
                let bx = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                let n = label(&a.name, "file-name");
                n.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                n.set_max_width_chars(24);
                bx.append(&n);
                let x = icon("close", 12);
                x.add_css_class("dim");
                bx.append(&x);
                b.set_child(Some(&bx));
                b.set_tooltip_text(Some("Anhang entfernen"));
                let atts3 = atts2.clone();
                let refresh3 = refresh2.clone();
                b.connect_clicked(move |_| {
                    if i < atts3.borrow().len() {
                        atts3.borrow_mut().remove(i);
                    }
                    let r = refresh3.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(f) = r.borrow().as_ref() {
                            f();
                        }
                    });
                });
                att_box.insert(&b, -1);
            }
        }));
    }
    if let Some(f) = refresh_atts.borrow().as_ref() {
        f();
    }
    {
        let (atts2, refresh2) = (atts.clone(), refresh_atts.clone());
        *atts_holder.borrow_mut() = Some(Box::new(move |a: Attachment| {
            atts2.borrow_mut().push(a);
            if let Some(f) = refresh2.borrow().as_ref() {
                f();
            }
        }));
    }

    {
        let win2 = win.clone();
        let atts = atts.clone();
        let refresh = refresh_atts.clone();
        attach_btn.connect_clicked(move |_| {
            let dlg = gtk::FileDialog::builder().title("Anhang hinzufügen").modal(true).build();
            let atts = atts.clone();
            let refresh = refresh.clone();
            dlg.open_multiple(Some(&win2), None::<&gio::Cancellable>, move |res| {
                let Ok(model) = res else { return };
                for i in 0..model.n_items() {
                    let Some(file) = model.item(i).and_downcast::<gio::File>() else {
                        continue;
                    };
                    let Some(path) = file.path() else { continue };
                    match std::fs::read(&path) {
                        Ok(data) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "anhang".into());
                            let mime = mime_for(&name);
                            atts.borrow_mut().push(Attachment { name, mime, data });
                        }
                        Err(e) => eprintln!("Anhang nicht lesbar: {e}"),
                    }
                }
                if let Some(f) = refresh.borrow().as_ref() {
                    f();
                }
            });
        });
    }

    {
        let app = app.clone();
        let win2 = win.clone();
        let status = status.clone();
        let tv = tv.clone();
        let in_reply_to = d.in_reply_to.clone();
        let answers_target = d.answers.clone();
        let acc_orig = acc;
        let references = d.references.clone();
        let quote = d.quote.clone();
        send_btn.connect_clicked(move |btn| {
            let buf = tv.buffer();
            let (plain, html, inline) = collect_body(&buf, &images.borrow(), quote.as_ref());
            let draft = Draft {
                to: to.text().to_string(),
                cc: cc.text().to_string(),
                subject: subject.text().to_string(),
                body: plain,
                html,
                inline,
                quote: quote.clone(),
                in_reply_to: in_reply_to.clone(),
                references: references.clone(),
                attachments: atts.borrow().clone(),
                answers: answers_target.clone(),
            };
            if app.demo {
                app.flash("Demo-Modus: nicht gesendet");
                win2.close();
                return;
            }
            // Konto über seine ID suchen – die Reihenfolge kann sich inzwischen geändert haben
            let Some(id) = accounts.get(acc_idx.get()).map(|a| a.id.clone()) else {
                status.set_text("Kein Konto eingerichtet.");
                return;
            };
            let found = app.st.borrow().cfg.accounts.iter().position(|a| a.id == id);
            let Some(i) = found else {
                status.set_text("Das Absenderkonto wurde inzwischen gelöscht.");
                return;
            };
            let account = app.st.borrow().cfg.accounts[i].clone();
            if let Err(e) = mail::build_message(&account, &draft) {
                status.set_text(&e);
                crate::ui::send_error_dialog(&win2, &e);
                return;
            }
            let Some(pw) = config::get_password(&account) else {
                status.set_text("Kein Passwort gespeichert – bitte im Konto-Dialog eingeben.");
                return;
            };
            btn.set_sensitive(false);
            status.remove_css_class("error");
            status.add_css_class("hint");
            status.set_text("wird gesendet …");
            let (stx, srx) = async_channel::bounded(1);
            let d2 = draft.clone();
            std::thread::spawn(move || {
                let _ = stx.send_blocking(mail::send(&account, &pw, &d2));
            });
            let app = app.clone();
            let win3 = win2.clone();
            let status = status.clone();
            let btn = btn.clone();
            let answers = if acc_idx.get() == acc_orig { draft.answers.clone() } else { None };
            glib::spawn_future_local(async move {
                if let Ok(res) = srx.recv().await {
                    match res {
                        Ok(raw) => {
                            app.after_sent(i, raw, answers);
                            win3.close();
                        }
                        Err(e) => {
                            btn.set_sensitive(true);
                            status.remove_css_class("hint");
                            status.add_css_class("error");
                            status.set_text(&e);
                            crate::ui::send_error_dialog(&win3, &e);
                        }
                    }
                }
            });
        });
    }

    win.set_child(Some(&body));
    win.present();
    if d.to.is_empty() {
        let to2 = grid.child_at(1, 0);
        if let Some(t) = to2 {
            t.grab_focus();
        }
    } else {
        tv.grab_focus();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mime() {
        assert_eq!(super::mime_for("Bericht.PDF"), "application/pdf");
        assert_eq!(super::mime_for("x"), "application/octet-stream");
    }
}
