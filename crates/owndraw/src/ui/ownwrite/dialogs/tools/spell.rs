//! „Rechtschreibung“: prüft Wort für Wort ab der Schreibmarke und markiert die Stelle im Dokument.

use super::*;
use owndraw_core::ownwrite::find::{self as core_find, FindOpts};
use owndraw_core::ownwrite::{lang, Doc, Pos, OBJ};
use std::collections::HashSet;

/// Ein gefundenes unbekanntes Wort.
#[derive(Clone)]
struct Miss {
    a: Pos,
    b: Pos,
    word: String,
    /// Satz um das Wort: (davor, danach).
    around: (String, String),
}

/// Sucht ab (Rang, Zeichen) bis vor Rang `to` das nächste unbekannte Wort.
fn scan(d: &Doc, order: &[(u32, usize)], from: (usize, usize), to: usize, ignored: &HashSet<String>) -> Option<Miss> {
    for ri in from.0..to.min(order.len()) {
        let (s, b) = order[ri];
        let Some(p) = d.story(s).para(b) else { continue };
        let text = p.text();
        if text.trim().is_empty() {
            continue;
        }
        for (x, y) in lang::misspelled(&text) {
            if ri == from.0 && x < from.1 {
                continue;
            }
            let chars: Vec<char> = text.chars().collect();
            let word: String = chars[x..y.min(chars.len())].iter().collect();
            if word.contains(OBJ) || ignored.contains(&word.to_lowercase()) {
                continue;
            }
            // Satz: bis zum vorigen und nächsten Satzzeichen, höchstens etwa 90 Zeichen je Seite
            let mut l = x;
            while l > 0 && x - l < 90 && !matches!(chars[l - 1], '.' | '!' | '?' | '\n') {
                l -= 1;
            }
            let mut r = y.min(chars.len());
            while r < chars.len() && r - y < 90 && !matches!(chars[r], '.' | '!' | '?' | '\n') {
                r += 1;
            }
            if r < chars.len() && matches!(chars[r], '.' | '!' | '?') {
                r += 1;
            }
            let pre: String = chars[l..x].iter().filter(|ch| **ch != OBJ).collect();
            let post: String = chars[y.min(chars.len())..r].iter().filter(|ch| **ch != OBJ).collect();
            return Some(Miss { a: Pos::new(s, b, x), b: Pos::new(s, b, y), word, around: (pre.trim_start().to_string(), post) });
        }
    }
    None
}

/// Dialog „Rechtschreibung“.
pub struct SpellDlg {
    cur: Option<Miss>,
    sugg: Vec<String>,
    sel: usize,
    edit: String,
    ignored: HashSet<String>,
    wrapped: bool,
    fixed: usize,
    msg: String,
}

impl SpellDlg {
    /// Lädt das Benutzerwörterbuch aus den Einstellungen und sucht ab der Schreibmarke das erste Wort.
    pub fn new(w: &mut Writer, sh: &mut Shared) -> Self {
        if lang::user_words().is_empty() {
            if let Some(v) = sh.settings.extra.get("writer_words").and_then(|v| v.as_array()) {
                lang::set_user_words(v.iter().filter_map(|x| x.as_str().map(String::from)).collect());
            }
        }
        let mut d = SpellDlg { cur: None, sugg: Vec::new(), sel: 0, edit: String::new(), ignored: HashSet::new(), wrapped: false, fixed: 0, msg: String::new() };
        let from = w.sel().0;
        d.next(w, from);
        d
    }

    /// Springt zum nächsten unbekannten Wort ab `from` (am Ende einmal von vorn).
    fn next(&mut self, w: &mut Writer, from: Pos) {
        let order = w.d.reading_order();
        let rank = order.iter().position(|x| *x == (from.s, from.b)).unwrap_or(0);
        let mut hit = scan(&w.d, &order, (rank, from.o), order.len(), &self.ignored);
        if hit.is_none() && !self.wrapped {
            self.wrapped = true;
            hit = scan(&w.d, &order, (0, 0), rank + 1, &self.ignored);
        }
        match hit {
            Some(m) => {
                w.select(m.a, m.b);
                w.reveal = true;
                self.sugg = lang::suggest(&m.word, 8);
                self.sel = 0;
                self.edit = self.sugg.first().cloned().unwrap_or_else(|| m.word.clone());
                self.cur = Some(m);
            }
            None => {
                self.cur = None;
                self.sugg.clear();
                self.edit.clear();
            }
        }
    }

