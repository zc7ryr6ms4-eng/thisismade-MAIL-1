//! Hauptfenster: Aufbau wie Apple Mail (Postfächer · Liste · Nachricht),
//! gestaltet wie die Gerätefront des thisismade CDP-2.

use crate::config::{self, Config};
use crate::display::{self, DisplayState};
use crate::icons::icon;
use crate::mail::{self, Cmd, Ev, Folder, Full, Role, Summary};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

pub const APP_ID: &str = "io.github.thisismade.mail1";
pub const APP_NAME: &str = "thisismade MAIL-1";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Unread,
    Flagged,
}

#[derive(Default)]
pub struct State {
    pub cfg: Config,
    pub workers: Vec<Option<mail::WorkerHandle>>,
    /// UIDVALIDITY je (Konto, Ordner) – ändert sie sich, ist der Zwischenspeicher ungültig.
    pub validity: HashMap<(usize, String), u32>,
    pub folders: Vec<Vec<Folder>>,
    pub online: Vec<bool>,
    pub busy: Vec<bool>,
    pub cur: Option<(usize, String)>,
    pub msgs: Vec<Summary>,
    pub bodies: HashMap<(usize, String, u32), Full>,
    pub sel: Option<u32>,
    pub filter: Filter,
    pub query: String,
    pub mb_rows: Vec<Option<(usize, String)>>,
    pub list_rows: Vec<u32>,
    pub loading: bool,
}

pub struct App {
    pub gapp: gtk::Application,
    pub win: gtk::ApplicationWindow,
    pub tx: async_channel::Sender<mail::Tagged>,
    /// Generation der laufenden IMAP-Threads; Ereignisse älterer Threads werden verworfen.
    pub gen: Cell<u64>,
    pub st: RefCell<State>,
    pub demo: bool,
    building: Cell<bool>,
    disp: Rc<RefCell<DisplayState>>,
    display: gtk::DrawingArea,
    sidebar: gtk::Box,
    mb_list: gtk::ListBox,
    foot_info: gtk::Label,
    online_led: gtk::Box,
    list: gtk::ListBox,
    list_title: gtk::Label,
    list_sub: gtk::Label,
    list_empty: gtk::Label,
    filter_btns: Vec<(Filter, gtk::Button)>,
    search: gtk::Entry,
    reader: gtk::Stack,
    reader_scroll: gtk::ScrolledWindow,
    empty_title: gtk::Label,
    empty_text: gtk::Label,
    r_pos: gtk::Label,
    r_avatar: gtk::Label,
    r_name: gtk::Label,
    r_addr: gtk::Label,
    r_to: gtk::Label,
    r_date: gtk::Label,
    r_subject: gtk::Label,
    r_body: gtk::Label,
    r_att: gtk::FlowBox,
    r_images: gtk::Box,
    body_stack: gtk::Stack,
    html_view: Option<crate::htmlview::HtmlView>,
    banner: gtk::Box,
    banner_label: gtk::Label,
    banner_load: gtk::Button,
    banner_always: gtk::Button,
    /// UID, für die externe Bilder einmalig erlaubt wurden
    remote_once: RefCell<Option<(usize, String, u32)>>,
    /// zuletzt in die HTML-Ansicht geladen: (Konto, Ordner, UID, extern erlaubt)
    html_loaded: RefCell<Option<(usize, String, u32, bool)>>,
    flag_btn: gtk::Button,
    quick: gtk::Entry,
    quick_hint: gtk::Label,
}

// ------------------------------------------------------------------ kleine Helfer

pub fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    if !class.is_empty() {
        for c in class.split_whitespace() {
            l.add_css_class(c);
        }
    }
    l
}

pub fn pill(text: &str, icon_name: Option<&str>, classes: &[&str]) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("pill");
    for c in classes {
        b.add_css_class(c);
    }
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if let Some(i) = icon_name {
        bx.append(&icon(i, 15));
    }
    if text.is_empty() {
        b.add_css_class("icon-only");
    } else {
        bx.append(&gtk::Label::new(Some(text)));
    }
    b.set_child(Some(&bx));
    b.set_valign(gtk::Align::Center);
    b.set_focus_on_click(false);
    b
}

fn key(text: &str, icon_name: &str, primary: bool) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("key");
    if primary {
        b.add_css_class("primary");
    }
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 6);
    bx.set_valign(gtk::Align::Center);
    let ic = icon(icon_name, 22);
    ic.set_halign(gtk::Align::Center);
    bx.append(&ic);
    bx.append(&gtk::Label::new(Some(text)));
    b.set_child(Some(&bx));
    b.set_focus_on_click(false);
    b
}

/// „01  POSTFÄCHER“
pub fn section(num: &str, text: &str) -> gtk::Box {
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    if !num.is_empty() {
        bx.append(&label(num, "sec-num"));
    }
    bx.append(&label(&text.to_uppercase(), "sec-label"));
    bx
}

fn vsep() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.add_css_class("vsep");
    b.set_valign(gtk::Align::Center);
    b
}

fn led(on: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.add_css_class("led");
    if !on {
        b.add_css_class("off");
    }
    b.set_valign(gtk::Align::Center);
    b.set_halign(gtk::Align::Center);
    b
}

fn spacer() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_hexpand(true);
    b
}

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

/// Deutlich sichtbare Meldung, wenn eine Mail nicht gesendet werden konnte.
pub fn send_error_dialog(parent: &impl IsA<gtk::Window>, err: &str) {
    let hint = if err.contains("Ungültige Adresse") {
        "Bitte die Empfängeradresse prüfen (Format: name@beispiel.de oder Name <name@beispiel.de>)."
    } else if err.to_lowercase().contains("auth") || err.contains("535") || err.contains("Anmeldung") {
        "Der Postausgangsserver hat die Anmeldung abgelehnt. Bitte Passwort bzw. App-Passwort unter „konto“ prüfen."
    } else if err.to_lowercase().contains("tls") || err.contains("STARTTLS") {
        "Die verschlüsselte Verbindung zum Postausgangsserver kam nicht zustande. Bitte unter „konto“ Port und Verschlüsselung (465 = SSL/TLS, 587 = STARTTLS) prüfen."
    } else {
        "Die Nachricht wurde nicht gesendet. Bitte die Verbindung und die Kontoeinstellungen prüfen."
    };
    gtk::AlertDialog::builder()
        .modal(true)
        .message("Senden fehlgeschlagen")
        .detail(format!("{hint}\n\nDetails: {err}"))
        .buttons(["OK"])
        .build()
        .show(Some(parent));
}

pub fn short_date(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let (Ok(d), Ok(now)) = (glib::DateTime::from_unix_local(ts), glib::DateTime::now_local()) else {
        return String::new();
    };
    if d.ymd() == now.ymd() {
        return d.format("%H:%M").map(|s| s.to_string()).unwrap_or_default();
    }
    if let Ok(y) = now.add_days(-1) {
        if y.ymd() == d.ymd() {
            return "gestern".into();
        }
    }
    let age = now.to_unix() - ts;
    if (0..6 * 86400).contains(&age) {
        return WEEKDAYS[((d.day_of_week() - 1).clamp(0, 6)) as usize].to_string();
    }
    d.format("%d.%m.%y").map(|s| s.to_string()).unwrap_or_default()
}

pub fn long_date(ts: i64) -> String {
    let Ok(d) = glib::DateTime::from_unix_local(ts) else {
        return String::new();
    };
    let wd = WEEKDAYS[((d.day_of_week() - 1).clamp(0, 6)) as usize];
    format!(
        "{wd} {} {}",
        d.format("%d.%m.%Y").map(|s| s.to_string()).unwrap_or_default(),
        d.format("%H:%M").map(|s| s.to_string()).unwrap_or_default()
    )
}

fn initials(name: &str) -> String {
    let mut out: String = name
        .split(|c: char| c.is_whitespace() || c == '.' || c == '@' || c == '_')
        .filter(|w| !w.is_empty())
        .take(2)
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .collect::<String>()
        .to_uppercase();
    if out.is_empty() {
        out.push('?');
    }
    out
}

/// Text → Pango-Markup mit anklickbaren Links.
pub fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let pos = [rest.find("https://"), rest.find("http://")].into_iter().flatten().min();
        let Some(p) = pos else {
            out.push_str(&glib::markup_escape_text(rest));
            break;
        };
        out.push_str(&glib::markup_escape_text(&rest[..p]));
        let tail = &rest[p..];
        let mut end = tail
            .find(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        while end > 0 && tail[..end].ends_with(['.', ',', ';', ':', '!', '?', ')']) {
            end -= 1;
        }
        let url = &tail[..end];
        let esc = glib::markup_escape_text(url);
        out.push_str(&format!("<a href=\"{esc}\">{esc}</a>"));
        rest = &tail[end..];
    }
    out
}

fn human_size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0).replace('.', ",")
    } else if n >= 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{n} B")
    }
}

fn folder_icon(role: Role) -> &'static str {
    match role {
        Role::Inbox => "inbox",
        Role::Drafts => "drafts",
        Role::Sent => "sent",
        Role::Archive => "archive",
        Role::Junk => "junk",
        Role::Trash => "trash",
        Role::Other => "folder",
    }
}

// ------------------------------------------------------------------ Aufbau

