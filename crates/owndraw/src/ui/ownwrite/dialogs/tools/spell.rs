//! „Rechtschreibung und Grammatik“: prüft Fund für Fund ab der Schreibmarke und markiert die Stelle im Dokument.
//!
//! Die Sprache gilt je Textstelle (Zeichenformat, ersatzweise Dokumentsprache): `zxx` und Sprachen ohne
//! Wörterbuch werden nicht geprüft. Reiter: Prüfen, Optionen, Wörterbuch (Benutzerwörter und Ausnahmen) und
//! Grammatikregeln (einzeln ein-/ausschaltbar). Einstellungen liegen in `settings.extra["writer_spell"]`.

use super::*;
use owndraw_core::ownwrite::find::{self as core_find, FindOpts};
use owndraw_core::ownwrite::lang::doc as ldoc;
use owndraw_core::ownwrite::{edit, grammar, lang, thes, Doc, Pos, OBJ};
use std::sync::atomic::{AtomicBool, Ordering};

// ---------------------------------------------------------------- Einstellungen

static LOADED: AtomicBool = AtomicBool::new(false);

/// Lädt Benutzerwörter, Ausnahmen, Schalter und Grammatikregeln aus den Einstellungen (einmal je Programmlauf).
pub fn load_settings(sh: &Shared) {
    if LOADED.swap(true, Ordering::Relaxed) {
        return;
    }
    apply_settings(sh);
    super::dicts::load_all(sh);
}

fn strs(v: Option<&serde_json::Value>) -> Option<Vec<String>> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
}

fn apply_settings(sh: &Shared) {
    if let Some(v) = strs(sh.settings.extra.get("writer_words")) {
        lang::set_user_words(v);
    }
    let Some(s) = sh.settings.extra.get("writer_spell") else { return };
    let b = |k: &str, d: bool| s.get(k).and_then(|x| x.as_bool()).unwrap_or(d);
    let d = lang::SpellOpts::default();
    lang::set_spell_opts(lang::SpellOpts { check_caps: b("check_caps", d.check_caps), check_numbers: b("check_numbers", d.check_numbers), ignore_upper: b("ignore_upper", d.ignore_upper) });
    grammar::set_enabled(b("grammar", true));
    if let Some(v) = strs(s.get("rules_off")) {
        grammar::set_disabled_rules(v);
    }
    if let Some(v) = strs(s.get("exceptions")) {
        lang::set_exception_words(v);
    }
}

/// Schreibt Wörterlisten, Schalter und Regeln in die Einstellungen.
pub fn save_settings(sh: &mut Shared) {
    let o = lang::spell_opts();
    let mut off: Vec<String> = grammar::disabled_rules().into_iter().collect();
    off.sort();
    sh.settings.extra.insert("writer_words".into(), serde_json::json!(lang::user_words()));
    sh.settings.extra.insert(
        "writer_spell".into(),
        serde_json::json!({
            "check_caps": o.check_caps, "check_numbers": o.check_numbers, "ignore_upper": o.ignore_upper,
            "grammar": grammar::enabled(), "rules_off": off, "exceptions": lang::exception_words(),
        }),
    );
    let _ = sh.settings.save(&*sh.platform);
}

// ---------------------------------------------------------------- Suche

#[derive(Clone)]
enum Kind {
    Spell,
    Gram(grammar::Issue),
}

/// Ein Fund: unbekanntes Wort oder Grammatikhinweis.
#[derive(Clone)]
struct Miss {
    a: Pos,
    b: Pos,
    word: String,
    /// Satz um die Stelle: (davor, danach).
    around: (String, String),
    kind: Kind,
    /// Sprachkennung der Stelle.
    tag: String,
    scope: lang::Scope,
}

