//! Das rote LED-Display (wie beim thisismade CDP-2): ungelesen / gesamt in
//! 7-Segment-Ziffern, Statusanzeigen, Laufschrift und Pegelanzeige.

use crate::icons::rounded;
use gtk::cairo::Context;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const SEG_ON: (f64, f64, f64) = (1.0, 0.133, 0.078);
const SEG_OFF: (f64, f64, f64) = (0.20, 0.04, 0.035);
const AMBER: (f64, f64, f64) = (1.0, 0.63, 0.14);

#[derive(Default, Clone)]
pub struct DisplayState {
    pub unread: u32,
    pub total: u32,
    pub online: bool,
    pub busy: bool,
    pub offline: bool,
    pub ticker: String,
    pub phase: u32,
}

fn rgb(cr: &Context, c: (f64, f64, f64)) {
    cr.set_source_rgb(c.0, c.1, c.2);
}

fn digit(cr: &Context, x: f64, y: f64, w: f64, h: f64, d: Option<u32>) {
    let on: &str = match d {
        Some(0) => "abcdef",
        Some(1) => "bc",
        Some(2) => "abged",
        Some(3) => "abgcd",
        Some(4) => "fgbc",
        Some(5) => "afgcd",
        Some(6) => "afgedc",
        Some(7) => "abc",
        Some(8) => "abcdefg",
        Some(9) => "abcfgd",
        _ => "g",
    };
    let segs: [(char, f64, f64, f64, f64); 7] = [
        ('a', 3.0, 0.0, w - 3.0, 0.0),
        ('b', w, 2.0, w, h / 2.0 - 2.0),
        ('c', w, h / 2.0 + 2.0, w, h - 2.0),
        ('d', 3.0, h, w - 3.0, h),
        ('e', 0.0, h / 2.0 + 2.0, 0.0, h - 2.0),
        ('f', 0.0, 2.0, 0.0, h / 2.0 - 2.0),
        ('g', 3.0, h / 2.0, w - 3.0, h / 2.0),
    ];
    cr.save().ok();
    cr.translate(x, y);
    // leichte Schrägstellung wie bei echten Segmentanzeigen
    let m = gtk::cairo::Matrix::new(1.0, 0.0, -0.1, 1.0, h * 0.1, 0.0);
    cr.transform(m);
    cr.set_line_width(3.2);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    for (k, x1, y1, x2, y2) in segs {
        rgb(cr, if on.contains(k) { SEG_ON } else { SEG_OFF });
        cr.move_to(x1, y1);
        cr.line_to(x2, y2);
        let _ = cr.stroke();
    }
    cr.restore().ok();
}

fn number(cr: &Context, x: f64, y: f64, n: u32) {
    let n = n.min(999);
    let s = format!("{n:03}");
    for (i, ch) in s.chars().enumerate() {
        digit(cr, x + i as f64 * 24.0, y, 17.0, 32.0, ch.to_digit(10));
    }
}

fn text(cr: &Context, s: &str, x: f64, y: f64, size: f64, c: (f64, f64, f64)) {
    let face = if cfg!(target_os = "macos") { "Menlo" } else { "DejaVu Sans Mono" };
    cr.select_font_face(face, gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
    cr.set_font_size(size);
    rgb(cr, c);
    cr.move_to(x, y);
    let _ = cr.show_text(s);
}

pub fn draw(cr: &Context, w: f64, h: f64, st: &DisplayState) {
    rounded(cr, 0.5, 0.5, w - 1.0, h - 1.0, 8.0);
    cr.set_source_rgb(0.051, 0.043, 0.043);
    let _ = cr.fill_preserve();
    cr.set_source_rgb(0.17, 0.17, 0.17);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    text(cr, "UNREAD", 14.0, 22.0, 9.5, SEG_ON);
    text(cr, "TOTAL", 104.0, 22.0, 9.5, SEG_ON);
    number(cr, 16.0, 30.0, st.unread);
    number(cr, 106.0, 30.0, st.total);

    let rx = w - 56.0;
    text(
        cr,
        "SYNC",
        rx,
        22.0,
        9.5,
        if st.busy && st.phase % 2 == 0 || st.online && !st.busy {
            SEG_ON
        } else {
            SEG_OFF
        },
    );
    text(cr, "ONLINE", rx, 36.0, 9.5, if st.online { SEG_ON } else { SEG_OFF });
    text(cr, "OFFLINE", rx, 50.0, 9.5, if st.offline { SEG_ON } else { SEG_OFF });

    // Laufschrift (gekürzt auf die Breite)
    let max_chars = ((w - 28.0) / 6.1) as usize;
    let t: String = st.ticker.to_uppercase().chars().take(max_chars).collect();
    text(cr, &t, 14.0, 84.0, 10.0, SEG_ON);

    // Pegel: im Leerlauf nach Anteil ungelesen, beim Abruf als Lauflicht
    text(cr, "IN", 14.0, 101.0, 9.0, SEG_ON);
    let cells = 18;
    let lit = if st.busy {
        (st.phase % (cells as u32 + 1)) as usize
    } else if st.total > 0 {
        (((st.unread as f64 / st.total as f64).sqrt()) * cells as f64).ceil() as usize
    } else {
        0
    };
    for i in 0..cells {
        let x = 32.0 + i as f64 * 11.0;
        if x + 9.0 > w - 12.0 {
            break;
        }
        cr.rectangle(x, 94.0, 9.0, 6.0);
        let c = if i < lit {
            if i + 1 == lit && lit > 1 {
                AMBER
            } else {
                SEG_ON
            }
        } else {
            SEG_OFF
        };
        rgb(cr, c);
        let _ = cr.fill();
    }
}

pub fn widget(state: Rc<RefCell<DisplayState>>) -> gtk::DrawingArea {
    let da = gtk::DrawingArea::new();
    da.set_content_width(272);
    da.set_content_height(114);
    da.set_hexpand(true);
    da.add_css_class("led-display");
    da.set_draw_func(move |_, cr, w, h| draw(cr, w as f64, h as f64, &state.borrow()));
    da
}
