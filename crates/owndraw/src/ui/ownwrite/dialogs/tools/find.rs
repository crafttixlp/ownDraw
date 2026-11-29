//! „Suchen und Ersetzen“: bleibt offen, arbeitet live am Suchzustand des Writers (`w.find`).

use super::*;
use owndraw_core::ownwrite::find as core_find;

/// Dialog „Suchen und Ersetzen“.
pub struct ReplaceDlg {
    back: bool,
    sel_only: bool,
    use_style: bool,
    style: String,
    msg: String,
    focus: bool,
}

impl ReplaceDlg {
    /// Übernimmt eine markierte Zeile als Suchtext.
    pub fn new(w: &mut Writer) -> Self {
        if w.has_text_sel() {
            let t = w.sel_text();
            if !t.contains('\n') && t.chars().count() <= 80 {
                w.find.q = t;
            }
        }
        let style = w.find.o.para_style.clone().or_else(|| w.d.styles.para.first().map(|s| s.name.clone())).unwrap_or_default();
        ReplaceDlg { back: false, sel_only: w.find.o.range.is_some(), use_style: w.find.o.para_style.is_some(), style, msg: String::new(), focus: true }
    }
}

impl Dialog for ReplaceDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let now = sh.now;
        let ro = w.read_only();
        let has_sel = w.has_text_sel();
        let styles: Vec<String> = w.d.styles.para.iter().map(|s| s.name.clone()).collect();
        !float(ctx, "replace", "Suchen und ersetzen", 420.0, |ui| {
            let mut enter = false;
            widgets::row(ui, "Suchen nach", |ui| {
                let r = widgets::text(ui, &mut w.find.q, "Suchtext");
                if self.focus {
                    r.request_focus();
                    self.focus = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    enter = true;
                    r.request_focus();
                }
            });
            widgets::row(ui, "Ersetzen durch", |ui| {
                widgets::text(ui, &mut w.find.with, "Ersatztext");
            });
            widgets::group(ui, "Optionen", |ui| {
                widgets::check(ui, &mut w.find.o.case, "Groß-/Kleinschreibung beachten");
                widgets::check(ui, &mut w.find.o.whole_word, "Nur ganze Wörter");
                widgets::check(ui, &mut w.find.o.regex, "Regulärer Ausdruck");
                if w.find.o.regex && !core_find::regex_ok(&w.find.q) {
                    ui.label(RichText::new("Dieser Ausdruck ist ungültig.").size(fs::SMALL).color(c(pal().danger_text)));
                }
                widgets::check(ui, &mut self.back, "Rückwärts suchen");
                let mut so = self.sel_only;
                ui.add_enabled_ui(has_sel || so, |ui| {
                    if widgets::check(ui, &mut so, "Nur in der Auswahl") {
                        self.sel_only = so;
                        w.find.o.range = if so { Some(w.sel()) } else { None };
                    }
                });
                widgets::check(ui, &mut w.find.o.all_stories, "Auch in Kommentaren, Noten, Kopf- und Fußzeilen");
                ui.horizontal(|ui| {
                    widgets::check(ui, &mut self.use_style, "Nur Absätze mit Vorlage");
                    ui.add_enabled_ui(self.use_style, |ui| widgets::combo_str(ui, "find-style", &mut self.style, &styles, 0.0));
                });
                w.find.o.para_style = self.use_style.then(|| self.style.clone());
                widgets::hint(ui, "Mit leerem Suchtext und gewählter Vorlage findest du ganze Absätze dieser Vorlage. Suchen nach Schrift-Formaten (fett, kursiv, Farbe) ist noch nicht möglich.");
            });
            w.update_find();
            let n = w.find.hits.len();
            let status = if w.find.q.is_empty() && w.find.o.para_style.is_none() {
                "Gib einen Suchtext ein.".to_string()
            } else if n == 0 {
                "Kein Treffer".to_string()
            } else {
                let at = w.find.hits.iter().position(|h| *h == w.sel()).map(|i| i + 1);
                match at {
                    Some(i) => format!("Treffer {i} von {n}"),
                    None => format!("{n} Treffer"),
                }
            };
            ui.label(RichText::new(if self.msg.is_empty() { status } else { self.msg.clone() }).size(fs::BODY).strong().color(c(pal().text)));
            let dir = if self.back { -1 } else { 1 };
            let mut act = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Vorheriges", false, n > 0) {
                    act = Some(0);
                }
                if btn(ui, "Nächstes", true, n > 0) || (enter && n > 0) {
                    act = Some(1);
                }
                if btn(ui, "Alle suchen", false, n > 0) {
                    act = Some(2);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Ersetzen", false, n > 0 && !ro) {
                    act = Some(3);
                }
                if btn(ui, "Alle ersetzen", false, n > 0 && !ro) {
                    act = Some(4);
                }
            });
            self.msg.clear();
            match act {
                Some(0) => {
                    w.find_step(-dir);
                }
                Some(1) => {
                    w.find_step(dir);
                }
                Some(2) => {
                    w.find_step(1);
                    self.msg = format!("{n} Treffer gefunden");
                }
                Some(3) => {
                    w.replace_one(now);
                    w.update_find();
                    self.msg = if w.find.hits.is_empty() { "Alles ersetzt".into() } else { "Ersetzt".into() };
                }
                Some(4) => {
                    let k = w.replace_all(now);
                    w.find.o.range = None;
                    self.sel_only = false;
                    self.msg = if k == 1 { "1 Ersetzung".into() } else { format!("{k} Ersetzungen") };
                    sh.toast(&self.msg);
                }
                _ => {}
            }
        })
    }
}