impl App {
    pub fn new(gapp: &gtk::Application, demo: bool) -> Rc<App> {
        let (tx, rx) = async_channel::unbounded::<mail::Tagged>();

        let win = gtk::ApplicationWindow::builder()
            .application(gapp)
            .title(APP_NAME)
            .default_width(1500)
            .default_height(940)
            .icon_name(APP_ID)
            .build();
        win.add_css_class("mail1");
        if cfg!(target_os = "macos") {
            win.add_css_class("macos");
        }

        // ---------------- Kopfleiste
        let hb = gtk::HeaderBar::new();
        hb.add_css_class("mail1-hb");
        hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        if cfg!(target_os = "macos") {
            hb.set_decoration_layout(Some("close,minimize,maximize:"));
        }
        let brand = gtk::Box::new(gtk::Orientation::Vertical, 1);
        brand.set_valign(gtk::Align::Center);
        brand.append(&label("thisismade", "brand-title"));
        // „MAIL-1 [v1.6.1] / MAIL DECK“ – Versionsnummer direkt neben MAIL-1
        let sub_row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        sub_row.append(&label("MAIL-1", "brand-sub"));
        let ver = label(&format!("v{}", env!("CARGO_PKG_VERSION")), "version-tag mono");
        ver.set_valign(gtk::Align::Center);
        ver.set_tooltip_text(Some(&format!("{APP_NAME} Version {}", env!("CARGO_PKG_VERSION"))));
        sub_row.append(&ver);
        sub_row.append(&label("/ MAIL DECK", "brand-sub"));
        brand.append(&sub_row);
        brand.set_size_request(214, -1);
        hb.pack_start(&brand);
        let sidebar_btn = pill("", Some("sidebar"), &[]);
        sidebar_btn.set_tooltip_text(Some("Seitenleiste ein/aus"));
        hb.pack_start(&sidebar_btn);
        let tag = label("IMAP", "tag");
        tag.set_valign(gtk::Align::Center);
        hb.pack_start(&tag);

        let menu_btn = pill("", Some("menu"), &[]);
        let search_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        search_box.add_css_class("searchbox");
        search_box.set_valign(gtk::Align::Center);
        let sic = icon("search", 14);
        sic.add_css_class("dim");
        search_box.append(&sic);
        let search = gtk::Entry::new();
        search.add_css_class("plain");
        search.set_placeholder_text(Some("suchen"));
        search.set_hexpand(true);
        search_box.append(&search);
        let b_compose = pill("neu", Some("compose"), &["primary"]);
        let b_refresh = pill("abrufen", Some("refresh"), &[]);
        let b_archive = pill("archiv", Some("archive"), &[]);
        let b_delete = pill("löschen", Some("trash"), &[]);
        let b_junk = pill("werbung", Some("junk"), &[]);
        let b_move = pill("verschieben", Some("folder"), &[]);
        b_move.set_tooltip_text(Some("In einen Ordner verschieben (oder Mail auf einen Ordner links ziehen)"));
        let b_reply = pill("antworten", Some("reply"), &[]);
        let b_replyall = pill("allen", Some("replyall"), &[]);
        let b_forward = pill("weiter", Some("forward"), &[]);
        let flag_btn = pill("markieren", Some("flag"), &[]);
        for w in [
            menu_btn.upcast_ref::<gtk::Widget>(),
            search_box.upcast_ref(),
            vsep().upcast_ref(),
            flag_btn.upcast_ref(),
            b_forward.upcast_ref(),
            b_replyall.upcast_ref(),
            b_reply.upcast_ref(),
            vsep().upcast_ref(),
            b_junk.upcast_ref(),
            b_move.upcast_ref(),
            b_delete.upcast_ref(),
            b_archive.upcast_ref(),
            vsep().upcast_ref(),
            b_refresh.upcast_ref(),
            b_compose.upcast_ref(),
        ] {
            hb.pack_end(w);
        }
        win.set_titlebar(Some(&hb));

        // ---------------- 01 Seitenleiste
        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 12);
        sidebar.add_css_class("sidebar");
        sidebar.set_size_request(300, -1);
        sidebar.append(&section("01", "postfächer"));
        let disp = Rc::new(RefCell::new(DisplayState {
            ticker: "BEREIT".into(),
            ..Default::default()
        }));
        let display = display::widget(disp.clone());
        sidebar.append(&display);
        let mb_list = gtk::ListBox::new();
        mb_list.add_css_class("mailboxes");
        mb_list.set_selection_mode(gtk::SelectionMode::Single);
        let mb_scroll = gtk::ScrolledWindow::new();
        mb_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        mb_scroll.set_vexpand(true);
        mb_scroll.set_child(Some(&mb_list));
        sidebar.append(&mb_scroll);
        let foot = gtk::Box::new(gtk::Orientation::Vertical, 8);
        foot.add_css_class("foot");
        let foot_info = label("", "foot-info mono");
        foot_info.set_ellipsize(gtk::pango::EllipsizeMode::End);
        foot.append(&foot_info);
        let foot_btns = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let b_add = pill("+ konto", None, &["small"]);
        let b_folder = pill("+ ordner", None, &["small"]);
        b_folder.set_tooltip_text(Some(
            "Neuen Ordner im aktuellen Konto anlegen (Rechtsklick auf einen Ordner: Unterordner, umbenennen, löschen)",
        ));
        let b_edit = pill("konto", Some("gear"), &["small"]);
        let b_online = pill("", None, &["small"]);
        let online_led = led(false);
        let ob = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        ob.append(&online_led);
        ob.append(&gtk::Label::new(Some("online")));
        b_online.set_child(Some(&ob));
        b_online.remove_css_class("icon-only");
        foot_btns.append(&b_add);
        foot_btns.append(&b_folder);
        foot_btns.append(&b_edit);
        foot_btns.append(&b_online);
        foot.append(&foot_btns);
        sidebar.append(&foot);

        // ---------------- 02 Liste
        let list_pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list_pane.add_css_class("list-pane");
        list_pane.set_size_request(460, -1);
        let lhead = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        lhead.add_css_class("list-head");
        let lt = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let s2 = section("02", "nachrichten");
        s2.set_margin_bottom(4);
        lt.append(&s2);
        let list_title = label("Eingang", "list-title");
        let list_sub = label("", "list-sub");
        lt.append(&list_title);
        lt.append(&list_sub);
        lhead.append(&lt);
        lhead.append(&spacer());
        let fbox = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        fbox.set_valign(gtk::Align::End);
        let mut filter_btns = vec![];
        for (f, t) in [(Filter::All, "alle"), (Filter::Unread, "ungelesen"), (Filter::Flagged, "markiert")] {
            let b = pill(t, None, &["small"]);
            fbox.append(&b);
            filter_btns.push((f, b));
        }
        lhead.append(&fbox);
        list_pane.append(&lhead);
        let list = gtk::ListBox::new();
        list.add_css_class("messages");
        list.set_selection_mode(gtk::SelectionMode::Single);
        let list_empty = label("Keine Nachrichten", "empty-note");
        list_empty.set_xalign(0.5);
        list_empty.set_margin_top(40);
        list.set_placeholder(Some(&list_empty));
        let lscroll = gtk::ScrolledWindow::new();
        lscroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        lscroll.set_vexpand(true);
        lscroll.set_child(Some(&list));
        list_pane.append(&lscroll);

        // ---------------- 03 Nachricht
        let reader_pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
        reader_pane.set_hexpand(true);
        let rbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        rbar.add_css_class("reader-bar");
        rbar.append(&section("03", "nachricht"));
        rbar.append(&spacer());
        let r_pos = label("", "sec-label");
        r_pos.set_valign(gtk::Align::Center);
        rbar.append(&r_pos);
        let b_prev = pill("", Some("prev"), &[]);
        let b_next = pill("", Some("next"), &[]);
        rbar.append(&b_prev);
        rbar.append(&b_next);
        reader_pane.append(&rbar);