/// Sucht ab (Rang, Zeichen) bis vor Rang `to` den nächsten Fund.
fn scan(d: &Doc, order: &[(u32, usize)], from: (usize, usize), to: usize) -> Option<Miss> {
    for ri in from.0..to.min(order.len()) {
        let (s, b) = order[ri];
        let Some(p) = d.story(s).para(b) else { continue };
        let text = p.text();
        if text.trim().is_empty() {
            continue;
        }
        let pos0 = Pos::new(s, b, 0);
        let spans = ldoc::para_scopes(d, pos0);
        let chars: Vec<char> = text.chars().collect();
        // Funde dieses Absatzes: (Start, Ende, Art)
        let mut hits: Vec<(usize, usize, Kind)> = lang::misspelled_in(&text, &|i| ldoc::scope_in(&spans, i)).into_iter().map(|(x, y)| (x, y, Kind::Spell)).collect();
        let first_alpha = chars.iter().position(|c| c.is_alphabetic()).unwrap_or(0);
        if let lang::Scope::Lang(l) = ldoc::scope_in(&spans, first_alpha) {
            hits.extend(grammar::check(&text, l).into_iter().map(|i| (i.start, i.end, Kind::Gram(i))));
        }
        hits.sort_by_key(|h| (h.0, h.1));
        for (x, y, kind) in hits {
            if ri == from.0 && x < from.1 {
                continue;
            }
            let y = y.min(chars.len());
            if x >= y {
                continue;
            }
            let word: String = chars[x..y].iter().collect();
            if word.contains(OBJ) {
                continue;
            }
            // Satz: bis zum vorigen und nächsten Satzzeichen, höchstens etwa 90 Zeichen je Seite
            let mut l = x;
            while l > 0 && x - l < 90 && !matches!(chars[l - 1], '.' | '!' | '?' | '\n') {
                l -= 1;
            }
            let mut r = y;
            while r < chars.len() && r - y < 90 && !matches!(chars[r], '.' | '!' | '?' | '\n') {
                r += 1;
            }
            if r < chars.len() && matches!(chars[r], '.' | '!' | '?') {
                r += 1;
            }
            let pre: String = chars[l..x].iter().filter(|ch| **ch != OBJ).collect();
            let post: String = chars[y..r].iter().filter(|ch| **ch != OBJ).collect();
            let tag = ldoc::tag_at(d, Pos::new(s, b, x));
            let scope = lang::Scope::from_tag(&tag);
            return Some(Miss { a: Pos::new(s, b, x), b: Pos::new(s, b, y), word, around: (pre.trim_start().to_string(), post), kind, tag, scope });
        }
    }
    None
}

const TABS: &[&str] = &["Prüfen", "Optionen", "Wörterbuch", "Grammatikregeln"];

/// Dialog „Rechtschreibung und Grammatik“.
pub struct SpellDlg {
    cur: Option<Miss>,
    sugg: Vec<String>,
    sel: usize,
    edit: String,
    wrapped: bool,
    fixed: usize,
    msg: String,
    tab: usize,
    explain: bool,
    user_sel: usize,
    exc_sel: usize,
    new_user: String,
    new_exc: String,
}

impl SpellDlg {
    /// Lädt die Einstellungen und sucht ab der Schreibmarke den ersten Fund.
    pub fn new(w: &mut Writer, sh: &mut Shared) -> Self {
        load_settings(sh);
        let mut d = SpellDlg { cur: None, sugg: Vec::new(), sel: 0, edit: String::new(), wrapped: false, fixed: 0, msg: String::new(), tab: 0, explain: false, user_sel: 0, exc_sel: 0, new_user: String::new(), new_exc: String::new() };
        let from = w.sel().0;
        d.next(w, from);
        d
    }

    /// Springt zum nächsten Fund ab `from` (am Ende einmal von vorn).
    fn next(&mut self, w: &mut Writer, from: Pos) {
        let order = w.d.reading_order();
        let rank = order.iter().position(|x| *x == (from.s, from.b)).unwrap_or(0);
        let mut hit = scan(&w.d, &order, (rank, from.o), order.len());
        if hit.is_none() && !self.wrapped {
            self.wrapped = true;
            hit = scan(&w.d, &order, (0, 0), rank + 1);
        }
        self.explain = false;
        match hit {
            Some(m) => {
                w.select(m.a, m.b);
                w.reveal = true;
                match &m.kind {
                    Kind::Spell => {
                        self.sugg = lang::suggest_in(&m.word, 8, m.scope);
                        self.edit = self.sugg.first().cloned().unwrap_or_else(|| m.word.clone());
                    }
                    Kind::Gram(i) => {
                        let text = w.d.para(m.a).map(|p| p.text()).unwrap_or_default();
                        self.sugg = i.suggestion(&text).into_iter().collect();
                        self.edit = i.fix.as_ref().map(|f| f.text.clone()).unwrap_or_default();
                    }
                }
                self.sel = 0;
                self.cur = Some(m);
            }
            None => {
                self.cur = None;
                self.sugg.clear();
                self.edit.clear();
            }
        }
    }

