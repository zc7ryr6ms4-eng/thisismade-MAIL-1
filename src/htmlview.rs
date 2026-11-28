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
    pub fn new() -> Option<HtmlView> {
        use webkit6::prelude::*;
        let view = webkit6::WebView::new();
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
            s.set_media_playback_requires_user_gesture(true);
        }
        view.set_background_color(&gtk::gdk::RGBA::new(0.984, 0.984, 0.98, 1.0));
        view.set_hexpand(true);
        view.set_vexpand(true);
        // Links nicht in der Mail-Ansicht öffnen, sondern im Standardbrowser
        view.connect_decide_policy(|v, decision, kind| {
            if kind != webkit6::PolicyDecisionType::NavigationAction && kind != webkit6::PolicyDecisionType::NewWindowAction {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else {
                return false;
            };
            let Some(mut action) = nav.navigation_action() else {
                return false;
            };
            let uri = action.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            // das eigene Dokument (load_html) darf laden, alles andere nicht
            if uri.is_empty() || uri == "about:blank" {
                return false;
            }
            decision.ignore();
            if uri.starts_with("http://") || uri.starts_with("https://") || uri.starts_with("mailto:") {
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

/// Schreibt das (abgesicherte) Dokument in eine private Temporärdatei und öffnet
/// es im Standardbrowser – auf macOS der Weg zur gestalteten Ansicht.
pub fn open_in_browser(win: &impl IsA<gtk::Window>, doc: &str, uid: u32) {
    let dir = gtk::glib::tmp_dir().join(format!("thisismade-mail-1-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join(format!("mail-{uid}.html"));
    if std::fs::write(&path, doc).is_err() {
        return;
    }
    let file = gtk::gio::File::for_path(&path);
    gtk::FileLauncher::new(Some(&file)).launch(Some(win), None::<&gtk::gio::Cancellable>, |_| {});
}
