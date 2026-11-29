//! Hyperlink und Textmarke.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Edit, Writer};
use super::{caption, head_label, headings, pick_list, snippet, width};
use crate::app::Shared;
use owndraw_core::ownwrite::{edit, notes, Pos};

/// Prozent-Kodierung für den Betreff in „mailto:“.
fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Gegenstück zu `enc`.
fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Dialog „Hyperlink“ (neu oder bearbeiten).
pub struct LinkDlg {
    tab: usize,
    url: String,
    mail: String,
    subject: String,
    filter: String,
    /// Ziele im Dokument: (Anzeige, Link).
    items: Vec<(String, String)>,
    sel: Option<usize>,
    text: String,
    orig_text: String,
    /// Zu verlinkender Bereich (Auswahl oder bestehender Link).
    range: Option<(Pos, Pos)>,
    existing: bool,
    /// Text darf geändert werden (nur innerhalb eines Absatzes).
    text_ok: bool,
}

impl LinkDlg {
    /// Vorbelegt mit der Auswahl bzw. dem Link an der Schreibmarke.
    pub fn new(w: &mut Writer, _edit: bool) -> LinkDlg {
        let mut items: Vec<(String, String)> = notes::bookmarks(&w.d).into_iter().map(|(n, _)| (format!("Textmarke: {n}"), format!("#{n}"))).collect();
        for h in headings(w) {
            items.push((head_label(&h), format!("#|{}", h.text)));
        }
        let mut d = LinkDlg { tab: 0, url: String::new(), mail: String::new(), subject: String::new(), filter: String::new(), items, sel: None, text: String::new(), orig_text: String::new(), range: None, existing: false, text_ok: true };
        if let Some((a, b, url)) = edit::link_at(&w.d, w.cur) {
            d.range = Some((a, b));
            d.existing = true;
            d.text = edit::text_of(&w.d, a, b);
            if let Some(m) = url.strip_prefix("mailto:") {
                d.tab = 1;
                let (to, q) = m.split_once('?').unwrap_or((m, ""));
                d.mail = dec(to);
                d.subject = q.split('&').find_map(|kv| kv.strip_prefix("subject=")).map(dec).unwrap_or_default();
            } else if url.starts_with('#') {
                d.tab = 2;
                d.sel = d.items.iter().position(|(_, l)| *l == url);
            } else {
                d.url = url;
            }
        } else if w.has_text_sel() {
            let (a, b) = w.sel();
            d.range = Some((a, b));
            d.text_ok = a.s == b.s && a.b == b.b;
            d.text = edit::text_of(&w.d, a, b);
        }
        d.orig_text = d.text.clone();
        d
    }

    /// Das fertige Linkziel.
    fn link(&self) -> String {
        match self.tab {
            0 => {
                let u = self.url.trim();
                if u.is_empty() || u.contains("://") || u.starts_with('#') || u.starts_with("mailto:") || u.starts_with("tel:") {
                    u.to_string()
                } else {
                    format!("https://{u}")
                }
            }
            1 => {
                let m = self.mail.trim().trim_start_matches("mailto:");
                if m.is_empty() {
                    String::new()
                } else if self.subject.trim().is_empty() {
                    format!("mailto:{m}")
                } else {
                    format!("mailto:{m}?subject={}", enc(self.subject.trim()))
                }
            }
            _ => self.sel.and_then(|i| self.items.get(i)).map(|(_, l)| l.clone()).unwrap_or_default(),
        }
    }

    fn apply(&self, w: &mut Writer, now: f64) {
        let link = self.link();
        w.begin(Edit::Other, now);
        let text = self.text.clone();
        match self.range {
            Some((a, b)) if !self.text_ok || text == self.orig_text || text.is_empty() => {
                edit::set_link(&mut w.d, a, b, &link);
            }
            Some((a, b)) => {
                let (a, b) = owndraw_core::ownwrite::ordered(a, b);
                let attr = edit::attr_at(&w.d, a);
                edit::delete(&mut w.d, a, b);
                let end = edit::insert_text(&mut w.d, a, &text, &attr);
                edit::set_link(&mut w.d, a, end, &link);
                w.set_cur(end, false);
            }
            None => {
                let shown = if text.trim().is_empty() { link.trim_start_matches("mailto:").trim_start_matches('#').trim_start_matches('|').to_string() } else { text };
                let at = w.cur;
                let attr = w.type_attr();
                let end = edit::insert_text(&mut w.d, at, &shown, &attr);
                edit::set_link(&mut w.d, at, end, &link);
                w.set_cur(end, false);
            }
        }
        w.changed(now);
    }
}