    /// Steht der Fund noch an seiner Stelle?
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
            // Die AutoKorrektur soll die gewählte Schreibweise nicht noch einmal verändern.
            let ac = std::mem::replace(&mut w.view.auto_correct, false);
            w.type_text(&self.edit, now);
            w.view.auto_correct = ac;
            self.fixed += 1;
            let from = w.cur;
            self.next(w, from);
        } else {
            self.next(w, m.a);
        }
    }

    /// Übernimmt den Korrekturvorschlag einer Grammatikregel.
    fn apply_grammar(&mut self, w: &mut Writer, sh: &mut Shared) {
        let Some(m) = self.cur.clone() else { return };
        let Kind::Gram(i) = &m.kind else { return };
        let Some(f) = i.fix.clone() else { return };
        if w.read_only() {
            sh.toast("Das Dokument ist schreibgeschützt.");
            return;
        }
        if !Self::still_there(w, &m) {
            self.next(w, m.a);
            return;
        }
        let (a, b) = (Pos::new(m.a.s, m.a.b, f.start), Pos::new(m.a.s, m.a.b, f.end));
        w.apply(sh.now, |d| {
            let at = d.para(a).map(|p| p.attr_at(a.o)).unwrap_or_default();
            let p = edit::delete(d, a, b);
            if !f.text.is_empty() {
                edit::insert_text(d, p, &f.text, &at);
            }
        });
        self.fixed += 1;
        self.next(w, Pos::new(m.a.s, m.a.b, f.start.min(m.a.o)));
    }
}

/// Zeile mit Liste, Löschen- und Hinzufügen-Knopf; `true`, wenn sich die Liste geändert hat.
fn word_list(ui: &mut egui::Ui, id: &str, items: &[String], sel: &mut usize, input: &mut String, hint: &str) -> (Option<String>, Option<String>) {
    let (mut add, mut del) = (None, None);
    if *sel >= items.len() {
        *sel = items.len().saturating_sub(1);
    }
    widgets::list_box(ui, id, items, sel, 110.0);
    widgets::text(ui, input, hint);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = sp::S;
        if btn(ui, "Hinzufügen", false, !input.trim().is_empty()) {
            add = Some(input.trim().to_string());
            input.clear();
        }
        if btn(ui, "Löschen", false, *sel < items.len()) {
            del = items.get(*sel).cloned();
        }
    });
    (add, del)
}

