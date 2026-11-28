//! HTML-Ansicht für Mails. Linux: WebKitGTK 6 (ohne JavaScript, Links öffnen im
//! Browser, Netzabrufe per CSP gesperrt). Andere Systeme: keine eingebettete
//! Ansicht – dort zeigt MAIL-1 Text + Bilder und bietet „im Browser öffnen“.

use gtk::prelude::*;

pub struct HtmlView {
    pub widget: gtk::Widget,
    #[cfg(target_os = "linux")]
    view: webkit6::WebView,
}

impl HtmlView {
    #[cfg(target_os = "linux")]
    #[allow(deprecated)]
    pub fn new() -> Option<HtmlView> {
        use webkit6::prelude::*;
        // flüchtige Sitzung: keine Cookies/Caches über Mails und Neustarts hinweg
        let session = webkit6::NetworkSession::new_ephemeral();
        let view = webkit6::WebView::builder().network_session(&session).build();
        if let Some(s) = WebViewExt::settings(&view) {
            s.set_enable_javascript(false);
            s.set_enable_javascript_markup(false);
            s.set_auto_load_images(true);
            s.set_enable_developer_extras(false);
            s.set_enable_page_cache(false);
            s.set_allow_file_access_from_file_urls(false);
            s.set_allow_universal_access_from_file_urls(false);
            s.set_enable_html5_local_storage(false);
            s.set_enable_html5_database(false);
            s.set_enable_hyperlink_auditing(false);
            s.set_enable_dns_prefetching(false);
            s.set_media_playback_requires_user_gesture(true);
        }
        view.set_background_color(&gtk::gdk::RGBA::new(0.984, 0.984, 0.98, 1.0));
        view.set_hexpand(true);
        view.set_vexpand(true);
        // Navigation: nur das eigene Dokument (und Sprungmarken darin) laden.
        // Links öffnen im Standardbrowser – aber nur bei echtem Klick, nie durch
        // automatische Weiterleitungen (meta refresh) aus der Mail.
        view.connect_decide_policy(|v, decision, kind| {
            if kind != webkit6::PolicyDecisionType::NavigationAction && kind != webkit6::PolicyDecisionType::NewWindowAction {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else {
                return false;
            };
            let Some(mut action) = nav.navigation_action() else {
                decision.ignore();
                return true;
            };
            let uri = action.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            if kind == webkit6::PolicyDecisionType::NavigationAction && (uri == "about:blank" || uri.starts_with("about:blank#")) {
                return false;
            }
            decision.ignore();
            let clicked = action.navigation_type() == webkit6::NavigationType::LinkClicked && action.is_user_gesture();
            if clicked && (uri.starts_with("http://") || uri.starts_with("https://") || uri.starts_with("mailto:")) {
                let win = v.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&uri).launch(win.as_ref(), None::<&gtk::gio::Cancellable>, |_| {});
            }
            true
        });
        Some(HtmlView {
            widget: view.clone().upcast(),
            view,
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn new() -> Option<HtmlView> {
        None
    }

    #[cfg(target_os = "linux")]
    pub fn load(&self, doc: &str) {
        use webkit6::prelude::*;
        self.view.load_html(doc, Some("about:blank"));
    }

    #[cfg(not(target_os = "linux"))]
    pub fn load(&self, _doc: &str) {}
}

/// Schreibt das (abgesicherte) Dokument in eine private Datei und öffnet es im
/// Standardbrowser – auf macOS der Weg zur gestalteten Ansicht. Die Datei liegt im
/// benutzereigenen Temp-Ordner unter einem zufälligen, neu angelegten Namen.
pub fn open_in_browser(win: &impl IsA<gtk::Window>, doc: &str, uid: u32) {
    use std::io::Write;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = if cfg!(target_os = "macos") {
        gtk::glib::tmp_dir() // auf macOS pro Benutzer ($TMPDIR, nur für dich lesbar)
    } else {
        gtk::glib::user_cache_dir()
    };
    let dir = base.join(format!("thisismade-mail-1-{}-{nonce:x}", std::process::id()));
    // create_dir (nicht create_dir_all): scheitert, wenn es den Ordner schon gibt
    if std::fs::create_dir(&dir).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).is_err() {
            return;
        }
    }
    let path = dir.join(format!("mail-{uid}.html"));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true); // folgt keinem vorhandenen Link
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let Ok(mut f) = opts.open(&path) else { return };
    if f.write_all(doc.as_bytes()).is_err() {
        return;
    }
    drop(f);
    let file = gtk::gio::File::for_path(&path);
    gtk::FileLauncher::new(Some(&file)).launch(Some(win), None::<&gtk::gio::Cancellable>, |_| {});
}