impl Dialog for LinkDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let extra: &[&str] = if self.existing { &["Entfernen"] } else { &[] };
        let ok = !self.link().is_empty();
        let title = if self.existing { "Hyperlink bearbeiten" } else { "Hyperlink" };
        let r = widgets::Dlg::new("w-link", title).width(width(ctx, 560.0)).extra(extra).ok_enabled(ok).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Internet", "E-Mail", "Dokument"]);
            match self.tab {
                0 => {
                    widgets::group(ui, "Ziel", |ui| {
                        widgets::row(ui, "Adresse", |ui| widgets::text(ui, &mut self.url, "https://beispiel.de"));
                        widgets::hint(ui, "Ohne „https://“ davor setze ich es für dich ein.");
                    });
                }
                1 => {
                    widgets::group(ui, "E-Mail", |ui| {
                        widgets::row(ui, "Empfänger", |ui| widgets::text(ui, &mut self.mail, "name@beispiel.de"));
                        widgets::row(ui, "Betreff", |ui| widgets::text(ui, &mut self.subject, "Betreff (freiwillig)"));
                    });
                }
                _ => {
                    widgets::group(ui, "Sprungmarke (Überschriften und Textmarken)", |ui| {
                        let labels: Vec<String> = self.items.iter().map(|(l, _)| l.clone()).collect();
                        pick_list(ui, "w-link-targets", &labels, &mut self.sel, &mut self.filter, 190.0);
                    });
                }
            }
            widgets::group(ui, "Anzeige im Text", |ui| {
                ui.add_enabled_ui(self.text_ok, |ui| {
                    widgets::row(ui, "Text", |ui| widgets::text(ui, &mut self.text, "Leer = Ziel als Text"));
                });
                if !self.text_ok {
                    widgets::hint(ui, "Die Auswahl reicht über mehrere Absätze; der Text bleibt, wie er ist.");
                }
            });
        });
        match r {
            Done::Ok => {
                self.apply(w, sh.now);
                false
            }
            Done::Extra(_) => {
                if let Some((a, b)) = self.range {
                    w.apply(sh.now, |d| edit::set_link(d, a, b, ""));
                }
                false
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

/// Eine Textmarke in der Liste.
struct Mark {
    name: String,
    text: String,
    page: usize,
    pos: Pos,
}

/// Dialog „Textmarke“: Name, Liste, Einfügen, Umbenennen, Löschen, Gehe zu.
pub struct BookmarkDlg {
    name: String,
    marks: Vec<Mark>,
    sel: Option<usize>,
    filter: String,
}

impl BookmarkDlg {
    /// Liest die vorhandenen Textmarken.
    pub fn new(w: &mut Writer) -> BookmarkDlg {
        let mut d = BookmarkDlg { name: String::new(), marks: Vec::new(), sel: None, filter: String::new() };
        d.reload(w);
        d
    }

    fn reload(&mut self, w: &mut Writer) {
        let list: Vec<(String, Pos, String)> = notes::bookmarks(&w.d)
            .into_iter()
            .map(|(n, p)| {
                let t = notes::bookmark_range(&w.d, &n).map(|(a, b)| if a.s == b.s { edit::text_of(&w.d, a, b) } else { String::new() }).unwrap_or_default();
                (n, p, t)
            })
            .collect();
        self.marks = list.into_iter().map(|(name, pos, t)| Mark { page: w.layout().page_of(pos) + 1, text: snippet(&t, 30), name, pos }).collect();
        if self.sel.is_some_and(|i| i >= self.marks.len()) {
            self.sel = None;
        }
    }

    fn exists(&self, n: &str) -> bool {
        self.marks.iter().any(|m| m.name == n)
    }
}

impl Dialog for BookmarkDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let name = self.name.trim().to_string();
        let cur = self.sel.and_then(|i| self.marks.get(i)).map(|m| m.name.clone());
        let ok = !name.is_empty() && !self.exists(&name);
        let labels: Vec<String> = self.marks.iter().map(|m| if m.text.is_empty() { format!("{}   ·   Seite {}", m.name, m.page) } else { format!("{}   ·   {}   ·   Seite {}", m.name, m.text, m.page) }).collect();
        let mut sel = self.sel;
        let before = sel;
        let r = widgets::Dlg::new("w-bookmark", "Textmarke").width(width(ctx, 540.0)).ok("Einfügen").cancel("Schließen").extra(&["Gehe zu", "Umbenennen", "Löschen"]).ok_enabled(ok).show(ctx, |ui| {
            widgets::group(ui, "Name", |ui| {
                caption(ui, "Name der neuen Textmarke (oder neuer Name zum Umbenennen)");
                widgets::text(ui, &mut self.name, "z. B. Kapitelanfang");
                if !name.is_empty() && self.exists(&name) {
                    widgets::hint(ui, "Diesen Namen gibt es schon.");
                }
            });
            widgets::group(ui, "Vorhandene Textmarken", |ui| {
                pick_list(ui, "w-bookmark-list", &labels, &mut sel, &mut self.filter, 200.0);
            });
        });
        self.sel = sel;
        if sel != before {
            if let Some(m) = sel.and_then(|i| self.marks.get(i)) {
                self.name = m.name.clone();
            }
        }
        match r {
            Done::Ok => {
                let (a, b) = w.sel();
                if !w.apply(sh.now, |d| notes::insert_bookmark(d, a, b, &name)) {
                    sh.toast("Die Textmarke konnte nicht angelegt werden.");
                    return true;
                }
                false
            }
            Done::Extra(i) => {
                let Some(old) = cur else {
                    sh.toast("Wähle zuerst eine Textmarke in der Liste.");
                    return true;
                };
                match i {
                    0 => {
                        if let Some(m) = self.marks.iter().find(|m| m.name == old) {
                            w.goto(m.pos);
                        }
                    }
                    1 => {
                        if name.is_empty() || name == old || self.exists(&name) || !w.apply(sh.now, |d| notes::rename_bookmark(d, &old, &name)) {
                            sh.toast("Gib einen neuen, freien Namen ein.");
                        } else {
                            self.reload(w);
                            self.sel = self.marks.iter().position(|m| m.name == name);
                        }
                    }
                    _ => {
                        w.apply(sh.now, |d| notes::remove_bookmark(d, &old));
                        self.sel = None;
                        self.name.clear();
                        self.reload(w);
                    }
                }
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