impl Dialog for SpellDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ro = w.read_only();
        let mut act = None;
        let mut save = false;
        let closed = float(ctx, "spelling", "Rechtschreibung und Grammatik", 460.0, |ui| {
            widgets::tabs(ui, &mut self.tab, TABS);
            match self.tab {
                1 => {
                    let mut o = lang::spell_opts();
                    let before = o.clone();
                    widgets::group(ui, "Rechtschreibung", |ui| {
                        widgets::check(ui, &mut o.check_caps, "Großschreibung prüfen (Satzanfang, Großbuchstaben im Wort)");
                        widgets::check(ui, &mut o.check_numbers, "Wörter mit Zahlen prüfen");
                        widgets::check(ui, &mut o.ignore_upper, "Wörter in GROSSBUCHSTABEN ignorieren");
                    });
                    if o != before {
                        lang::set_spell_opts(o);
                        save = true;
                    }
                    let mut g = grammar::enabled();
                    widgets::group(ui, "Grammatik", |ui| {
                        if widgets::check(ui, &mut g, "Grammatik prüfen (blaue Wellenlinie, Deutsch und Englisch)") {
                            grammar::set_enabled(g);
                            save = true;
                        }
                        widgets::hint(ui, "Einzelne Regeln schaltest du im Reiter „Grammatikregeln“ ein oder aus.");
                    });
                    widgets::hint(ui, "Die Sprache gilt je Textstelle (Extras ▸ Sprache). Texte in „Keine Sprache“ und in Sprachen ohne Wörterbuch werden nicht geprüft. Für Französisch, Spanisch, Italienisch, Niederländisch und Portugiesisch gibt es nur eine Grundwortliste: gemeldet werden nur unmögliche Wörter.");
                    return;
                }
                2 => {
                    let users = lang::user_words();
                    widgets::group(ui, "Benutzerwörterbuch (gelten als richtig)", |ui| {
                        let (add, del) = word_list(ui, "spell-users", &users, &mut self.user_sel, &mut self.new_user, "Neues Wort");
                        if let Some(a) = add {
                            lang::add_user_word(&a);
                            save = true;
                        }
                        if let Some(d) = del {
                            lang::remove_user_word(&d);
                            save = true;
                        }
                    });
                    let exc = lang::exception_words();
                    widgets::group(ui, "Ausnahmen (gelten immer als falsch)", |ui| {
                        let (add, del) = word_list(ui, "spell-exc", &exc, &mut self.exc_sel, &mut self.new_exc, "Wort, das nie richtig sein soll");
                        if let Some(a) = add {
                            lang::add_exception_word(&a);
                            save = true;
                        }
                        if let Some(d) = del {
                            lang::remove_exception_word(&d);
                            save = true;
                        }
                    });
                    let ign = lang::ignored_words();
                    ui.horizontal(|ui| {
                        dim(ui, &format!("{} Wörter in dieser Sitzung ignoriert", ign.len()));
                        if btn(ui, "Zurücksetzen", false, !ign.is_empty()) {
                            lang::clear_ignored();
                        }
                    });
                    return;
                }
                3 => {
                    let lang_name = |f: grammar::For| match f {
                        grammar::For::De => "Deutsch",
                        grammar::For::En => "Englisch",
                        grammar::For::Both => "Deutsch und Englisch",
                    };
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for r in grammar::RULES {
                            let mut on = grammar::rule_enabled(r.id);
                            if widgets::check(ui, &mut on, &format!("{} ({})", r.name, lang_name(r.lang))) {
                                grammar::set_rule_enabled(r.id, on);
                                save = true;
                            }
                        }
                    });
                    widgets::hint(ui, "Die Regeln sind Faustregeln. „Wortwiederholung in Folgesätzen“ ist ein Stilhinweis und standardmäßig aus.");
                    return;
                }
                _ => {}
            }
            let Some(m) = self.cur.clone() else {
                let t = if self.fixed > 0 { format!("Die Prüfung ist fertig. {} Änderungen.", self.fixed) } else { "Die Prüfung ist fertig. Alles in Ordnung.".to_string() };
                ui.label(RichText::new(t).size(fs::BODY).color(c(pal().text)));
                return;
            };
            let gram = matches!(m.kind, Kind::Gram(_));
            let mark = if gram { egui::Color32::from_rgb(70, 130, 240) } else { c(pal().danger_text) };
            if let Kind::Gram(i) = &m.kind {
                let name = grammar::rule(i.rule).map_or("Grammatik", |r| r.name);
                dim(ui, &format!("Grammatik: {name}"));
            } else {
                dim(ui, "Nicht im Wörterbuch");
            }
            let font = egui::FontId::proportional(fs::BODY);
            let mut job = egui::text::LayoutJob::default();
            let plain = egui::TextFormat { font_id: font.clone(), color: c(pal().text), ..Default::default() };
            let red = egui::TextFormat { font_id: font, color: mark, underline: egui::Stroke::new(1.5, mark), ..Default::default() };
            job.append(&m.around.0, 0.0, plain.clone());
            job.append(&m.word, 0.0, red);
            job.append(&m.around.1, 0.0, plain);
            egui::Frame::new().fill(c(pal().sunken)).corner_radius(8).inner_margin(egui::Margin::same(10)).stroke(egui::Stroke::new(1.0, c(pal().line))).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(job).wrap());
            });
            if let Kind::Gram(i) = &m.kind {
                ui.label(RichText::new(&i.msg).size(fs::BODY).color(c(pal().text)));
                if self.explain {
                    if let Some(r) = grammar::rule(i.rule) {
                        widgets::hint(ui, r.explain);
                    }
                }
                if let Some(s) = self.sugg.first() {
                    widgets::row(ui, "Vorschlag", |ui| dim(ui, s));
                } else {
                    widgets::hint(ui, "Zu diesem Hinweis gibt es keinen automatischen Vorschlag. Ändere den Text selbst im Dokument.");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = sp::S;
                    if btn(ui, "Vorschlag übernehmen", true, !ro && i.fix.is_some()) {
                        act = Some(5);
                    }
                    if btn(ui, "Einmal ignorieren", false, true) {
                        act = Some(0);
                    }
                    if btn(ui, "Regel ignorieren", false, true) {
                        act = Some(6);
                    }
                    if btn(ui, "Erklärung", false, true) {
                        act = Some(7);
                    }
                });
            } else {
                widgets::row(ui, "Ändern in", |ui| widgets::text(ui, &mut self.edit, "Richtige Schreibweise"));
                dim(ui, "Vorschläge");
                if self.sugg.is_empty() {
                    let hint = if !m.scope.eq(&lang::Scope::Auto) && matches!(m.scope, lang::Scope::Lang(l) if !l.has_dictionary()) { "Keine Vorschläge (für diese Sprache gibt es nur eine Grundwortliste). Schreibe die richtige Form oben in „Ändern in“." } else { "Keine Vorschläge. Schreibe die richtige Form oben in „Ändern in“." };
                    widgets::hint(ui, hint);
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
                // Sprache der Stelle: Wahl setzt die Sprache dieses Wortes
                let mut code = if m.tag.is_empty() { String::new() } else { m.tag.clone() };
                let shown = match m.scope {
                    lang::Scope::Lang(l) => l.name().to_string(),
                    lang::Scope::Auto => "Deutsch und Englisch (automatisch)".to_string(),
                    lang::Scope::Skip => "Keine Prüfung".to_string(),
                };
                widgets::row(ui, "Sprache", |ui| {
                    ui.vertical(|ui| {
                        if crate::ui::ownwrite::dialogs::format::lang_combo(ui, "spell-lang", &mut code) {
                            act = Some(8);
                            self.msg = code.clone();
                        }
                        dim(ui, &format!("Geprüft als: {shown}"));
                    });
                });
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
                    if btn(ui, "AutoKorrektur", false, self.edit != m.word && !self.edit.is_empty()) {
                        act = Some(9);
                    }
                    if btn(ui, "Optionen…", false, true) {
                        self.tab = 1;
                    }
                });
            }
            if !self.msg.is_empty() && act != Some(8) {
                dim(ui, &self.msg);
            }
        });
        if act.is_some() && act != Some(8) {
            self.msg.clear();
        }
        if let Some(m) = self.cur.clone() {
            match act {
                Some(0) => self.next(w, m.b),
                Some(1) => {
                    lang::ignore_word(&m.word);
                    w.relayout();
                    self.next(w, m.b);
                }
                Some(2) => {
                    lang::add_user_word(&m.word);
                    save = true;
                    self.msg = format!("„{}“ ist jetzt im Wörterbuch.", m.word);
                    self.next(w, m.b);
                }
                Some(3) => self.change(w, sh, false),
                Some(4) => self.change(w, sh, true),
                Some(5) => self.apply_grammar(w, sh),
                Some(6) => {
                    if let Kind::Gram(i) = &m.kind {
                        grammar::set_rule_enabled(i.rule, false);
                        save = true;
                        self.msg = format!("Die Regel „{}“ ist ausgeschaltet (Reiter „Grammatikregeln“).", grammar::rule(i.rule).map_or("", |r| r.name));
                    }
                    self.next(w, m.b);
                }
                Some(7) => self.explain = !self.explain,
                Some(8) => {
                    // Sprache der Stelle ändern und diese Stelle neu prüfen
                    let code = std::mem::take(&mut self.msg);
                    if !ro && !code.is_empty() {
                        w.select(m.a, m.b);
                        w.set_char(&owndraw_core::ownwrite::CharProps { lang: Some(code), ..Default::default() }, sh.now);
                        self.next(w, m.a);
                    }
                }
                Some(9) => {
                    // Paar in die Ersetzungstabelle der Sprache übernehmen
                    let edit = self.edit.clone();
                    crate::ui::ownwrite::dialogs::format::add_autocorrect(sh, &m.tag, &m.word, &edit);
                    w.ac_user = None;
                    self.msg = format!("„{}“ wird künftig zu „{}“ korrigiert.", m.word, edit);
                }
                _ => {}
            }
        }
        if save {
            save_settings(sh);
            w.relayout();
        }
        !closed
    }
}

