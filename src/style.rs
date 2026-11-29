//! Gestaltung im thisismade-Stil: Hellgrau mit Punktraster, feine Linien,
//! Orange als einzige Akzentfarbe, nummerierte Bereiche.

pub const CSS: &str = r#"
window.mail1, window.mail1-dialog {
  background-color: #f4f4f2;
  color: #1f1f21;
  font-family: Inter, "SF Pro Text", "Helvetica Neue", Cantarell, sans-serif;
}
.dots {
  background-image: radial-gradient(circle, #cccccf 1px, transparent 1.4px);
  background-size: 16px 16px;
  background-position: 4px 4px;
}
.mono, .time, .mono-dim { font-family: "DejaVu Sans Mono", Menlo, monospace; }

headerbar.mail1-hb {
  background-color: #f4f4f2;
  background-image: none;
  border-bottom: 1px solid #bdbdbf;
  box-shadow: none;
  min-height: 56px;
  padding: 0 8px 0 14px;
  color: #1f1f21;
}
headerbar.mail1-hb:backdrop { background-color: #f4f4f2; }
.brand-title { font-size: 22px; font-weight: 500; letter-spacing: -0.3px; }
.brand-sub { font-size: 9.5px; color: #808085; letter-spacing: 1px; }
.version-tag {
  font-size: 10px; color: #ff6600; border: 1px solid #ff6600; border-radius: 8px;
  padding: 0 6px; margin-top: 3px;
}
.vsep { min-width: 1px; min-height: 26px; background-color: #bdbdbf; margin: 0 4px; }

button.pill {
  border-radius: 14px;
  border: 1px solid #bdbdbf;
  background-color: #fbfbfa;
  background-image: none;
  box-shadow: none;
  min-height: 26px;
  padding: 0 12px;
  font-size: 12.5px;
  font-weight: 400;
  color: #1f1f21;
  text-shadow: none;
}
button.pill:hover { background-color: #ffffff; border-color: #a5a5a8; }
button.pill:active { background-color: #ebebe9; }
button.pill.accent { border-color: #ff6600; color: #ff6600; }
button.pill.primary { background-color: #ff6600; border-color: #ff6600; color: #ffffff; }
button.pill.primary:hover { background-color: #ff7a1f; }
button.pill.icon-only { padding: 0 7px; min-width: 18px; }
button.pill.small { min-height: 22px; font-size: 11.5px; padding: 0 10px; }
button.pill:disabled { opacity: 0.45; }

.tag {
  border: 1px solid #ff6600; color: #ff6600; border-radius: 10px;
  padding: 1px 9px; font-size: 10px; letter-spacing: 0.6px;
}
.sec-label { font-size: 10.5px; letter-spacing: 1px; color: #808085; }
.sec-num { font-size: 10.5px; color: #1f1f21; }

.led { min-width: 7px; min-height: 7px; background-color: #ff6600; }
.led.off { background-color: #dbccbf; }
.led.none { background-color: transparent; }

/* 01 Seitenleiste */
.sidebar { border-right: 1px solid #bdbdbf; padding: 16px 14px; }
list.mailboxes, list.mailboxes > row { background-color: transparent; }
list.mailboxes > row {
  border-radius: 8px; padding: 0 10px; min-height: 34px; color: #1f1f21;
  outline: none;
}
list.mailboxes > row:hover { background-color: rgba(255,255,255,0.55); }
list.mailboxes > row:selected {
  background-color: #fbfbfa; color: #1f1f21;
  box-shadow: inset 0 0 0 1px #bdbdbf;
}
list.mailboxes > row.header { min-height: 26px; padding-top: 10px; }
list.mailboxes > row.drop-hover { background-color: #fff4ea; box-shadow: inset 0 0 0 1px #ff6600; }
list.mailboxes > row.header:hover { background-color: transparent; }
.mb-label { font-size: 14px; }
.mb-label.sub { font-size: 13.5px; }
.count { font-size: 11.5px; color: #808085; }
list.mailboxes > row:selected .count { color: #ff6600; font-weight: 600; }
.acc-label { font-size: 12px; color: #808085; }
.foot { border-top: 1px solid #bdbdbf; padding-top: 12px; }
.foot-info { font-size: 11px; color: #808085; }

/* 02 Liste */
.list-pane { border-right: 1px solid #bdbdbf; }
.list-head { padding: 16px 16px 12px 16px; border-bottom: 1px solid #bdbdbf; }
.list-title { font-size: 24px; font-weight: 500; letter-spacing: -0.3px; }
.list-sub { font-size: 12px; color: #808085; }
list.messages, list.messages > row { background-color: transparent; }
list.messages > row {
  padding: 12px 16px 12px 12px;
  border-bottom: 1px solid #d6d6d6;
  background-color: rgba(244,244,242,0.80);
  color: #1f1f21;
  outline: none;
}
list.messages > row:hover { background-color: rgba(251,251,250,0.9); }
list.messages > row:selected {
  background-color: #fbfbfa; color: #1f1f21;
  box-shadow: inset 3px 0 0 #ff6600;
}
.from { font-weight: 600; font-size: 14.5px; }
.from.read { font-weight: 500; }
.subject { font-size: 13.5px; }
.preview { font-size: 12.5px; color: #808085; }
.time { font-size: 11.5px; color: #808085; }
.icon.dim { color: #808085; }
.icon.orange { color: #ff6600; }
.empty-note { font-size: 13px; color: #808085; }

/* 03 Nachricht */
.reader-bar { padding: 16px 28px 12px 28px; border-bottom: 1px solid #bdbdbf; }
.paper {
  background-color: #fbfbfa; border: 1px solid #bdbdbf; border-radius: 14px;
  padding: 30px 38px;
}
.avatar {
  min-width: 52px; min-height: 52px; border-radius: 26px;
  border: 1px solid #bdbdbf; background-color: #ebebe9;
  font-size: 17px; font-weight: 500;
}
.who-name { font-size: 16px; font-weight: 600; }
.who-sub { font-size: 12.5px; color: #808085; }
.msg-subject { font-size: 30px; font-weight: 500; letter-spacing: -0.6px; }
.bodytext { font-size: 15px; color: #2a2a2c; }
.bodytext link { color: #ff6600; }
button.file {
  border: 1px solid #bdbdbf; border-radius: 10px; background-color: #f4f4f2;
  background-image: none; box-shadow: none; padding: 8px 12px; color: #1f1f21;
}
button.file:hover { background-color: #ffffff; }
.ft {
  border: 1px solid #bdbdbf; border-radius: 4px; background-color: #fbfbfa;
  min-width: 36px; min-height: 44px; color: #ff6600; font-size: 9px; font-weight: 600;
}
.file-name { font-size: 13px; }
.file-size { font-size: 11px; color: #808085; }

.banner {
  border: 1px solid #ffcfa8; background-color: #fff4ea; border-radius: 8px; padding: 8px 10px;
}
.banner-text { font-size: 12.5px; color: #6a4a30; }
.mail-image { border: 1px solid #d6d6d6; border-radius: 8px; }

/* 04/05 Tasten */
.keys { border-top: 1px solid #bdbdbf; padding: 18px 44px 22px 44px; }
button.key {
  border: 1px solid #bdbdbf; border-radius: 8px; background-color: #fbfbfa;
  background-image: none; box-shadow: none;
  min-width: 110px; min-height: 70px; font-size: 11.5px; color: #1f1f21;
}
button.key:hover { background-color: #ffffff; }
button.key:active { background-color: #ebebe9; }
button.key.primary { background-color: #ff6600; border-color: #ff6600; color: #ffffff; min-width: 148px; }
button.key.primary:hover { background-color: #ff7a1f; }
.quick {
  border: 1px solid #bdbdbf; border-radius: 8px; background-color: #fbfbfa;
  padding: 6px 12px;
}

entry.plain, textview.plain, textview.plain text {
  background-color: transparent; background-image: none;
  border: none; box-shadow: none; outline: none; color: #1f1f21;
}
.searchbox {
  border-radius: 14px; border: 1px solid #bdbdbf; background-color: #fbfbfa;
  min-height: 26px; min-width: 250px; padding: 0 4px 0 10px; font-size: 12.5px;
}
.searchbox:focus-within { border-color: #ff6600; }
.searchbox entry { min-height: 22px; padding-top: 0; padding-bottom: 0; margin: 0; font-size: 12.5px; }
entry.field {
  border-radius: 8px; border: 1px solid #bdbdbf; background-color: #fbfbfa;
  background-image: none; box-shadow: none; min-height: 30px; padding: 0 10px; color: #1f1f21;
}
entry.field:focus-within { border-color: #ff6600; outline: none; }
.field-label { font-size: 11px; color: #808085; letter-spacing: 0.6px; }
.hint { font-size: 12px; color: #808085; }
.error { font-size: 12px; color: #d6330f; }

/* Fensterknöpfe: rund wie in GNOME, auf macOS als Ampel */
windowcontrols > button {
  min-width: 26px; min-height: 26px; border-radius: 13px; padding: 0;
  margin-left: 6px; background-color: #e2e2e0; background-image: none;
  box-shadow: none; color: #333333; border: none;
}
windowcontrols > button:hover { background-color: #d4d4d2; }
headerbar.mail1-hb windowcontrols > button { margin-top: 15px; margin-bottom: 15px; }
.macos headerbar.mail1-hb windowcontrols > button { margin-top: 21px; margin-bottom: 21px; }
.macos windowcontrols > button {
  min-width: 13px; min-height: 13px; padding: 0; border-radius: 7px; margin-left: 0; margin-right: 8px;
}
.macos windowcontrols > button image { opacity: 0; -gtk-icon-size: 1px; min-width: 1px; min-height: 1px; padding: 0; margin: 0; }
.macos windowcontrols > button.close { background-color: #ff5f57; }
.macos windowcontrols > button.minimize { background-color: #febc2e; }
.macos windowcontrols > button.maximize { background-color: #28c840; }

scrolledwindow, viewport { background-color: transparent; }
popover > contents { background-color: #fbfbfa; color: #1f1f21; border-radius: 10px; }
"#;