    /// Steht das Wort noch an seiner Stelle?
    fn still_there(w: &Writer, m: &Miss) -> bool {
        w.d.para(m.a).map(|p| p.text().chars().skip(m.a.o).take(m.b.o - m.a.o).collect::<String>() == m.word).unwrap_or(false)
    }

    fn change(&mut self, w: &mut Writer, sh: &mut Shared, all: bool) {
        let Some(m) = self.cur.clone() else { return };
        if w.read_only() {
            sh.toast("Das Dokument ist schreibgeschützt.");
            return;
        }
        let now = sh.now;
        if all {
            w.begin(Edit::Other, now);
            let rev = w.rev_id();
            let o = FindOpts { case: true, whole_word: true, ..FindOpts::default() };
            let n = core_find::replace_all(&mut w.d, &m.word, &self.edit, &o, rev);
            w.changed(now);
            self.fixed += n;
            let from = w.sel().1;
            self.next(w, from);
        } else if Self::still_there(w, &m) {
            w.select(m.a, m.b);
            w.type_text(&self.edit, now);
            self.fixed += 1;
            let from = w.cur;
            self.next(w, from);
        } else {
            self.next(w, m.a);
        }
    }
}

impl Dialog for SpellDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ro = w.read_only();
        let mut act = None;
        let closed = float(ctx, "spelling", "Rechtschreibung", 440.0, |ui| {
            let Some(m) = self.cur.clone() else {
                let t = if self.fixed > 0 { format!("Die Rechtschreibprüfung ist fertig. {} Änderungen.", self.fixed) } else { "Die Rechtschreibprüfung ist fertig. Alles in Ordnung.".to_string() };
                ui.label(RichText::new(t).size(fs::BODY).color(c(pal().text)));
                return;
            };
            dim(ui, "Nicht im Wörterbuch");
            let font = egui::FontId::proportional(fs::BODY);
            let mut job = egui::text::LayoutJob::default();
            let plain = egui::TextFormat { font_id: font.clone(), color: c(pal().text), ..Default::default() };
            let red = egui::TextFormat { font_id: font, color: c(pal().danger_text), underline: egui::Stroke::new(1.5, c(pal().danger_text)), ..Default::default() };
            job.append(&m.around.0, 0.0, plain.clone());
            job.append(&m.word, 0.0, red);
            job.append(&m.around.1, 0.0, plain);
            egui::Frame::new().fill(c(pal().sunken)).corner_radius(8).inner_margin(egui::Margin::same(10)).stroke(egui::Stroke::new(1.0, c(pal().line))).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(job).wrap());
            });
            widgets::row(ui, "Ändern in", |ui| widgets::text(ui, &mut self.edit, "Richtige Schreibweise"));
            dim(ui, "Vorschläge");
            if self.sugg.is_empty() {
                widgets::hint(ui, "Keine Vorschläge. Schreibe die richtige Form oben in „Ändern in“.");
            } else {
                let (ch, dbl) = widgets::list_box(ui, "spell-sugg", &self.sugg, &mut self.sel, 120.0);
                if ch || dbl {
                    if let Some(s) = self.sugg.get(self.sel) {
                        self.edit = s.clone();
                    }
                }
                if dbl {
                    act = Some(3);
                }
            }
            widgets::row(ui, "Sprache", |ui| dim(ui, "Deutsch und Englisch (automatisch)"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Einmal ignorieren", false, true) {
                    act = Some(0);
                }
                if btn(ui, "Alle ignorieren", false, true) {
                    act = Some(1);
                }
                if btn(ui, "Zum Wörterbuch hinzufügen", false, true) {
                    act = Some(2);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Ändern", true, !ro && !self.edit.is_empty()) {
                    act = Some(3);
                }
                if btn(ui, "Alle ändern", false, !ro && !self.edit.is_empty()) {
                    act = Some(4);
                }
            });
            if !self.msg.is_empty() {
                dim(ui, &self.msg);
            }
        });
        if act.is_some() {
            self.msg.clear();
        }
        if let Some(m) = self.cur.clone() {
            match act {
                Some(0) => self.next(w, m.b),
                Some(1) => {
                    self.ignored.insert(m.word.to_lowercase());
                    self.next(w, m.b);
                }
                Some(2) => {
                    lang::add_user_word(&m.word);
                    sh.settings.extra.insert("writer_words".into(), serde_json::json!(lang::user_words()));
                    let _ = sh.settings.save(&*sh.platform);
                    self.msg = format!("„{}“ ist jetzt im Wörterbuch.", m.word);
                    self.next(w, m.b);
                }
                Some(3) => self.change(w, sh, false),
                Some(4) => self.change(w, sh, true),
                _ => {}
            }
        }
        !closed
    }
}