/// Synonyme für das Wort an der Schreibmarke (Menü- und Dialoghilfe).
pub fn synonyms_at(w: &Writer) -> Option<(Pos, Pos, String, thes::Entry)> {
    let (a, b) = owndraw_core::ownwrite::nav::word_at(&w.d, w.cur);
    if a.s != b.s || a.b != b.b || a.o >= b.o {
        return None;
    }
    let word = edit::text_of(&w.d, a, b).trim().to_string();
    if word.is_empty() || word.contains(OBJ) {
        return None;
    }
    let l = match lang::Scope::from_tag(&ldoc::tag_at(&w.d, a)) {
        lang::Scope::Lang(l) => l,
        lang::Scope::Auto => lang::Lang::De,
        lang::Scope::Skip => return None,
    };
    let e = thes::lookup(&word, l)?;
    Some((a, b, word, e))
}

// ---------------------------------------------------------------- Thesaurus

/// Dialog „Thesaurus“ (Strg+F7): Synonyme zum Wort an der Schreibmarke, Ersetzen, weitere Wörter nachschlagen.
pub struct ThesaurusDlg {
    /// Ersetzbares Wort im Dokument (leer = nur Nachschlagen).
    target: Option<(Pos, Pos)>,
    word: String,
    lang: lang::Lang,
    entry: Option<thes::Entry>,
    group: usize,
    sel: usize,
    replace: String,
    history: Vec<String>,
    searched: bool,
}

