//! Strich-Icons, mit Cairo gezeichnet (keine Icon-Themes nötig – wichtig für macOS).
//! Die Farbe folgt der CSS-Textfarbe des Widgets.
//!
//! Mini-Pfadsprache auf einem 24×24-Raster: `M x y`, `L x y`, `C x1 y1 x2 y2 x y`,
//! `Z`, `O cx cy r` (Kreis), `R x y w h` (Rechteck mit runden Ecken),
//! `F` = folgende Formen füllen statt nur zeichnen.

use gtk::prelude::*;

pub fn path(name: &str) -> &'static str {
    match name {
        "compose" => "M4 20 L8 20 L19 9 L15 5 L4 16 Z M13.5 6.5 L17.5 10.5",
        "refresh" => "M20 12 C20 16.4 16.4 20 12 20 C7.6 20 4 16.4 4 12 C4 7.6 7.6 4 12 4 C14.3 4 16.3 4.9 17.7 6.4 M20 4 L20 8.5 L15.5 8.5",
        "archive" => "R3 4 18 5 M5 9 L5 19 L19 19 L19 9 M10 13 L14 13",
        "trash" => "M4 7 L20 7 M9 7 L9 4 L15 4 L15 7 M6 7 L7 20 L17 20 L18 7",
        "junk" => "R3 5 18 14 M6 8 L18 16 M18 8 L6 16",
        "reply" => "M10 6 L4 12 L10 18 M4 12 L15 12 C18 12 20 14 20 17 L20 18",
        "replyall" => "M11 6 L5 12 L11 18 M7 6 L1 12 L7 18 M5 12 L15 12 C18 12 20 14 20 17 L20 18",
        "forward" => "M14 6 L20 12 L14 18 M20 12 L9 12 C6 12 4 14 4 17 L4 18",
        "flag" => "M5 21 L5 4 L17 4 L15 8 L17 12 L5 12",
        "flagfill" => "M5 21 L5 4 F M5 4 L17 4 L15 8 L17 12 L5 12 Z",
        "search" => "O11 11 6 M16 16 L20.5 20.5",
        "sidebar" => "R3 4 18 16 M9 4 L9 20",
        "inbox" => "M3 13 L8 13 L9.5 16 L14.5 16 L16 13 L21 13 M3 13 L6 5 L18 5 L21 13 L21 19 L3 19 Z",
        "star" => "M12 3 L14.6 8.5 L20.6 9.3 L16.2 13.4 L17.3 19.4 L12 16.5 L6.7 19.4 L7.8 13.4 L3.4 9.3 L9.4 8.5 Z",
        "drafts" => "M6 3 L15 3 L18 6 L18 21 L6 21 Z M9 11 L15 11 M9 15 L13 15",
        "sent" => "M3 11 L21 3 L14 21 L11 14 Z",
        "folder" => "M3 6 L10 6 L12 8 L21 8 L21 19 L3 19 Z",
        "clock" => "O12 12 8 M12 7 L12 12 L15 14",
        "clip" => "M20 11 L12 19 C10 21 6.5 21 5 19 C3 17 3 14 5 12 L13 4 C14.5 2.5 16.5 2.5 18 4 C19.5 5.5 19.5 7.5 18 9 L10 17 C9.3 17.7 8.3 17.7 7.6 17 C6.9 16.3 6.9 15.3 7.6 14.6 L15 7.2",
        "filter" => "M4 6 L20 6 L14 13 L14 19 L10 17 L10 13 Z",
        "prev" => "M15 6 L9 12 L15 18",
        "next" => "M9 6 L15 12 L9 18",
        "menu" => "M4 7 L20 7 M4 12 L20 12 M4 17 L20 17",
        "plus" => "M12 5 L12 19 M5 12 L19 12",
        "gear" => "O12 12 3 M12 3 L12 5.5 M12 18.5 L12 21 M3 12 L5.5 12 M18.5 12 L21 12 M5.6 5.6 L7.4 7.4 M16.6 16.6 L18.4 18.4 M5.6 18.4 L7.4 16.6 M16.6 7.4 L18.4 5.6",
        "send" => "M3 11 L21 3 L14 21 L11 14 Z M11 14 L21 3",
        "close" => "M6 6 L18 18 M18 6 L6 18",
        "mail" => "R3 5 18 14 M3.5 6 L12 13 L20.5 6",
        "image" => "R3 5 18 14 O8.5 10 1.5 M21 16 L15 11 L5 19",
        "download" => "M12 4 L12 15 M7 10 L12 15 L17 10 M5 19 L19 19",
        _ => "O12 12 6",
    }
}

fn num(it: &mut std::iter::Peekable<std::str::SplitWhitespace>) -> f64 {
    it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

/// Zeichnet ein Icon in ein Quadrat der Kantenlänge `size` (Ursprung oben links).
pub fn draw(cr: &gtk::cairo::Context, name: &str, size: f64, rgba: (f64, f64, f64, f64), width: f64) {
    let s = size / 24.0;
    cr.save().ok();
    cr.scale(s, s);
    cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
    // Strichstärke in Bildschirmpixeln, unabhängig von der Icon-Größe
    cr.set_line_width(width / s.max(0.01));
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    // Token-Strom: Buchstaben dürfen direkt vor Zahlen stehen („M4“) → auftrennen
    let mut spaced = String::new();
    for ch in path(name).chars() {
        if ch.is_ascii_alphabetic() {
            spaced.push(' ');
            spaced.push(ch);
            spaced.push(' ');
        } else {
            spaced.push(ch);
        }
    }
    let mut fill = false;
    let mut it = spaced.split_whitespace().peekable();
    let finish = |cr: &gtk::cairo::Context, fill: bool| {
        if fill {
            let _ = cr.fill();
        } else {
            let _ = cr.stroke();
        }
    };
    while let Some(tok) = it.next() {
        match tok {
            "M" => {
                let (x, y) = (num(&mut it), num(&mut it));
                cr.move_to(x, y);
            }
            "L" => {
                let (x, y) = (num(&mut it), num(&mut it));
                cr.line_to(x, y);
            }
            "C" => {
                let v: Vec<f64> = (0..6).map(|_| num(&mut it)).collect();
                cr.curve_to(v[0], v[1], v[2], v[3], v[4], v[5]);
            }
            "Z" => cr.close_path(),
            "O" => {
                let (x, y, r) = (num(&mut it), num(&mut it), num(&mut it));
                cr.new_sub_path();
                cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
            }
            "R" => {
                let (x, y, w, h) = (num(&mut it), num(&mut it), num(&mut it), num(&mut it));
                rounded(cr, x, y, w, h, 2.0);
            }
            "F" => {
                finish(cr, fill);
                fill = true;
            }
            _ => {}
        }
    }
    finish(cr, fill);
    cr.restore().ok();
}

pub fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// Icon-Widget; die Farbe kommt aus dem CSS (`color`).
pub fn icon(name: &str, size: i32) -> gtk::DrawingArea {
    let da = gtk::DrawingArea::new();
    da.set_content_width(size);
    da.set_content_height(size);
    da.set_valign(gtk::Align::Center);
    da.add_css_class("icon");
    let name = name.to_string();
    da.set_draw_func(move |area, cr, w, h| {
        let c = area.color();
        let sz = w.min(h) as f64;
        draw(
            cr,
            &name,
            sz,
            (c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64),
            1.7,
        );
    });
    da
}
