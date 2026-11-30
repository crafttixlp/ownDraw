//! Hyperlink und Textmarke.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Edit, Writer};
use super::{caption, head_label, headings, pick_list, snippet, width};
use crate::app::Shared;
use owndraw_core::ownwrite::{edit, notes, BtnAction, Control, ControlKind, Doc, Inline, Pos};

/// Zielrahmen eines Hyperlinks.
const TARGETS: [(&str, &str); 3] = [("", "Standard"), ("_blank", "Neues Fenster (_blank)"), ("_self", "Dasselbe Fenster (_self)")];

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

/// Linkziel für „Neues Dokument“: Dateiname mit Endung „.owndraw“ (leer bleibt leer).
fn new_doc_name(name: &str) -> String {
    let n = name.trim();
    if n.is_empty() {
        String::new()
    } else if n.contains('.') {
        n.to_string()
    } else {
        format!("{}.owndraw", crate::app::safe_file_name(n))
    }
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
    /// Karte „Neues Dokument“: Dateiname, gleich anlegen.
    new_name: String,
    new_now: bool,
    /// Zielrahmen (Index in [`TARGETS`]).
    target: usize,
    /// Als Schaltfläche statt als Text einfügen.
    button: bool,
}

impl LinkDlg {
    /// Vorbelegt mit der Auswahl bzw. dem Link an der Schreibmarke.
    pub fn new(w: &mut Writer, _edit: bool) -> LinkDlg {
        let mut items: Vec<(String, String)> = notes::bookmarks(&w.d).into_iter().map(|(n, _)| (format!("Textmarke: {n}"), format!("#{n}"))).collect();
        for h in headings(w) {
            items.push((head_label(&h), format!("#|{}", h.text)));
        }
        let mut d = LinkDlg { tab: 0, url: String::new(), mail: String::new(), subject: String::new(), filter: String::new(), items, sel: None, text: String::new(), orig_text: String::new(), range: None, existing: false, text_ok: true, new_name: String::new(), new_now: true, target: 0, button: false };
        if let Some((a, b, url)) = edit::link_at(&w.d, w.cur) {
            d.range = Some((a, b));
            d.existing = true;
            let t = edit::attr_at(&w.d, Pos::new(a.s, a.b, a.o + 1)).link_target;
            d.target = TARGETS.iter().position(|(k, _)| *k == t).unwrap_or(0);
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
            2 => self.sel.and_then(|i| self.items.get(i)).map(|(_, l)| l.clone()).unwrap_or_default(),
            _ => new_doc_name(&self.new_name),
        }
    }