impl ThesaurusDlg {
    /// Nimmt das Wort an der Schreibmarke (oder die Auswahl) als Suchwort.
    pub fn new(w: &Writer) -> Self {
        let (a, b) = if w.has_text_sel() { w.sel() } else { owndraw_core::ownwrite::nav::word_at(&w.d, w.cur) };
        let ok = a.s == b.s && a.b == b.b && a.o < b.o;
        let word = if ok { edit::text_of(&w.d, a, b).trim().to_string() } else { String::new() };
        let l = match lang::Scope::from_tag(&ldoc::tag_at(&w.d, a)) {
            lang::Scope::Lang(l) if thes::available(l) => l,
            _ => lang::Lang::De,
        };
        let mut d = ThesaurusDlg { target: ok.then_some((a, b)), word, lang: l, entry: None, group: 0, sel: 0, replace: String::new(), history: Vec::new(), searched: false };
        d.lookup();
        d
    }

    fn lookup(&mut self) {
        self.searched = true;
        self.entry = thes::lookup(&self.word, self.lang);
        self.group = 0;
        self.sel = 0;
        self.replace = self.entry.as_ref().and_then(|e| e.groups.first()).and_then(|g| g.words.first()).cloned().unwrap_or_default();
    }
}

impl Dialog for ThesaurusDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ro = w.read_only();
        let mut look: Option<String> = None;
        let mut do_replace = false;
        let mut lang_changed = false;
        let closed = float(ctx, "thesaurus", "Thesaurus", 440.0, |ui| {
            widgets::row(ui, "Nachschlagen", |ui| {
                ui.horizontal(|ui| {
                    widgets::text(ui, &mut self.word, "Wort eingeben");
                    if btn(ui, "Suchen", true, !self.word.trim().is_empty()) {
                        look = Some(self.word.clone());
                    }
                })
                .inner
            });
            let langs = [(lang::Lang::De, "Deutsch"), (lang::Lang::En, "Englisch")];
            widgets::row(ui, "Sprache", |ui| {
                lang_changed = widgets::combo(ui, "thes-lang", &mut self.lang, &langs);
            });
            let Some(e) = self.entry.clone() else {
                if self.searched {
                    widgets::hint(ui, "Zu diesem Wort gibt es keine Synonyme. Der Thesaurus kennt rund tausend häufige deutsche und englische Wörter; gebeugte Formen werden auf die Grundform zurückgeführt.");
                }
                return;
            };
            if e.lemma.to_lowercase() != self.word.trim().to_lowercase() {
                dim(ui, &format!("Grundform: {}", e.lemma));
            }
            dim(ui, "Bedeutung");
            let metas: Vec<String> = e.groups.iter().map(|g| g.meaning.clone()).collect();
            if widgets::list_box(ui, "thes-groups", &metas, &mut self.group, 90.0).0 {
                self.sel = 0;
                self.replace = e.groups.get(self.group).and_then(|g| g.words.first()).cloned().unwrap_or_default();
            }
            dim(ui, "Synonyme (Doppelklick schlägt das Wort nach)");
            if let Some(g) = e.groups.get(self.group) {
                let (ch, dbl) = widgets::list_box(ui, "thes-words", &g.words, &mut self.sel, 140.0);
                if ch || dbl {
                    if let Some(x) = g.words.get(self.sel) {
                        self.replace = x.clone();
                        if dbl {
                            look = Some(x.clone());
                        }
                    }
                }
            }
            widgets::row(ui, "Ersetzen durch", |ui| widgets::text(ui, &mut self.replace, "Synonym"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Ersetzen", true, !ro && self.target.is_some() && !self.replace.trim().is_empty()) {
                    do_replace = true;
                }
                if btn(ui, "Zurück", false, !self.history.is_empty()) {
                    look = self.history.pop();
                    if look.is_some() {
                        // nicht erneut in den Verlauf aufnehmen
                        self.searched = true;
                    }
                }
            });
        });
        if lang_changed {
            self.lookup();
        }
        if let Some(x) = look {
            if x != self.word && !self.word.trim().is_empty() {
                self.history.push(self.word.clone());
            }
            self.word = x;
            self.lookup();
        }
        if do_replace {
            if let Some((a, b)) = self.target {
                let orig = edit::text_of(&w.d, a, b);
                let text = thes::fit_case(orig.trim(), self.replace.trim());
                w.select(a, b);
                let ac = std::mem::replace(&mut w.view.auto_correct, false);
                w.type_text(&text, sh.now);
                w.view.auto_correct = ac;
                let end = w.cur;
                self.target = Some((a, end));
                self.word = text;
                self.lookup();
            }
        }
        !closed
    }
}

