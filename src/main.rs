//! thisismade MAIL-1 – E-Mail-Programm für Ubuntu/GNOME (und macOS) in Rust.
//!
//! Aufbau wie Apple Mail, gestaltet wie die Gerätefront des thisismade CDP-2.
//!
//! Aufruf:
//!   thisismade-mail-1            normal starten
//!   thisismade-mail-1 --demo     mit Beispieldaten starten (ohne Konto)
//!
//! Für Tests (CI):
//!   MAIL1_SCREENSHOT=datei.png   Fenster nach dem Start als PNG speichern, dann beenden
//!   MAIL1_SELFTEST_IMAP=host:port:user:pass   IMAP-Selbsttest gegen echten Server

mod account;
mod compose;
mod config;
mod demo;
mod display;
mod html;
mod htmlview;
mod icons;
mod mail;
mod style;
mod ui;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use ui::{App, APP_ID, APP_NAME};

/// Im macOS-App-Bundle liegen GTK-Daten unter Contents/Resources.
fn bundle_resources() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent()?.parent()?;
    let res = contents.join("Resources");
    if res.join("share").is_dir() {
        Some(res)
    } else {
        None
    }
}

fn setup_bundle_env() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let Some(res) = bundle_resources() else { return };
    let share = res.join("share");
    std::env::set_var("XDG_DATA_DIRS", &share);
    std::env::set_var("GSETTINGS_SCHEMA_DIR", share.join("glib-2.0").join("schemas"));
    std::env::set_var("GTK_DATA_PREFIX", &res);
    let loaders = res.join("lib/gdk-pixbuf-2.0/2.10.0/loaders.cache");
    if loaders.exists() {
        std::env::set_var("GDK_PIXBUF_MODULE_FILE", loaders);
    }
}

fn main() -> std::process::ExitCode {
    if let Ok(spec) = std::env::var("MAIL1_SELFTEST_IMAP") {
        return match mail::selftest_imap(&spec) {
            Ok(info) => {
                println!("SELFTEST IMAP OK {info}");
                std::process::ExitCode::SUCCESS
            }
            Err(e) => {
                println!("SELFTEST IMAP FAILED {e}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    setup_bundle_env();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{APP_NAME}\n\n  thisismade-mail-1          starten\n  thisismade-mail-1 --demo   mit Beispieldaten starten\n  thisismade-mail-1 --version");
        return std::process::ExitCode::SUCCESS;
    }
    let demo = args.iter().any(|a| a == "--demo") || std::env::var("MAIL1_DEMO").is_ok();
    let screenshot = std::env::var("MAIL1_SCREENSHOT").ok();

    glib::set_application_name(APP_NAME);
    glib::set_prgname(Some("thisismade-mail-1"));
    let gapp = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(if demo || screenshot.is_some() {
            gio::ApplicationFlags::NON_UNIQUE
        } else {
            gio::ApplicationFlags::empty()
        })
        .build();

    let app_cell: Rc<RefCell<Option<Rc<App>>>> = Rc::new(RefCell::new(None));
    let exit_code = Rc::new(Cell::new(0u8));

    gapp.connect_startup(|_| {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(style::CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            let theme = gtk::IconTheme::for_display(&display);
            if let Some(res) = bundle_resources() {
                theme.add_search_path(res.join("share").join("icons"));
            }
            theme.add_search_path(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join("icons"));
        }
        gtk::Window::set_default_icon_name(APP_ID);
    });

    {
        let app_cell = app_cell.clone();
        let exit_code = exit_code.clone();
        gapp.connect_activate(move |g| {
            if let Some(app) = app_cell.borrow().as_ref() {
                app.win.present();
                return;
            }
            let app = App::new(g, demo || screenshot.is_some());
            app.install_actions();
            if screenshot.is_some() {
                // feste Größe für reproduzierbare Bilder
                app.win.set_default_size(1600, 1000);
            } else {
                app.win.maximize();
            }
            app.win.present();
            app.start();
            if let Some(path) = screenshot.clone() {
                let a = app.clone();
                let exit_code = exit_code.clone();
                let g = g.clone();
                // bis zu 6 Versuche (WebKit braucht beim ersten Start manchmal länger)
                let tries = Rc::new(Cell::new(0u32));
                glib::timeout_add_local(std::time::Duration::from_millis(5000), move || {
                    tries.set(tries.get() + 1);
                    let ok = a.screenshot(&path);
                    if !ok && tries.get() < 6 {
                        return glib::ControlFlow::Continue;
                    }
                    println!("SCREENSHOT {} {path}", if ok { "OK" } else { "FAILED" });
                    exit_code.set(if ok { 0 } else { 1 });
                    g.quit();
                    glib::ControlFlow::Break
                });
            }
            *app_cell.borrow_mut() = Some(app);
        });
    }
    {
        let app_cell = app_cell.clone();
        gapp.connect_shutdown(move |_| {
            if let Some(app) = app_cell.borrow().as_ref() {
                app.shutdown();
            }
        });
    }

    // GTK soll unsere eigenen Argumente (--demo) nicht als Dateien deuten
    let rc = gapp.run_with_args::<&str>(&[]);
    if rc != glib::ExitCode::SUCCESS {
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::from(exit_code.get())
}