    fn apply(&self, w: &mut Writer, now: f64) {
        let link = self.link();
        let target = TARGETS[self.target.min(TARGETS.len() - 1)].0;
        w.begin(Edit::Other, now);
        let text = self.text.clone();
        if self.button && self.range.is_none() {
            // Formular-Schaltfläche, die den Link öffnet
            let label = if text.trim().is_empty() { "Öffnen".to_string() } else { text.trim().to_string() };
            let n = w.d.reading_order().len();
            let c = Control { kind: ControlKind::Button, name: format!("Schaltfläche{}", n + 1), label, value: String::new(), items: Vec::new(), group: String::new(), w: 0.0, action: BtnAction::Link, target: link, ..Control::default() };
            let at = w.cur;
            let attr = w.type_attr();
            let p = edit::insert_inline(&mut w.d, at, Inline::Control(c), &attr);
            w.set_cur(p, false);
            w.changed(now);
            return;
        }
        let set = |d: &mut Doc, a: Pos, b: Pos| {
            edit::set_link(d, a, b, &link);
            edit::set_link_target(d, a, b, if link.is_empty() { "" } else { target });
        };
        match self.range {
            Some((a, b)) if !self.text_ok || text == self.orig_text || text.is_empty() => {
                set(&mut w.d, a, b);
            }
            Some((a, b)) => {
                let (a, b) = owndraw_core::ownwrite::ordered(a, b);
                let attr = edit::attr_at(&w.d, a);
                edit::delete(&mut w.d, a, b);
                let end = edit::insert_text(&mut w.d, a, &text, &attr);
                set(&mut w.d, a, end);
                w.set_cur(end, false);
            }
            None => {
                let shown = if text.trim().is_empty() { link.trim_start_matches("mailto:").trim_start_matches('#').trim_start_matches('|').to_string() } else { text };
                let at = w.cur;
                let attr = w.type_attr();
                let end = edit::insert_text(&mut w.d, at, &shown, &attr);
                set(&mut w.d, at, end);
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
            widgets::tabs(ui, &mut self.tab, &["Internet", "E-Mail", "Dokument", "Neues Dokument"]);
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
                2 => {
                    widgets::group(ui, "Sprungmarke (Überschriften und Textmarken)", |ui| {
                        let labels: Vec<String> = self.items.iter().map(|(l, _)| l.clone()).collect();
                        pick_list(ui, "w-link-targets", &labels, &mut self.sel, &mut self.filter, 190.0);
                    });
                }
                _ => {
                    widgets::group(ui, "Neues Dokument", |ui| {
                        widgets::row(ui, "Dateiname", |ui| widgets::text(ui, &mut self.new_name, "z. B. Anhang"));
                        widgets::radio(ui, &mut self.new_now, true, "Jetzt bearbeiten (legt das Dokument gleich an)");
                        widgets::radio(ui, &mut self.new_now, false, "Später bearbeiten (nur den Link setzen)");
                        caption(ui, "Der Link zeigt auf die neue Datei im selben Ordner.");
                    });
                }
            }
            widgets::group(ui, "Weitere Einstellungen", |ui| {
                widgets::row(ui, "Zielrahmen", |ui| {
                    let items: Vec<(usize, &str)> = TARGETS.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
                    widgets::combo(ui, "w-link-target", &mut self.target, &items);
                });
                if self.range.is_none() {
                    widgets::row(ui, "Form", |ui| widgets::seg(ui, &mut self.button, &[(false, "Text"), (true, "Schaltfläche")]));
                }
            });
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
                if self.tab == 3 && self.new_now {
                    let name = self.new_name.trim().trim_end_matches(".owndraw").to_string();
                    super::super::super::files::new_from_doc(sh, Doc::new(), Default::default(), if name.is_empty() { "Neues Dokument" } else { &name });
                }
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
    /// Ausblenden (mit Bedingung) für die gewählte bzw. neue Textmarke.
    hide: bool,
    cond: String,
    /// Kennwort der gewählten Textmarke (zum Entsperren bzw. als altes Kennwort) und neues Kennwort.
    pw: String,
    new_pw: String,
}

impl BookmarkDlg {
    /// Liest die vorhandenen Textmarken.
    pub fn new(w: &mut Writer) -> BookmarkDlg {
        let mut d = BookmarkDlg { name: String::new(), marks: Vec::new(), sel: None, filter: String::new(), hide: false, cond: String::new(), pw: String::new(), new_pw: String::new() };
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
        let mut set_props = false;
        let (mut set_pw, mut clear_pw) = (false, false);
        let locked = cur.as_ref().is_some_and(|n| notes::bookmark_locked(&w.d, n));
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
            widgets::group(ui, "Ausblenden", |ui| {
                widgets::check(ui, &mut self.hide, "Text der Textmarke ausblenden");
                widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.cond, "leer = immer, z. B. Version == 2"));
                caption(ui, "Mit Bedingung ist der Text nur ausgeblendet, solange sie erfüllt ist (Namen: Variablen, Benutzerfelder, Seriendruckspalten).");
                if cur.is_some() && ui.button("Für gewählte Textmarke übernehmen").clicked() {
                    set_props = true;
                }
            });
            if cur.is_some() {
                widgets::group(ui, "Kennwort", |ui| {
                    if locked {
                        caption(ui, "Diese Textmarke ist durch ein Kennwort geschützt: Löschen, Umbenennen und Ändern der Eigenschaften gehen nur mit Kennwort.");
                    } else {
                        caption(ui, "Ein Kennwort schützt die gewählte Textmarke vor Löschen, Umbenennen und Ändern der Eigenschaften.");
                    }
                    if locked {
                        widgets::row(ui, "Kennwort", |ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.pw).password(true).desired_width(200.0));
                        });
                    }
                    widgets::row(ui, if locked { "Neues Kennwort" } else { "Kennwort" }, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.new_pw).password(true).desired_width(200.0));
                    });
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!self.new_pw.is_empty(), egui::Button::new(if locked { "Kennwort ändern" } else { "Kennwort setzen" })).clicked() {
                            set_pw = true;
                        }
                        if locked && ui.button("Kennwort entfernen").clicked() {
                            clear_pw = true;
                        }
                    });
                });
            }
        });
        self.sel = sel;
        if sel != before {
            if let Some(m) = sel.and_then(|i| self.marks.get(i)) {
                self.name = m.name.clone();
                let bp = w.d.bookmark_props.get(&m.name).cloned().unwrap_or_default();
                self.hide = bp.hidden || !bp.cond.is_empty();
                self.cond = bp.cond;
                self.pw.clear();
                self.new_pw.clear();
            }
        }
        if set_pw || clear_pw {
            if let Some(n) = &cur {
                let (old, new) = (self.pw.clone(), if clear_pw { String::new() } else { self.new_pw.clone() });
                if w.apply(sh.now, |d| notes::set_bookmark_password(d, n, &old, &new)) {
                    sh.toast(if new.is_empty() { "Kennwort entfernt" } else { "Kennwort gesetzt" });
                    self.pw = new.clone();
                    self.new_pw.clear();
                } else {
                    sh.toast("Falsches Kennwort.");
                }
            }
            return true;
        }
        if set_props {
            if let Some(n) = &cur {
                let (h, c) = (self.hide, if self.hide { self.cond.trim().to_string() } else { String::new() });
                let pw = self.pw.clone();
                if w.apply(sh.now, |d| notes::set_bookmark_props_checked(d, n, h && c.is_empty(), &c, &pw)) {
                    sh.toast("Übernommen");
                } else {
                    sh.toast("Falsches Kennwort.");
                }
            }
            return true;
        }
        match r {
            Done::Ok => {
                let (a, b) = w.sel();
                let (h, c) = (self.hide, if self.hide { self.cond.trim().to_string() } else { String::new() });
                if !w.apply(sh.now, |d| {
                    let ok = notes::insert_bookmark(d, a, b, &name);
                    if ok && h {
                        notes::set_bookmark_props(d, &name, c.is_empty(), &c);
                    }
                    ok
                }) {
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
                        let pw = self.pw.clone();
                        if !notes::bookmark_unlock(&w.d, &old, &pw) {
                            sh.toast("Falsches Kennwort.");
                        } else if name.is_empty() || name == old || self.exists(&name) || !w.apply(sh.now, |d| notes::rename_bookmark_checked(d, &old, &name, &pw)) {
                            sh.toast("Gib einen neuen, freien Namen ein.");
                        } else {
                            self.reload(w);
                            self.sel = self.marks.iter().position(|m| m.name == name);
                        }
                    }
                    _ => {
                        let pw = self.pw.clone();
                        if w.apply(sh.now, |d| notes::remove_bookmark_checked(d, &old, &pw)) {
                            self.sel = None;
                            self.name.clear();
                            self.pw.clear();
                            self.reload(w);
                        } else {
                            sh.toast("Falsches Kennwort.");
                        }
                    }
                }
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