/// Erklärung einer Grammatikregel (aus dem Kontextmenü).
pub struct GrammarInfoDlg {
    pub rule: &'static str,
}

impl Dialog for GrammarInfoDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, _sh: &mut Shared) -> bool {
        let r = grammar::rule(self.rule);
        let closed = float(ctx, "grammar-info", "Erklärung", 400.0, |ui| {
            if let Some(r) = r {
                ui.label(RichText::new(r.name).size(fs::BODY).strong().color(c(pal().text)));
                ui.label(RichText::new(r.explain).size(fs::BODY).color(c(pal().text)));
            }
        });
        !closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::lang::Scope;

    fn doc(text: &str, lang: &str) -> Doc {
        let mut d = Doc::default();
        d.set.lang = lang.into();
        if let Some(p) = d.para_mut(Pos::new(owndraw_core::ownwrite::BODY, 0, 0)) {
            p.runs = vec![owndraw_core::ownwrite::Run::new(text, Default::default())];
        }
        d
    }

    #[test]
    fn suche_beachtet_sprache_und_grammatik() {
        // Deutscher Text: unbekanntes Wort und Grammatikfehler
        let d = doc("Das ist der der Huas.", "de-DE");
        let order = d.reading_order();
        let m = scan(&d, &order, (0, 0), order.len()).expect("Fund");
        assert!(matches!(m.kind, Kind::Gram(_)), "Doppeltes Wort steht vor dem Tippfehler");
        let m2 = scan(&d, &order, (0, m.b.o), order.len()).expect("zweiter Fund");
        assert!(matches!(m2.kind, Kind::Spell) && m2.word == "Huas");
        assert!(matches!(m2.scope, Scope::Lang(lang::Lang::De)));
        // keine Sprache: nichts gefunden
        let d = doc("Das ist der der Huas.", "zxx");
        let order = d.reading_order();
        assert!(scan(&d, &order, (0, 0), order.len()).is_none());
        // Sprache ohne Wörterbuch (Polnisch): nichts gefunden
        let d = doc("Zażółć gęślą jaźń der der", "pl-PL");
        let order = d.reading_order();
        assert!(scan(&d, &order, (0, 0), order.len()).is_none());
    }

    #[test]
    fn synonyme_am_wort() {
        let d = doc("Das geht schnell.", "de-DE");
        let mut dd = owndraw_core::doc::Document::new_text("t");
        dd.text = Some(d.to_json());
        let mut w = Writer::open(dd, None);
        let mut p = w.cur;
        p.o = 12;
        w.cur = p;
        let (_, _, word, e) = synonyms_at(&w).expect("Synonyme");
        assert_eq!(word, "schnell");
        assert!(e.groups[0].words.iter().any(|x| x == "rasch"));
    }
}