        let reader = gtk::Stack::new();
        reader.set_vexpand(true);
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 10);
        empty.set_valign(gtk::Align::Center);
        empty.set_halign(gtk::Align::Center);
        let eic = icon("mail", 56);
        eic.add_css_class("dim");
        eic.set_halign(gtk::Align::Center);
        empty.append(&eic);
        let empty_title = label("Keine Nachricht ausgewählt", "who-name");
        empty_title.set_xalign(0.5);
        let empty_text = label("", "hint");
        empty_text.set_xalign(0.5);
        empty_text.set_justify(gtk::Justification::Center);
        empty.append(&empty_title);
        empty.append(&empty_text);
        reader.add_named(&empty, Some("empty"));

        let paper = gtk::Box::new(gtk::Orientation::Vertical, 0);
        paper.add_css_class("paper");
        let hdr = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let r_avatar = gtk::Label::new(None);
        r_avatar.add_css_class("avatar");
        r_avatar.set_valign(gtk::Align::Start);
        hdr.append(&r_avatar);
        let who = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let r_name = label("", "who-name");
        let r_addr = label("", "who-sub");
        let r_to = label("", "who-sub");
        r_to.set_wrap(true);
        r_name.set_selectable(true);
        r_addr.set_selectable(true);
        who.append(&r_name);
        who.append(&r_addr);
        who.append(&r_to);
        who.set_hexpand(true);
        hdr.append(&who);
        let r_date = label("", "who-sub mono");
        r_date.set_xalign(1.0);
        r_date.set_valign(gtk::Align::Start);
        hdr.append(&r_date);
        paper.append(&hdr);
        let r_subject = label("", "msg-subject");
        r_subject.set_wrap(true);
        r_subject.set_selectable(true);
        r_subject.set_margin_top(24);
        r_subject.set_margin_bottom(16);
        paper.append(&r_subject);
        // Hinweisleiste (externe Bilder blockiert / HTML im Browser)
        let banner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        banner.add_css_class("banner");
        banner.set_margin_bottom(14);
        let bic = icon("filter", 15);
        bic.add_css_class("orange");
        banner.append(&bic);
        let banner_label = label("", "banner-text");
        banner_label.set_hexpand(true);
        banner_label.set_wrap(true);
        banner.append(&banner_label);
        let banner_load = pill("laden", None, &["small"]);
        let banner_always = pill("immer laden", None, &["small"]);
        let banner_browser = pill("im browser", None, &["small"]);
        banner.append(&banner_load);
        banner.append(&banner_always);
        banner.append(&banner_browser);
        banner.set_visible(false);
        paper.append(&banner);

        let r_body = label("", "bodytext");
        r_body.set_wrap(true);
        r_body.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        r_body.set_selectable(true);
        r_body.set_use_markup(true);
        r_body.set_yalign(0.0);
        r_body.set_max_width_chars(110);
        let r_images = gtk::Box::new(gtk::Orientation::Vertical, 12);
        r_images.set_margin_top(16);
        let text_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text_box.append(&r_body);
        text_box.append(&r_images);
        let reader_scroll = gtk::ScrolledWindow::new();
        reader_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        reader_scroll.set_child(Some(&text_box));
        reader_scroll.set_vexpand(true);
        let body_stack = gtk::Stack::new();
        body_stack.set_vexpand(true);
        body_stack.add_named(&reader_scroll, Some("text"));
        let html_view = crate::htmlview::HtmlView::new();
        banner_browser.set_visible(html_view.is_none());
        if let Some(v) = &html_view {
            body_stack.add_named(&v.widget, Some("html"));
        }
        paper.append(&body_stack);
        let r_att = gtk::FlowBox::new();
        r_att.set_selection_mode(gtk::SelectionMode::None);
        r_att.set_column_spacing(12);
        r_att.set_row_spacing(12);
        r_att.set_margin_top(18);
        r_att.set_homogeneous(false);
        r_att.set_max_children_per_line(4);
        paper.append(&r_att);
        paper.set_vexpand(true);
        let pwrap = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pwrap.set_margin_top(26);
        pwrap.set_margin_bottom(20);
        pwrap.set_margin_start(44);
        pwrap.set_margin_end(44);
        pwrap.append(&paper);
        reader.add_named(&pwrap, Some("msg"));
        reader.set_visible_child_name("empty");
        reader_pane.append(&reader);

        // 04 / 05 Tasten + Schnellantwort
        let keys = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        keys.add_css_class("keys");
        keys.set_valign(gtk::Align::End);
        keys.set_vexpand(false);
        let k4 = gtk::Box::new(gtk::Orientation::Vertical, 8);
        k4.append(&section("04", "aktion"));
        let krow = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let k_reply = key("antworten", "reply", true);
        let k_all = key("allen", "replyall", false);
        let k_fwd = key("weiterleiten", "forward", false);
        let k_arch = key("archivieren", "archive", false);
        for k in [&k_reply, &k_all, &k_fwd, &k_arch] {
            krow.append(k);
        }
        k4.append(&krow);
        keys.append(&k4);
        let k5 = gtk::Box::new(gtk::Orientation::Vertical, 8);
        k5.set_hexpand(true);
        k5.append(&section("05", "schnellantwort"));
        let qbox = gtk::Box::new(gtk::Orientation::Vertical, 4);
        qbox.add_css_class("quick");
        let quick = gtk::Entry::new();
        quick.add_css_class("plain");
        quick.set_placeholder_text(Some("Antwort schreiben …"));
        qbox.append(&quick);
        let qrow = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let quick_hint = label(&"Enter zum Senden · Antwort mit Zitat".to_uppercase(), "sec-label");
        quick_hint.set_valign(gtk::Align::Center);
        qrow.append(&quick_hint);
        qrow.append(&spacer());
        let q_send = pill("senden", None, &["primary", "small"]);
        qrow.append(&q_send);
        qbox.append(&qrow);
        k5.append(&qbox);
        keys.append(&k5);
        reader_pane.append(&keys);

        let main = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        main.add_css_class("dots");
        main.append(&sidebar);
        main.append(&list_pane);
        main.append(&reader_pane);
        win.set_child(Some(&main));

        let app = Rc::new(App {
            gapp: gapp.clone(),
            win,
            tx,
            st: RefCell::new(State::default()),
            demo,
            building: Cell::new(false),
            gen: Cell::new(0),
            disp,
            display,
            sidebar,
            mb_list,
            foot_info,
            online_led,
            list,
            list_title,
            list_sub,
            list_empty,
            filter_btns,
            search,
            reader,
            reader_scroll,
            empty_title,
            empty_text,
            r_pos,
            r_avatar,
            r_name,
            r_addr,
            r_to,
            r_date,
            r_subject,
            r_body,
            r_att,
            r_images,
            body_stack,
            html_view,
            banner,
            banner_label,
            banner_load: banner_load.clone(),
            banner_always: banner_always.clone(),
            remote_once: RefCell::new(None),
            html_loaded: RefCell::new(None),
            flag_btn,
            quick,
            quick_hint,
        });

        // ---------------- Signale
        let a = app.clone();
        sidebar_btn.connect_clicked(move |_| a.sidebar.set_visible(!a.sidebar.is_visible()));
        let a = app.clone();
        b_compose.connect_clicked(move |_| a.compose_new());
        let a = app.clone();
        b_refresh.connect_clicked(move |_| a.refresh());
        let a = app.clone();
        b_archive.connect_clicked(move |_| a.move_current(Role::Archive));
        let a = app.clone();
        k_arch.connect_clicked(move |_| a.move_current(Role::Archive));
        let a = app.clone();
        b_delete.connect_clicked(move |_| a.delete_current());
        let a = app.clone();
        b_junk.connect_clicked(move |_| a.move_current(Role::Junk));
        let a = app.clone();
        b_move.connect_clicked(move |b| a.show_move_menu(b));
        let a = app.clone();
        b_reply.connect_clicked(move |_| a.reply(false));
        let a = app.clone();
        k_reply.connect_clicked(move |_| a.reply(false));
        let a = app.clone();
        b_replyall.connect_clicked(move |_| a.reply(true));
        let a = app.clone();
        k_all.connect_clicked(move |_| a.reply(true));
        let a = app.clone();
        b_forward.connect_clicked(move |_| a.forward());
        let a = app.clone();
        k_fwd.connect_clicked(move |_| a.forward());
        let a = app.clone();
        app.flag_btn.connect_clicked(move |_| a.toggle_flag());
        let a = app.clone();
        b_prev.connect_clicked(move |_| a.step(-1));
        let a = app.clone();
        b_next.connect_clicked(move |_| a.step(1));
        let a = app.clone();
        b_add.connect_clicked(move |_| crate::account::open(&a, None));
        let a = app.clone();
        b_folder.connect_clicked(move |_| {
            let acc = a.st.borrow().cur.as_ref().map(|c| c.0).unwrap_or(0);
            if a.st.borrow().cfg.accounts.is_empty() {
                a.flash("Bitte zuerst ein Konto anlegen");
                return;
            }
            a.new_folder_dialog(acc, None);
        });
        let a = app.clone();
        b_edit.connect_clicked(move |_| {
            let idx = a.st.borrow().cur.as_ref().map(|c| c.0).unwrap_or(0);
            let n = a.st.borrow().cfg.accounts.len();
            crate::account::open(&a, if n > 0 { Some(idx.min(n - 1)) } else { None });
        });
        let a = app.clone();
        b_online.connect_clicked(move |_| a.refresh());
        let a = app.clone();
        menu_btn.connect_clicked(move |b| a.show_menu(b));
        for (f, b) in app.filter_btns.iter() {
            let a = app.clone();
            let f = *f;
            b.connect_clicked(move |_| {
                a.st.borrow_mut().filter = f;
                a.update_filter_buttons();
                a.rebuild_list();
            });
        }
        let a = app.clone();
        app.search.connect_changed(move |e| {
            a.st.borrow_mut().query = e.text().to_lowercase();
            a.rebuild_list();
        });
        let a = app.clone();
        app.mb_list.connect_row_selected(move |_, row| {
            if a.building.get() {
                return;
            }
            let Some(row) = row else { return };
            let target = a.st.borrow().mb_rows.get(row.index() as usize).cloned().flatten();
            if let Some((acc, name)) = target {
                a.open_folder(acc, &name);
            }
        });
        let a = app.clone();
        app.list.connect_row_selected(move |_, row| {
            if a.building.get() {
                return;
            }
            let Some(row) = row else { return };
            let uid = a.st.borrow().list_rows.get(row.index() as usize).copied();
            if let Some(uid) = uid {
                a.show_message(uid);
            }
        });
        // Entf in der Liste löscht die gewählte Nachricht (nicht beim Tippen)
        let keyc = gtk::EventControllerKey::new();
        let a = app.clone();
        keyc.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gtk::gdk::Key::Delete || keyval == gtk::gdk::Key::BackSpace {
                a.delete_current();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        app.list.add_controller(keyc);
        let a = app.clone();
        banner_load.connect_clicked(move |_| {
            let target = a.selected_summary().map(|(acc, f, s)| (acc, f, s.uid));
            if let Some((acc, f, uid)) = target {
                *a.remote_once.borrow_mut() = Some((acc, f, uid));
                a.render_reader(uid);
            }
        });
        let a = app.clone();
        banner_always.connect_clicked(move |_| {
            {
                let mut st = a.st.borrow_mut();
                st.cfg.load_remote_images = true;
                let _ = config::save(&st.cfg);
            }
            a.flash("Externe Bilder werden ab jetzt immer geladen (Menü → „Externe Bilder blockieren“)");
            let sel = a.st.borrow().sel;
            if let Some(uid) = sel {
                a.render_reader(uid);
            }
        });
        let a = app.clone();
        banner_browser.connect_clicked(move |_| {
            if let Some((acc, folder, f)) = a.selected_full() {
                let allow = a.remote_allowed(acc, &folder, f.uid);
                let html = f.html.clone().unwrap_or_else(|| crate::html::text_to_html(&f.text));
                let doc = crate::html::prepare(&html, &f.inline, &f.image_attachments(), allow);
                crate::htmlview::open_in_browser(&a.win, &doc, f.uid);
            }
        });
        let a = app.clone();
        app.quick.connect_activate(move |_| a.quick_reply());
        let a = app.clone();
        q_send.connect_clicked(move |_| a.quick_reply());

        // Ereignisse aus den IMAP-Threads
        let a = app.clone();
        glib::spawn_future_local(async move {
            while let Ok((gen, ev)) = rx.recv().await {
                if gen == a.gen.get() {
                    a.on_event(ev);
                }
            }
        });
        // Lauflicht im Display während des Abrufs
        let a = app.clone();
        glib::timeout_add_local(Duration::from_millis(90), move || {
            let busy = a.st.borrow().busy.iter().any(|b| *b);
            let changed = {
                let mut d = a.disp.borrow_mut();
                let was = d.busy;
                d.busy = busy;
                if busy {
                    d.phase = d.phase.wrapping_add(1);
                }
                busy || was
            };
            if changed {
                a.display.queue_draw();
            }
            glib::ControlFlow::Continue
        });
        // Alle 2 Minuten neue Nachrichten abrufen
        let a = app.clone();
        glib::timeout_add_seconds_local(120, move || {
            a.refresh();
            glib::ControlFlow::Continue
        });

        app.update_filter_buttons();
        app
    }

    // ------------------------------------------------------------------ Start / Konten

    pub fn start(self: &Rc<Self>) {
        if self.demo {
            crate::demo::load(self);
            return;
        }
        let cfg = config::load();
        self.st.borrow_mut().cfg = cfg;
        self.start_workers();
        if self.st.borrow().cfg.accounts.is_empty() {
            self.set_empty("Willkommen bei MAIL-1", "Lege zuerst ein E-Mail-Konto an:\n„+ konto“ unten links.");
            let a = self.clone();
            glib::idle_add_local_once(move || crate::account::open(&a, None));
        }
    }

    pub fn start_workers(self: &Rc<Self>) {
        // alte Threads beenden
        {
            let mut st = self.st.borrow_mut();
            for w in st.workers.drain(..).flatten() {
                w.stop();
            }
            st.validity.clear();
            let n = st.cfg.accounts.len();
            st.folders = vec![vec![]; n];
            st.online = vec![false; n];
            st.busy = vec![false; n];
            st.cur = None;
            st.msgs.clear();
            st.bodies.clear();
            st.sel = None;
        }
        self.gen.set(self.gen.get() + 1);
        let gen = self.gen.get();
        let accounts = self.st.borrow().cfg.accounts.clone();
        let mut workers = vec![];
        for (i, acc) in accounts.iter().enumerate() {
            match config::get_password(acc) {
                Some(pw) => {
                    let w = mail::spawn(i, gen, acc.clone(), pw, self.tx.clone());
                    w.send(Cmd::Sync);
                    workers.push(Some(w));
                }
                None => {
                    self.flash(&format!("Kein Passwort für {} gespeichert", acc.email));
                    workers.push(None);
                }
            }
        }
        self.st.borrow_mut().workers = workers;
        self.rebuild_sidebar();
        self.rebuild_list();
        self.show_reader_empty();
        self.update_display();
    }

    pub fn send_cmd(&self, acc: usize, cmd: Cmd) {
        if let Some(Some(w)) = self.st.borrow().workers.get(acc) {
            w.send(cmd);
        }
    }

    pub fn refresh(self: &Rc<Self>) {
        if self.demo {
            self.flash("Demo-Modus: kein Abruf");
            return;
        }
        let n = self.st.borrow().workers.len();
        let cur = self.st.borrow().cur.clone();
        for i in 0..n {
            self.send_cmd(i, Cmd::Sync);
        }
        if let Some((acc, f)) = cur {
            self.send_cmd(acc, Cmd::Open(f));
        }
    }

    pub fn flash(&self, msg: &str) {
        self.foot_info.set_text(msg);
        self.foot_info.set_tooltip_text(Some(msg));
        self.disp.borrow_mut().ticker = msg.to_string();
        self.display.queue_draw();
    }

    // ------------------------------------------------------------------ Ereignisse

    fn on_event(self: &Rc<Self>, ev: Ev) {
        match ev {
            Ev::Busy(i, b) => {
                if let Some(x) = self.st.borrow_mut().busy.get_mut(i) {
                    *x = b;
                }
                if !b {
                    let now = glib::DateTime::now_local()
                        .ok()
                        .and_then(|d| d.format("%H:%M").ok())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let n = self.st.borrow().cfg.accounts.len();
                    let msg = format!("{n} {} · IMAP · letzter abruf {now}", if n == 1 { "konto" } else { "konten" });
                    self.foot_info.set_text(&msg);
                    self.disp.borrow_mut().ticker = msg;
                }
            }
            Ev::Online(i, on) => {
                if let Some(x) = self.st.borrow_mut().online.get_mut(i) {
                    *x = on;
                }
                self.update_display();
            }
            Ev::Folders(i, folders) => {
                let need_open = {
                    let mut st = self.st.borrow_mut();
                    if let Some(x) = st.folders.get_mut(i) {
                        *x = folders.clone();
                    }
                    st.cur.is_none()
                };
                self.rebuild_sidebar();
                if need_open {
                    if let Some(inbox) = folders.iter().find(|f| f.role == Role::Inbox).or(folders.first()) {
                        self.open_folder(i, &inbox.name.clone());
                    }
                }
                self.update_display();
            }
            Ev::List(i, folder, items, validity) => {
                // Ordner wurde auf dem Server neu angelegt → alte Inhalte verwerfen
                if let Some(v) = validity {
                    let mut st = self.st.borrow_mut();
                    let key = (i, folder.clone());
                    if st.validity.get(&key).is_some_and(|old| *old != v) {
                        st.bodies.retain(|(a, f, _), _| !(*a == i && *f == folder));
                    }
                    st.validity.insert(key, v);
                }
                let is_cur = self.st.borrow().cur.as_ref() == Some(&(i, folder.clone()));
                if !is_cur {
                    return;
                }
                {
                    let mut st = self.st.borrow_mut();
                    // Vorschauen aus bereits geladenen Inhalten übernehmen
                    let mut items = items;
                    for s in items.iter_mut() {
                        if let Some(b) = st.bodies.get(&(i, folder.clone(), s.uid)) {
                            s.preview = mail::preview_of(&b.text);
                            s.attach |= !b.attachments.is_empty();
                        }
                    }
                    st.msgs = items;
                    st.loading = false;
                }
                self.rebuild_list();
                self.update_counts_from_list();
                let sel = self.st.borrow().sel;
                if sel.is_none() {
                    self.select_index(0);
                }
            }
            Ev::Bodies(i, folder, bodies) => {
                let is_cur = self.st.borrow().cur.as_ref() == Some(&(i, folder.clone()));
                {
                    let mut st = self.st.borrow_mut();
                    for b in bodies {
                        if is_cur {
                            if let Some(s) = st.msgs.iter_mut().find(|s| s.uid == b.uid) {
                                s.preview = mail::preview_of(&b.text);
                                s.attach |= !b.attachments.is_empty();
                            }
                        }
                        st.bodies.insert((i, folder.clone(), b.uid), b);
                    }
                }
                if is_cur {
                    self.rebuild_list();
                    let sel = self.st.borrow().sel;
                    if let Some(uid) = sel {
                        self.render_reader(uid);
                    }
                }
            }
            Ev::Body(i, folder, full) => {
                let uid = full.uid;
                self.st.borrow_mut().bodies.insert((i, folder.clone(), uid), full);
                let show = {
                    let st = self.st.borrow();
                    st.cur.as_ref() == Some(&(i, folder)) && st.sel == Some(uid)
                };
                if show {
                    self.render_reader(uid);
                }
            }
            Ev::FolderCreated(_, name) => {
                self.flash(&format!(
                    "Ordner „{}“ angelegt",
                    mail::decode_utf7(name.rsplit(['/', '.']).next().unwrap_or(&name))
                ));
            }
            Ev::FolderRenamed(i, from, to) => {
                let is_cur = self.st.borrow().cur.as_ref() == Some(&(i, from.clone()));
                if is_cur {
                    self.st.borrow_mut().cur = None;
                    self.open_folder(i, &to);
                }
                self.flash("Ordner umbenannt");
            }
            Ev::FolderDeleted(i, name) => {
                let is_cur = self.st.borrow().cur.as_ref() == Some(&(i, name.clone()));
                if is_cur {
                    self.st.borrow_mut().cur = None;
                    self.open_folder(i, "INBOX");
                }
                self.flash("Ordner gelöscht");
            }
            Ev::NewMail(i, n, from, subject) => {
                let acc = self.st.borrow().cfg.accounts.get(i).map(|a| a.label()).unwrap_or_default();
                let title = if n == 1 {
                    "Neue E-Mail".to_string()
                } else {
                    format!("{n} neue E-Mails")
                };
                let body = if from.is_empty() { acc } else { format!("{from}: {subject}") };
                let note = gio::Notification::new(&title);
                note.set_body(Some(&body));
                self.gapp.send_notification(Some("new-mail"), &note);
                self.flash(&title);
            }
            Ev::Error(i, e) => {
                let acc = self.st.borrow().cfg.accounts.get(i).map(|a| a.email.clone()).unwrap_or_default();
                self.st.borrow_mut().loading = false;
                self.flash(&format!("{acc}: {e}"));
                eprintln!("[{acc}] {e}");
                self.rebuild_list();
            }
        }
    }

    // ------------------------------------------------------------------ Seitenleiste

    pub fn rebuild_sidebar(self: &Rc<Self>) {
        self.building.set(true);
        self.mb_list.remove_all();
        let st = self.st.borrow();
        let mut rows: Vec<Option<(usize, String)>> = vec![];
        let multi = st.cfg.accounts.len() > 1;
        let mut select: Option<i32> = None;

        let header = |text: &str, led_on: Option<bool>| {
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_selectable(false);
            row.add_css_class("header");
            let bx = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            if let Some(on) = led_on {
                bx.append(&led(on));
                let l = label(text, "acc-label");
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                bx.append(&l);
            } else {
                bx.append(&label(&text.to_uppercase(), "sec-label"));
            }
            row.set_child(Some(&bx));
            row
        };
        let item = |icon_name: &str, text: &str, count: u32, sub: bool| {
            let row = gtk::ListBoxRow::new();
            let bx = gtk::Box::new(gtk::Orientation::Horizontal, 11);
            if sub {
                bx.set_margin_start(18);
            }
            bx.append(&icon(icon_name, 17));
            let l = label(text, if sub { "mb-label sub" } else { "mb-label" });
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            l.set_hexpand(true);
            bx.append(&l);
            if count > 0 {
                bx.append(&label(&count.to_string(), "count"));
            }
            row.set_child(Some(&bx));
            row
        };

        // Favoriten: alle Eingänge
        self.mb_list.append(&header("favoriten", None));
        rows.push(None);
        for (i, acc) in st.cfg.accounts.iter().enumerate() {
            let folders = st.folders.get(i).cloned().unwrap_or_default();
            if let Some(f) = folders.iter().find(|f| f.role == Role::Inbox) {
                let text = if multi {
                    format!("Eingang · {}", acc.label())
                } else {
                    "Eingang".to_string()
                };
                let row = item("inbox", &text, f.unseen, false);
                if st.cur.as_ref() == Some(&(i, f.name.clone())) {
                    select = Some(rows.len() as i32);
                }
                self.mb_list.append(&row);
                rows.push(Some((i, f.name.clone())));
            }
        }
        if !multi {
            for (i, _) in st.cfg.accounts.iter().enumerate() {
                for role in [Role::Drafts, Role::Sent] {
                    if let Some(f) = st.folders.get(i).and_then(|fs| fs.iter().find(|f| f.role == role)) {
                        let row = item(folder_icon(role), &f.label, if role == Role::Drafts { f.total } else { 0 }, false);
                        if st.cur.as_ref() == Some(&(i, f.name.clone())) {
                            select = Some(rows.len() as i32);
                        }
                        self.mb_list.append(&row);
                        rows.push(Some((i, f.name.clone())));
                    }
                }
            }
        }

        // Konten mit allen Ordnern
        self.mb_list.append(&header("konten", None));
        rows.push(None);
        for (i, acc) in st.cfg.accounts.iter().enumerate() {
            let online = st.online.get(i).copied().unwrap_or(false);
            let hrow = header(&format!("{} · {}", acc.label(), acc.email), Some(online));
            hrow.set_tooltip_text(Some("Rechtsklick: neuer Ordner"));
            self.add_folder_menu(&hrow, i, None);
            self.mb_list.append(&hrow);
            rows.push(None);
            let folders = st.folders.get(i).cloned().unwrap_or_default();
            if folders.is_empty() {
                let row = gtk::ListBoxRow::new();
                row.set_selectable(false);
                row.set_activatable(false);
                let l = label(
                    if st.workers.get(i).map(|w| w.is_some()).unwrap_or(false) {
                        "verbinde …"
                    } else {
                        "kein Passwort"
                    },
                    "hint",
                );
                l.set_margin_start(30);
                row.set_child(Some(&l));
                self.mb_list.append(&row);
                rows.push(None);
            }
            for f in folders.iter() {
                let count = if f.role == Role::Inbox || f.role == Role::Other {
                    f.unseen
                } else {
                    0
                };
                let row = item(folder_icon(f.role), &f.label, count, true);
                self.add_folder_drop(&row, i, &f.name);
                self.add_folder_menu(&row, i, Some(f.clone()));
                if f.depth > 0 {
                    if let Some(bx) = row.child() {
                        bx.set_margin_start(18 + 14 * f.depth as i32);
                    }
                }
                if st.cur.as_ref() == Some(&(i, f.name.clone())) && select.is_none() {
                    select = Some(rows.len() as i32);
                }
                self.mb_list.append(&row);
                rows.push(Some((i, f.name.clone())));
            }
        }
        drop(st);
        self.st.borrow_mut().mb_rows = rows;
        if let Some(idx) = select {
            if let Some(row) = self.mb_list.row_at_index(idx) {
                self.mb_list.select_row(Some(&row));
            }
        }
        self.building.set(false);
        self.update_online();
    }

    fn update_online(&self) {
        let st = self.st.borrow();
        let any = st.online.iter().any(|o| *o);
        if any {
            self.online_led.remove_css_class("off");
        } else {
            self.online_led.add_css_class("off");
        }
    }

    pub fn current_folder(&self) -> Option<Folder> {
        let st = self.st.borrow();
        let (acc, name) = st.cur.clone()?;
        st.folders.get(acc)?.iter().find(|f| f.name == name).cloned()
    }

    pub fn open_folder(self: &Rc<Self>, acc: usize, name: &str) {
        {
            let mut st = self.st.borrow_mut();
            if st.cur.as_ref() == Some(&(acc, name.to_string())) && !st.msgs.is_empty() {
                return;
            }
            st.cur = Some((acc, name.to_string()));
            st.msgs.clear();
            st.sel = None;
            st.loading = !self.demo;
        }
        let f = self.current_folder();
        let title = f.as_ref().map(|f| f.label.clone()).unwrap_or_else(|| name.to_string());
        self.list_title.set_text(&title);
        self.list_sub.set_text("lädt …");
        self.rebuild_list();
        self.show_reader_empty();
        if self.demo {
            crate::demo::open(self, name);
        } else {
            self.send_cmd(acc, Cmd::Open(name.to_string()));
        }
        self.update_display();
    }

    // ------------------------------------------------------------------ Liste

    fn visible(&self) -> Vec<Summary> {
        let st = self.st.borrow();
        st.msgs
            .iter()
            .filter(|s| match st.filter {
                Filter::All => true,
                Filter::Unread => !s.seen,
                Filter::Flagged => s.flagged,
            })
            .filter(|s| {
                st.query.is_empty()
                    || s.subject.to_lowercase().contains(&st.query)
                    || s.from_name.to_lowercase().contains(&st.query)
                    || s.from_addr.to_lowercase().contains(&st.query)
                    || s.preview.to_lowercase().contains(&st.query)
            })
            .cloned()
            .collect()
    }

    fn update_filter_buttons(&self) {
        let f = self.st.borrow().filter;
        for (k, b) in self.filter_btns.iter() {
            if *k == f {
                b.add_css_class("accent");
            } else {
                b.remove_css_class("accent");
            }
        }
    }

    fn message_row(s: &Summary) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::new();
        let outer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let l = led(true);
        l.set_valign(gtk::Align::Start);
        l.set_margin_top(7);
        if s.seen {
            l.add_css_class("none");
        }
        outer.append(&l);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
        col.set_hexpand(true);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let from = label(&s.from_name, if s.seen { "from read" } else { "from" });
        from.set_ellipsize(gtk::pango::EllipsizeMode::End);
        top.append(&from);
        if s.attach {
            let i = icon("clip", 13);
            i.add_css_class("dim");
            top.append(&i);
        }
        if s.answered {
            let i = icon("reply", 13);
            i.add_css_class("dim");
            top.append(&i);
        }
        if s.flagged {
            let i = icon("flagfill", 13);
            i.add_css_class("orange");
            top.append(&i);
        }
        top.append(&spacer());
        top.append(&label(&short_date(s.date), "time"));
        col.append(&top);
        let subj = label(&s.subject, "subject");
        subj.set_ellipsize(gtk::pango::EllipsizeMode::End);
        col.append(&subj);
        if !s.preview.is_empty() {
            let p = label(&s.preview, "preview");
            p.set_wrap(true);
            p.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            p.set_lines(2);
            p.set_ellipsize(gtk::pango::EllipsizeMode::End);
            p.set_max_width_chars(60);
            col.append(&p);
        }
        outer.append(&col);
        row.set_child(Some(&outer));
        row
    }

    pub fn rebuild_list(self: &Rc<Self>) {
        self.building.set(true);
        self.list.remove_all();
        let vis = self.visible();
        let sel = self.st.borrow().sel;
        let mut sel_idx = None;
        for (i, s) in vis.iter().enumerate() {
            let row = Self::message_row(s);
            let drag = gtk::DragSource::new();
            drag.set_actions(gtk::gdk::DragAction::MOVE);
            let uid = s.uid;
            drag.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&format!("mail1-uid:{uid}").to_value())));
            let r2 = row.clone();
            drag.connect_drag_begin(move |src, _| {
                src.set_icon(Some(&gtk::WidgetPaintable::new(Some(&r2))), 20, 20);
            });
            row.add_controller(drag);
            self.list.append(&row);
            if Some(s.uid) == sel {
                sel_idx = Some(i as i32);
            }
        }
        {
            let mut st = self.st.borrow_mut();
            st.list_rows = vis.iter().map(|s| s.uid).collect();
            let total = st.msgs.len();
            let unread = st.msgs.iter().filter(|s| !s.seen).count();
            let txt = if st.loading {
                "lädt …".to_string()
            } else {
                format!("{total} Nachrichten, {unread} ungelesen")
            };
            self.list_sub.set_text(&txt);
            self.list_empty.set_text(if st.loading {
                "Nachrichten werden geladen …"
            } else if !st.query.is_empty() {
                "Keine Treffer"
            } else if st.cur.is_none() {
                "Kein Postfach geöffnet"
            } else {
                "Keine Nachrichten"
            });
        }
        if let Some(idx) = sel_idx {
            if let Some(row) = self.list.row_at_index(idx) {
                self.list.select_row(Some(&row));
            }
        }
        self.building.set(false);
        self.update_position();
    }

    fn select_index(self: &Rc<Self>, idx: i32) {
        if let Some(row) = self.list.row_at_index(idx) {
            self.list.select_row(Some(&row));
        }
    }

    fn step(self: &Rc<Self>, d: i32) {
        let idx = self.list.selected_row().map(|r| r.index()).unwrap_or(-1);
        let n = self.st.borrow().list_rows.len() as i32;
        let next = (idx + d).clamp(0, (n - 1).max(0));
        if n > 0 {
            self.select_index(next);
        }
    }

    fn update_position(&self) {
        let st = self.st.borrow();
        let n = st.list_rows.len();
        let pos = st.sel.and_then(|u| st.list_rows.iter().position(|x| *x == u));
        self.r_pos.set_text(&match pos {
            Some(p) => format!("NACHRICHT {} / {}", p + 1, n),
            None => String::new(),
        });
    }

    fn update_counts_from_list(self: &Rc<Self>) {
        // Zähler des aktuellen Ordners an die geladene Liste angleichen
        let changed = {
            let mut st = self.st.borrow_mut();
            let Some((acc, name)) = st.cur.clone() else { return };
            let unseen = st.msgs.iter().filter(|s| !s.seen).count() as u32;
            let total = st.msgs.len() as u32;
            match st.folders.get_mut(acc).and_then(|fs| fs.iter_mut().find(|f| f.name == name)) {
                Some(f) if f.unseen != unseen && f.total <= mail::LIST_LIMIT => {
                    f.unseen = unseen;
                    f.total = f.total.max(total);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.rebuild_sidebar();
        }
        self.update_display();
    }

    pub fn update_display(&self) {
        let (unread, total, online, offline) = {
            let st = self.st.borrow();
            let f = st
                .cur
                .as_ref()
                .and_then(|(a, n)| st.folders.get(*a)?.iter().find(|f| &f.name == n).cloned());
            let unread = f.as_ref().map(|f| f.unseen).unwrap_or(0);
            let total = f
                .as_ref()
                .map(|f| f.total.max(st.msgs.len() as u32))
                .unwrap_or(st.msgs.len() as u32);
            let online = st.online.iter().any(|o| *o) || self.demo;
            let offline = !online && !st.cfg.accounts.is_empty();
            (unread, total, online, offline)
        };
        {
            let mut d = self.disp.borrow_mut();
            d.unread = unread;
            d.total = total;
            d.online = online;
            d.offline = offline;
        }
        self.display.queue_draw();
        self.update_online();
    }

    // ------------------------------------------------------------------ Lesen

    fn set_empty(&self, title: &str, text: &str) {
        self.empty_title.set_text(title);
        self.empty_text.set_text(text);
        self.reader.set_visible_child_name("empty");
    }

    fn show_reader_empty(&self) {
        let has_acc = !self.st.borrow().cfg.accounts.is_empty() || self.demo;
        if has_acc {
            self.set_empty("Keine Nachricht ausgewählt", "");
        } else {
            self.set_empty("Willkommen bei MAIL-1", "Lege zuerst ein E-Mail-Konto an:\n„+ konto“ unten links.");
        }
        self.r_pos.set_text("");
    }

    fn selected_summary(&self) -> Option<(usize, String, Summary)> {
        let st = self.st.borrow();
        let (acc, f) = st.cur.clone()?;
        let uid = st.sel?;
        let s = st.msgs.iter().find(|s| s.uid == uid)?.clone();
        Some((acc, f, s))
    }

    pub fn selected_full(&self) -> Option<(usize, String, Full)> {
        let (acc, f, s) = self.selected_summary()?;
        let st = self.st.borrow();
        let full = st.bodies.get(&(acc, f.clone(), s.uid))?.clone();
        Some((acc, f, full))
    }

    fn show_message(self: &Rc<Self>, uid: u32) {
        self.st.borrow_mut().sel = Some(uid);
        let Some((acc, folder, s)) = self.selected_summary() else { return };
        let cached = self.st.borrow().bodies.contains_key(&(acc, folder.clone(), uid));
        if !cached && !self.demo {
            self.send_cmd(acc, Cmd::Body(folder.clone(), uid));
        }
        self.render_reader(uid);
        self.reader_scroll.vadjustment().set_value(0.0);
        // als gelesen markieren
        if !s.seen {
            {
                let mut st = self.st.borrow_mut();
                if let Some(m) = st.msgs.iter_mut().find(|m| m.uid == uid) {
                    m.seen = true;
                }
                if let Some(f) = st.folders.get_mut(acc).and_then(|fs| fs.iter_mut().find(|f| f.name == folder)) {
                    f.unseen = f.unseen.saturating_sub(1);
                }
            }
            if !self.demo {
                self.send_cmd(acc, Cmd::Flag(folder, uid, "\\Seen", true));
            }
            let a = self.clone();
            glib::idle_add_local_once(move || {
                a.rebuild_list();
                a.rebuild_sidebar();
                a.update_display();
            });
        }
        self.update_position();
    }

    fn render_reader(self: &Rc<Self>, uid: u32) {
        let Some((acc, folder, s)) = self.selected_summary() else { return };
        if s.uid != uid {
            return;
        }
        let full = self.st.borrow().bodies.get(&(acc, folder.clone(), uid)).cloned();
        self.reader.set_visible_child_name("msg");
        self.r_avatar.set_text(&initials(&s.from_name));
        self.r_name.set_text(&s.from_name);
        self.r_addr.set_text(&s.from_addr);
        let ld = long_date(s.date);
        self.r_date
            .set_text(&ld.rsplit_once(' ').map(|(a, b)| format!("{a}\n{b}")).unwrap_or(ld.clone()));
        self.r_subject.set_text(&s.subject);
        self.update_flag_button(s.flagged);
        while let Some(c) = self.r_att.first_child() {
            self.r_att.remove(&c);
        }
        match full {
            Some(f) => {
                let mut to = format!("An: {}", f.to.join(", "));
                if !f.cc.is_empty() {
                    to.push_str(&format!(" · Kopie: {}", f.cc.join(", ")));
                }
                self.r_to.set_text(&to);
                self.show_body(acc, &folder, &f);
                self.r_att.set_visible(!f.attachments.is_empty());
                for att in f.attachments.iter() {
                    self.r_att.insert(&self.attachment_chip(att), -1);
                }
                let first = s.from_name.split_whitespace().next().unwrap_or("").to_string();
                self.quick.set_placeholder_text(Some(&format!(
                    "Antwort an {} schreiben …",
                    if first.is_empty() { &s.from_addr } else { &first }
                )));
            }
            None => {
                self.r_to.set_text("");
                self.banner.set_visible(false);
                self.clear_images();
                self.body_stack.set_visible_child_name("text");
                self.r_body.set_text("Inhalt wird geladen …");
                self.r_att.set_visible(false);
            }
        }
    }

    fn remote_allowed(&self, acc: usize, folder: &str, uid: u32) -> bool {
        self.st.borrow().cfg.load_remote_images || *self.remote_once.borrow() == Some((acc, folder.to_string(), uid))
    }

    fn clear_images(&self) {
        while let Some(c) = self.r_images.first_child() {
            self.r_images.remove(&c);
        }
    }

    /// Inhalt anzeigen: HTML (mit Bildern) in der WebKit-Ansicht, sonst Text + Bilder.
    fn show_body(&self, acc: usize, folder: &str, f: &Full) {
        let images = f.image_attachments();
        let allow = self.remote_allowed(acc, folder, f.uid);
        let remote = f.html.as_deref().map(crate::html::has_remote).unwrap_or(false);
        self.clear_images();
        if let Some(view) = &self.html_view {
            if f.html.is_some() || !images.is_empty() {
                // nur neu laden, wenn sich Nachricht oder Erlaubnis geändert haben
                let key = (acc, folder.to_string(), f.uid, allow);
                if self.html_loaded.borrow().as_ref() != Some(&key) {
                    let html = f.html.clone().unwrap_or_else(|| crate::html::text_to_html(&f.text));
                    view.load(&crate::html::prepare(&html, &f.inline, &images, allow));
                    *self.html_loaded.borrow_mut() = Some(key);
                }
                self.body_stack.set_visible_child_name("html");
                self.banner.set_visible(remote && !allow);
                self.banner_label
                    .set_text("Externe Bilder wurden zum Schutz deiner Privatsphäre blockiert.");
                self.banner_load.set_visible(true);
                self.banner_always.set_visible(true);
                return;
            }
        }
        // Textansicht (macOS bzw. reine Textmails)
        *self.html_loaded.borrow_mut() = None;
        self.body_stack.set_visible_child_name("text");
        let text: String = f.text.trim_end().chars().take(200_000).collect();
        let text = if text.trim().is_empty() && !f.attachments.is_empty() {
            "(nur Anhänge)".to_string()
        } else {
            text
        };
        self.r_body.set_markup(&linkify(&text));
        for (_, data) in images.iter() {
            let bytes = glib::Bytes::from(data);
            if let Ok(tex) = gtk::gdk::Texture::from_bytes(&bytes) {
                let pic = gtk::Picture::for_paintable(&tex);
                pic.set_can_shrink(true);
                pic.set_content_fit(gtk::ContentFit::ScaleDown);
                pic.set_halign(gtk::Align::Start);
                pic.set_size_request(-1, tex.height().min(480));
                pic.add_css_class("mail-image");
                self.r_images.append(&pic);
            }
        }
        // HTML ohne eingebettete Ansicht (macOS): gestaltete Fassung im Browser anbieten
        self.banner.set_visible(f.html.is_some());
        self.banner_label
            .set_text("Diese E-Mail ist gestaltet (HTML). Die vollständige Ansicht mit Bildern öffnet sich im Browser.");
        self.banner_load.set_visible(false);
        self.banner_always.set_visible(false);
    }

    fn update_flag_button(&self, flagged: bool) {
        if flagged {
            self.flag_btn.add_css_class("accent");
        } else {
            self.flag_btn.remove_css_class("accent");
        }
        if let Some(bx) = self.flag_btn.child() {
            if let Some(l) = bx.last_child().and_downcast::<gtk::Label>() {
                l.set_text(if flagged { "markiert" } else { "markieren" });
            }
        }
    }

    fn attachment_chip(&self, att: &mail::Attachment) -> gtk::Button {
        let b = gtk::Button::new();
        b.add_css_class("file");
        b.set_tooltip_text(Some("Anhang speichern"));
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let ext = att
            .name
            .rsplit_once('.')
            .map(|(_, e)| e.to_uppercase())
            .unwrap_or_else(|| "DATEI".into());
        let ft = gtk::Label::new(Some(&ext.chars().take(4).collect::<String>()));
        ft.add_css_class("ft");
        ft.set_yalign(0.85);
        bx.append(&ft);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        col.set_valign(gtk::Align::Center);
        let n = label(&att.name, "file-name");
        n.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        n.set_max_width_chars(26);
        col.append(&n);
        col.append(&label(&human_size(att.data.len()), "file-size mono"));
        bx.append(&col);
        let dl = icon("download", 16);
        dl.add_css_class("dim");
        bx.append(&dl);
        b.set_child(Some(&bx));
        let att = att.clone();
        let win = self.win.clone();
        b.connect_clicked(move |_| {
            // Dateiname aus der Mail entschärfen (keine Pfade, keine Steuerzeichen)
            let safe: String = att
                .name
                .chars()
                .map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c })
                .collect::<String>()
                .trim_start_matches('.')
                .to_string();
            let safe = if safe.is_empty() { "anhang".to_string() } else { safe };
            let dlg = gtk::FileDialog::builder()
                .title("Anhang speichern")
                .initial_name(safe.as_str())
                .modal(true)
                .build();
            let data = att.data.clone();
            dlg.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        if let Err(e) = std::fs::write(&path, &data) {
                            eprintln!("Speichern fehlgeschlagen: {e}");
                        }
                    }
                }
            });
        });
        b
    }

    // ------------------------------------------------------------------ Aktionen

    fn own_address(&self, acc: usize) -> String {
        self.st.borrow().cfg.accounts.get(acc).map(|a| a.email.clone()).unwrap_or_default()
    }

    pub fn compose_new(self: &Rc<Self>) {
        let acc = self.st.borrow().cur.as_ref().map(|c| c.0).unwrap_or(0);
        if self.st.borrow().cfg.accounts.is_empty() && !self.demo {
            crate::account::open(self, None);
            return;
        }
        crate::compose::open(self, acc, mail::Draft::default(), "Neue E-Mail");
    }

    fn reply(self: &Rc<Self>, all: bool) {
        let Some((acc, folder, full)) = self.selected_full() else { return };
        let mut d = mail::reply_draft(&full, &self.own_address(acc), all, &long_date(full.date));
        d.answers = Some((folder, full.uid));
        crate::compose::open(self, acc, d, if all { "Allen antworten" } else { "Antworten" });
    }

    fn forward(self: &Rc<Self>) {
        let Some((acc, _, full)) = self.selected_full() else { return };
        let d = mail::forward_draft(&full, &long_date(full.date));
        crate::compose::open(self, acc, d, "Weiterleiten");
    }

    fn quick_reply(self: &Rc<Self>) {
        let text = self.quick.text().to_string();
        if text.trim().is_empty() {
            return;
        }
        let Some((acc, folder, full)) = self.selected_full() else { return };
        let mut d = mail::reply_draft(&full, &self.own_address(acc), false, &long_date(full.date));
        d.answers = Some((folder, full.uid));
        let sig = self
            .st
            .borrow()
            .cfg
            .accounts
            .get(acc)
            .map(|a| a.signature.clone())
            .unwrap_or_default();
        d.body = mail::with_signature(text.trim(), &d.body, &sig);
        // gestaltetes Original als HTML mitschicken
        if let Some(q) = d.quote.clone() {
            if let Some((user, _)) = mail::split_at_quote(&d.body, &q) {
                let (doc, inline) = mail::html_with_quote(&crate::html::text_to_html(user.trim_end()), vec![], &q);
                d.html = Some(doc);
                d.inline = inline;
            }
        }
        if self.demo {
            self.quick.set_text("");
            self.flash("Demo-Modus: nicht gesendet");
            return;
        }
        let Some(account) = self.st.borrow().cfg.accounts.get(acc).cloned() else {
            return;
        };
        let Some(pw) = config::get_password(&account) else { return };
        self.quick.set_sensitive(false);
        self.quick_hint.set_text("WIRD GESENDET …");
        let answers = d.answers.clone();
        let (stx, srx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = stx.send_blocking(mail::send(&account, &pw, &d));
        });
        let a = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(res) = srx.recv().await {
                a.quick.set_sensitive(true);
                match res {
                    Ok(raw) => {
                        a.quick.set_text("");
                        a.quick_hint.set_text("GESENDET");
                        a.after_sent(acc, raw, answers.clone());
                    }
                    Err(e) => {
                        a.quick_hint.set_text("FEHLER BEIM SENDEN");
                        a.flash(&e);
                        send_error_dialog(&a.win, &e);
                    }
                }
            }
        });
    }

    /// Nach dem Senden: in „Gesendet“ ablegen, ggf. Original als beantwortet markieren.
    /// Markiert genau die Nachricht, auf die geantwortet wurde – nicht die, die
    /// gerade ausgewählt ist (die kann sich während des Sendens geändert haben).
    pub fn after_sent(self: &Rc<Self>, acc: usize, raw: Vec<u8>, answers: Option<(String, u32)>) {
        self.send_cmd(acc, Cmd::StoreSent(raw));
        if let Some((folder, uid)) = answers {
            self.send_cmd(acc, Cmd::Flag(folder.clone(), uid, "\\Answered", true));
            let is_cur = self.st.borrow().cur.as_ref() == Some(&(acc, folder));
            if is_cur {
                if let Some(m) = self.st.borrow_mut().msgs.iter_mut().find(|m| m.uid == uid) {
                    m.answered = true;
                }
                self.rebuild_list();
            }
        }
        self.flash("Nachricht gesendet");
    }

    fn toggle_flag(self: &Rc<Self>) {
        let Some((acc, folder, s)) = self.selected_summary() else { return };
        let on = !s.flagged;
        if let Some(m) = self.st.borrow_mut().msgs.iter_mut().find(|m| m.uid == s.uid) {
            m.flagged = on;
        }
        if !self.demo {
            self.send_cmd(acc, Cmd::Flag(folder, s.uid, "\\Flagged", on));
        }
        self.update_flag_button(on);
        self.rebuild_list();
    }

    /// Rechtsklick-Menü für einen Ordner (bzw. die Kontozeile bei `folder == None`).
    fn add_folder_menu(self: &Rc<Self>, row: &gtk::ListBoxRow, acc: usize, folder: Option<Folder>) {
        let click = gtk::GestureClick::new();
        click.set_button(3);
        let (a, r) = (self.clone(), row.clone());
        click.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            a.show_folder_menu(&r, acc, folder.clone(), x, y);
        });
        row.add_controller(click);
    }

    fn show_folder_menu(self: &Rc<Self>, row: &gtk::ListBoxRow, acc: usize, folder: Option<Folder>, x: f64, y: f64) {
        if self.demo {
            self.flash("Demo-Modus: Ordner lassen sich hier nicht ändern");
            return;
        }
        let pop = gtk::Popover::new();
        pop.set_parent(row);
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for m in [6] {
            bx.set_margin_top(m);
            bx.set_margin_bottom(m);
            bx.set_margin_start(m);
            bx.set_margin_end(m);
        }
        let protected = folder.as_ref().map(|f| f.role != Role::Other).unwrap_or(true);
        let mut entries: Vec<(&str, &str, &str)> = vec![];
        match &folder {
            None => entries.push(("Neuer Ordner", "plus", "new")),
            Some(_) => {
                entries.push(("Neuer Unterordner", "plus", "sub"));
                if !protected {
                    entries.push(("Umbenennen …", "compose", "rename"));
                    entries.push(("Löschen …", "trash", "delete"));
                }
            }
        }
        if let Some(f) = &folder {
            bx.append(&label(&f.label.to_uppercase(), "sec-label"));
        }
        for (text, ic, id) in entries {
            let b = pill(text, Some(ic), &[]);
            b.set_halign(gtk::Align::Fill);
            if let Some(l) = b.child().and_then(|c| c.last_child()).and_downcast::<gtk::Label>() {
                l.set_xalign(0.0);
            }
            let (a, p, f, id) = (self.clone(), pop.clone(), folder.clone(), id.to_string());
            b.connect_clicked(move |_| {
                p.popdown();
                match (id.as_str(), &f) {
                    ("new", _) => a.new_folder_dialog(acc, None),
                    ("sub", Some(f)) => a.new_folder_dialog(acc, Some(f.clone())),
                    ("rename", Some(f)) => a.rename_folder_dialog(acc, f.clone()),
                    ("delete", Some(f)) => a.delete_folder_dialog(acc, f.clone()),
                    _ => {}
                }
            });
            bx.append(&b);
        }
        if protected && folder.is_some() {
            bx.append(&label("Standardordner können nicht umbenannt oder gelöscht werden.", "hint"));
        }
        pop.set_child(Some(&bx));
        pop.connect_closed(|p| p.unparent());
        pop.popup();
    }

    /// Kleines Fenster mit Eingabefeld für einen Ordnernamen.
    fn ask_name(self: &Rc<Self>, title: &str, hint: &str, initial: &str, ok_label: &str, on_ok: Box<dyn Fn(String)>) {
        let win = gtk::Window::builder()
            .title(title)
            .modal(true)
            .transient_for(&self.win)
            .default_width(440)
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
        brand.append(&label(title, "brand-title"));
        brand.append(&label("MAIL-1 / ORDNER", "brand-sub"));
        hb.pack_start(&brand);
        win.set_titlebar(Some(&hb));
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 10);
        bx.add_css_class("dots");
        let inner = gtk::Box::new(gtk::Orientation::Vertical, 10);
        inner.set_margin_top(20);
        inner.set_margin_bottom(20);
        inner.set_margin_start(24);
        inner.set_margin_end(24);
        inner.append(&label("NAME", "field-label"));
        let entry = gtk::Entry::new();
        entry.add_css_class("field");
        entry.set_text(initial);
        inner.append(&entry);
        if !hint.is_empty() {
            let h = label(hint, "hint");
            h.set_wrap(true);
            inner.append(&h);
        }
        let err = label("", "error");
        inner.append(&err);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        let cancel = pill("abbrechen", None, &[]);
        let ok = pill(ok_label, None, &["primary"]);
        row.append(&cancel);
        row.append(&ok);
        inner.append(&row);
        bx.append(&inner);
        win.set_child(Some(&bx));
        let on_ok = Rc::new(on_ok);
        let submit = {
            let (win, entry, err, on_ok) = (win.clone(), entry.clone(), err.clone(), on_ok.clone());
            Rc::new(move || match mail::check_folder_name(&entry.text(), "") {
                Ok(n) => {
                    on_ok(n);
                    win.close();
                }
                Err(e) => err.set_text(&e),
            })
        };
        {
            let s = submit.clone();
            ok.connect_clicked(move |_| s());
        }
        {
            let s = submit.clone();
            entry.connect_activate(move |_| s());
        }
        {
            let w = win.clone();
            cancel.connect_clicked(move |_| w.close());
        }
        win.present();
        entry.grab_focus();
    }

    pub fn new_folder_dialog(self: &Rc<Self>, acc: usize, parent: Option<Folder>) {
        let (title, hint) = match &parent {
            Some(p) => ("Neuer Unterordner".to_string(), format!("Wird angelegt in „{}“.", p.label)),
            None => (
                "Neuer Ordner".to_string(),
                "Wird auf oberster Ebene des Kontos angelegt.".to_string(),
            ),
        };
        let a = self.clone();
        let parent_name = parent.map(|p| p.name);
        self.ask_name(
            &title,
            &hint,
            "",
            "anlegen",
            Box::new(move |name| {
                a.send_cmd(acc, Cmd::CreateFolder(parent_name.clone(), name));
            }),
        );
    }

    fn rename_folder_dialog(self: &Rc<Self>, acc: usize, f: Folder) {
        let a = self.clone();
        let from = f.name.clone();
        self.ask_name(
            "Ordner umbenennen",
            "",
            &f.label,
            "umbenennen",
            Box::new(move |name| {
                a.send_cmd(acc, Cmd::RenameFolder(from.clone(), name));
            }),
        );
    }

    fn delete_folder_dialog(self: &Rc<Self>, acc: usize, f: Folder) {
        let msgs = if f.total == 1 {
            "1 Nachricht".to_string()
        } else {
            format!("{} Nachrichten", f.total)
        };
        let dlg = gtk::AlertDialog::builder()
            .modal(true)
            .message(format!("Ordner „{}“ löschen?", f.label))
            .detail(format!(
                "Der Ordner und alle darin enthaltenen E-Mails ({msgs}) werden auf dem Server endgültig gelöscht. Das lässt sich nicht rückgängig machen."
            ))
            .buttons(["Abbrechen", "Ordner löschen"])
            .cancel_button(0)
            .default_button(0)
            .build();
        let a = self.clone();
        dlg.choose(Some(&self.win), None::<&gio::Cancellable>, move |res| {
            if matches!(res, Ok(1)) {
                a.send_cmd(acc, Cmd::DeleteFolder(f.name.clone()));
            }
        });
    }

    /// Zielordner für das Ablegen gezogener Nachrichten.
    fn add_folder_drop(self: &Rc<Self>, row: &gtk::ListBoxRow, acc: usize, folder: &str) {
        let drop = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
        let (a, folder) = (self.clone(), folder.to_string());
        drop.connect_drop(move |_, value, _, _| {
            let uid = value
                .get::<String>()
                .ok()
                .and_then(|s| s.strip_prefix("mail1-uid:").and_then(|x| x.parse::<u32>().ok()));
            match uid {
                Some(uid) => {
                    a.move_to_folder(uid, acc, &folder);
                    true
                }
                None => false,
            }
        });
        let r = row.clone();
        drop.connect_enter(move |_, _, _| {
            r.add_css_class("drop-hover");
            gtk::gdk::DragAction::MOVE
        });
        let r = row.clone();
        drop.connect_leave(move |_| r.remove_css_class("drop-hover"));
        row.add_controller(drop);
    }

    /// Verschiebt die Nachricht `uid` des geöffneten Ordners nach `dest` (gleiches Konto).
    pub fn move_to_folder(self: &Rc<Self>, uid: u32, acc: usize, dest: &str) {
        let Some((cur_acc, folder)) = self.st.borrow().cur.clone() else {
            return;
        };
        if acc != cur_acc {
            self.flash("Verschieben zwischen verschiedenen Konten ist nicht möglich");
            return;
        }
        if folder == dest {
            return;
        }
        let label = self
            .st
            .borrow()
            .folders
            .get(acc)
            .and_then(|fs| fs.iter().find(|f| f.name == dest).map(|f| f.label.clone()))
            .unwrap_or_else(|| dest.to_string());
        if !self.demo {
            self.send_cmd(acc, Cmd::Move(folder, uid, dest.to_string()));
        }
        self.remove_uid_locally(uid);
        self.flash(&format!("Verschoben nach „{label}“"));
        if !self.demo {
            self.send_cmd(acc, Cmd::Sync);
        }
    }

    /// Liste der Ordner des Kontos zum Verschieben der ausgewählten Nachricht.
    fn show_move_menu(self: &Rc<Self>, anchor: &gtk::Button) {
        let Some((acc, cur, s)) = self.selected_summary() else {
            self.flash("Bitte zuerst eine Nachricht auswählen");
            return;
        };
        let folders: Vec<Folder> = self.st.borrow().folders.get(acc).cloned().unwrap_or_default();
        let pop = gtk::Popover::new();
        pop.set_parent(anchor);
        pop.set_has_arrow(false);
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
        bx.set_margin_top(6);
        bx.set_margin_bottom(6);
        bx.set_margin_start(6);
        bx.set_margin_end(6);
        bx.append(&label(&"verschieben nach".to_uppercase(), "sec-label"));
        for f in folders.iter().filter(|f| f.name != cur) {
            let b = pill(&f.label, Some(folder_icon(f.role)), &[]);
            b.set_halign(gtk::Align::Fill);
            if let Some(l) = b.child().and_then(|c| c.last_child()).and_downcast::<gtk::Label>() {
                l.set_xalign(0.0);
            }
            if f.depth > 0 {
                b.set_margin_start(14 * f.depth as i32);
            }
            let (a, p, dest, uid) = (self.clone(), pop.clone(), f.name.clone(), s.uid);
            b.connect_clicked(move |_| {
                p.popdown();
                a.move_to_folder(uid, acc, &dest);
            });
            bx.append(&b);
        }
        let sc = gtk::ScrolledWindow::new();
        sc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        sc.set_propagate_natural_height(true);
        sc.set_max_content_height(520);
        sc.set_child(Some(&bx));
        pop.set_child(Some(&sc));
        pop.connect_closed(|p| p.unparent());
        pop.popup();
    }

    /// Entfernt eine Nachricht aus der Liste (nach Verschieben/Löschen) und wählt die nächste.
    fn remove_uid_locally(self: &Rc<Self>, uid: u32) {
        let was_selected = self.st.borrow().sel == Some(uid);
        if !was_selected {
            self.st.borrow_mut().msgs.retain(|m| m.uid != uid);
            self.rebuild_list();
            self.update_display();
            return;
        }
        self.remove_selected_locally();
    }

    fn remove_selected_locally(self: &Rc<Self>) {
        let idx = self.list.selected_row().map(|r| r.index()).unwrap_or(0);
        {
            let mut st = self.st.borrow_mut();
            if let Some(uid) = st.sel.take() {
                st.msgs.retain(|m| m.uid != uid);
            }
        }
        self.rebuild_list();
        let n = self.st.borrow().list_rows.len() as i32;
        if n > 0 {
            self.select_index(idx.min(n - 1));
        } else {
            self.show_reader_empty();
        }
        self.update_display();
    }

    fn move_current(self: &Rc<Self>, role: Role) {
        let Some((acc, folder, s)) = self.selected_summary() else { return };
        if self.current_folder().map(|f| f.role) == Some(role) {
            return;
        }
        if !self.demo {
            self.send_cmd(acc, Cmd::MoveRole(folder, s.uid, role));
        }
        self.remove_selected_locally();
        self.flash(match role {
            Role::Archive => "Archiviert",
            Role::Junk => "Als Werbung verschoben",
            _ => "Verschoben",
        });
        if !self.demo {
            self.send_cmd(acc, Cmd::Sync);
        }
    }

    fn delete_current(self: &Rc<Self>) {
        let Some((acc, folder, s)) = self.selected_summary() else { return };
        // Im Papierkorb wird endgültig gelöscht → vorher fragen
        if self.current_folder().map(|f| f.role) == Some(Role::Trash) {
            let dlg = gtk::AlertDialog::builder()
                .modal(true)
                .message("Endgültig löschen?")
                .detail(format!(
                    "„{}“ wird aus dem Papierkorb entfernt und kann nicht wiederhergestellt werden.",
                    s.subject
                ))
                .buttons(["Abbrechen", "Endgültig löschen"])
                .cancel_button(0)
                .default_button(0)
                .build();
            let a = self.clone();
            dlg.choose(Some(&self.win), None::<&gio::Cancellable>, move |res| {
                if matches!(res, Ok(1)) && a.selected_summary().map(|x| x.2.uid) == Some(s.uid) {
                    a.delete_now(acc, folder, s.uid);
                }
            });
            return;
        }
        self.delete_now(acc, folder, s.uid);
    }

    fn delete_now(self: &Rc<Self>, acc: usize, folder: String, uid: u32) {
        if !self.demo {
            self.send_cmd(acc, Cmd::Delete(folder, uid));
            self.send_cmd(acc, Cmd::Sync);
        }
        self.remove_selected_locally();
        self.flash("Gelöscht");
    }

    fn show_menu(self: &Rc<Self>, anchor: &gtk::Button) {
        let pop = gtk::Popover::new();
        pop.set_parent(anchor);
        pop.set_has_arrow(false);
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
        bx.set_margin_top(6);
        bx.set_margin_bottom(6);
        bx.set_margin_start(6);
        bx.set_margin_end(6);
        let entries: [(&str, &str); 7] = [
            ("Neue E-Mail   Strg+N", "compose"),
            ("Konto hinzufügen", "add"),
            ("Konto bearbeiten", "edit"),
            ("Vollbild   F11", "fullscreen"),
            ("Externe Bilder: umschalten", "remote"),
            ("Über MAIL-1", "about"),
            ("Beenden   Strg+Q", "quit"),
        ];
        for (text, id) in entries {
            let b = pill(text, None, &[]);
            b.set_halign(gtk::Align::Fill);
            if let Some(l) = b.child().and_then(|c| c.last_child()).and_downcast::<gtk::Label>() {
                l.set_xalign(0.0);
            }
            let a = self.clone();
            let p = pop.clone();
            let id = id.to_string();
            b.connect_clicked(move |_| {
                p.popdown();
                match id.as_str() {
                    "compose" => a.compose_new(),
                    "add" => crate::account::open(&a, None),
                    "edit" => {
                        let idx = a.st.borrow().cur.as_ref().map(|c| c.0);
                        let n = a.st.borrow().cfg.accounts.len();
                        crate::account::open(&a, if n > 0 { Some(idx.unwrap_or(0).min(n - 1)) } else { None });
                    }
                    "fullscreen" => a.toggle_fullscreen(),
                    "remote" => {
                        let now = {
                            let mut st = a.st.borrow_mut();
                            st.cfg.load_remote_images = !st.cfg.load_remote_images;
                            let _ = config::save(&st.cfg);
                            st.cfg.load_remote_images
                        };
                        a.flash(if now {
                            "Externe Bilder: immer laden"
                        } else {
                            "Externe Bilder: blockiert (Datenschutz)"
                        });
                        let sel = a.st.borrow().sel;
                        if let Some(uid) = sel {
                            a.render_reader(uid);
                        }
                    }
                    "about" => a.about(),
                    _ => a.gapp.quit(),
                }
            });
            bx.append(&b);
        }
        pop.set_child(Some(&bx));
        pop.connect_closed(|p| p.unparent());
        pop.popup();
    }

    pub fn toggle_fullscreen(&self) {
        if self.win.is_fullscreen() {
            self.win.unfullscreen();
        } else {
            self.win.fullscreen();
        }
    }

    fn about(&self) {
        let dlg = gtk::AboutDialog::builder()
            .program_name(APP_NAME)
            .version(env!("CARGO_PKG_VERSION"))
            .comments("E-Mail-Programm im thisismade-Design.\nRust · GTK4 · IMAP · SMTP")
            .license_type(gtk::License::Bsd3)
            .website("https://github.com/zc7ryr6ms4-eng/thisismade-MAIL-1")
            .logo_icon_name(APP_ID)
            .transient_for(&self.win)
            .modal(true)
            .build();
        dlg.present();
    }

    pub fn install_actions(self: &Rc<Self>) {
        let add = |name: &str, accels: &[&str], f: Box<dyn Fn()>| {
            let act = gio::SimpleAction::new(name, None);
            act.connect_activate(move |_, _| f());
            self.gapp.add_action(&act);
            self.gapp.set_accels_for_action(&format!("app.{name}"), accels);
        };
        let a = self.clone();
        add("compose", &["<Primary>n"], Box::new(move || a.compose_new()));
        let a = self.clone();
        add("reply", &["<Primary>r"], Box::new(move || a.reply(false)));
        let a = self.clone();
        add("replyall", &["<Primary><Shift>r"], Box::new(move || a.reply(true)));
        let a = self.clone();
        add("forward", &["<Primary><Shift>f"], Box::new(move || a.forward()));
        let a = self.clone();
        add("refresh", &["<Primary><Shift>n", "F5"], Box::new(move || a.refresh()));
        let a = self.clone();
        add("flag", &["<Primary><Shift>l"], Box::new(move || a.toggle_flag()));
        let a = self.clone();
        add("archive", &["<Primary><Shift>a"], Box::new(move || a.move_current(Role::Archive)));
        let a = self.clone();
        add(
            "search",
            &["<Primary>f"],
            Box::new(move || {
                a.search.grab_focus();
            }),
        );
        let a = self.clone();
        add(
            "fullscreen",
            &["F11", "<Primary><Control>f"],
            Box::new(move || a.toggle_fullscreen()),
        );
        let a = self.clone();
        add("quit", &["<Primary>q"], Box::new(move || a.gapp.quit()));
    }

    pub fn shutdown(&self) {
        let mut st = self.st.borrow_mut();
        for w in st.workers.drain(..).flatten() {
            w.stop();
        }
    }

    /// Bildschirmfoto des Fensters als PNG (für CI und Doku).
    pub fn screenshot(&self, path: &str) -> bool {
        let (w, h) = (self.win.width(), self.win.height());
        if w <= 0 || h <= 0 {
            eprintln!("Screenshot: Fenstergröße {w}x{h}");
            return false;
        }
        let paintable = gtk::WidgetPaintable::new(Some(&self.win));
        let snap = gtk::Snapshot::new();
        paintable.snapshot(&snap, w as f64, h as f64);
        let Some(node) = snap.to_node() else {
            eprintln!("Screenshot: kein Inhalt");
            return false;
        };
        let Some(renderer) = self.win.renderer() else {
            eprintln!("Screenshot: kein Renderer");
            return false;
        };
        let tex = renderer.render_texture(node, None);
        match tex.save_to_png(path) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("Screenshot: Speichern fehlgeschlagen – {e}");
                false
            }
        }
    }

    // ------------------------------------------------------------------ für die Demo

    pub fn demo_set(self: &Rc<Self>, cfg: Config, folders: Vec<Vec<Folder>>) {
        {
            let mut st = self.st.borrow_mut();
            let n = cfg.accounts.len();
            st.cfg = cfg;
            st.folders = folders;
            st.online = vec![true; n];
            st.busy = vec![false; n];
            st.workers = (0..n).map(|_| None).collect();
        }
        self.flash("3 konten · imap · letzter abruf 18:59");
    }

    pub fn demo_list(self: &Rc<Self>, items: Vec<Summary>, bodies: Vec<(String, Full)>) {
        {
            let mut st = self.st.borrow_mut();
            let acc = st.cur.as_ref().map(|c| c.0).unwrap_or(0);
            for (f, b) in bodies {
                st.bodies.insert((acc, f, b.uid), b);
            }
            st.msgs = items;
            st.loading = false;
        }
        self.rebuild_list();
        self.update_display();
        self.select_index(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(
            linkify("a <b> https://x.de/a?b=1&c=2."),
            "a &lt;b&gt; <a href=\"https://x.de/a?b=1&amp;c=2\">https://x.de/a?b=1&amp;c=2</a>."
        );
        assert_eq!(initials("Lena Hartmann"), "LH");
        assert_eq!(initials("info@shop.de"), "IS");
        assert_eq!(human_size(2_400_000), "2,3 MB");
    }
}
