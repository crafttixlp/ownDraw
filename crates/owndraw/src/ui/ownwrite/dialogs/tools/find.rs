//! „Suchen und Ersetzen“: bleibt offen, arbeitet live am Suchzustand des Writers (`w.find`).

use super::*;
use owndraw_core::ownwrite::find as core_find;
use owndraw_core::ownwrite::{CharProps, LineKind};

/// Dialog „Suchen und Ersetzen“.
pub struct ReplaceDlg {
    back: bool,
    sel_only: bool,
    use_style: bool,
    style: String,
    msg: String,
    focus: bool,
    /// Ähnlichkeitssuche an, Abstand.
    sim_on: bool,
    sim: i32,
    /// Format als Suchbedingung: Schriftname, Größe.
    font: String,
    size_on: bool,
    size: f32,
    /// Format beim Ersetzen.
    rep_on: bool,
    rep: CharProps,
    rep_bold: Option<bool>,
    rep_italic: Option<bool>,
    rep_underline: Option<bool>,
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
        let o = &w.find.o;
        ReplaceDlg {
            back: false,
            sel_only: o.range.is_some(),
            use_style: o.para_style.is_some(),
            style,
            msg: String::new(),
            focus: true,
            sim_on: o.similar.is_some_and(|n| n > 0),
            sim: o.similar.unwrap_or(1).clamp(1, 9) as i32,
            font: o.attrs.font.clone().unwrap_or_default(),
            size_on: o.attrs.size.is_some(),
            size: o.attrs.size.unwrap_or(12.0),
            rep_on: o.replace_fmt.is_some(),
            rep: o.replace_fmt.clone().unwrap_or_default(),
            rep_bold: o.replace_fmt.as_ref().and_then(|f| f.bold),
            rep_italic: o.replace_fmt.as_ref().and_then(|f| f.italic),
            rep_underline: o.replace_fmt.as_ref().and_then(|f| f.underline).map(|u| u != LineKind::None),
        }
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
                ui.add_enabled_ui(!w.find.o.regex, |ui| widgets::check(ui, &mut w.find.o.wildcards, "Platzhalter: * für beliebig viele, ? für ein Zeichen"));
                ui.horizontal(|ui| {
                    widgets::check(ui, &mut self.sim_on, "Ähnlichkeitssuche, bis zu");
                    ui.add_enabled_ui(self.sim_on, |ui| widgets::int(ui, &mut self.sim, 1..=9));
                    dim(ui, "Abweichungen");
                });
                w.find.o.similar = self.sim_on.then_some(self.sim.clamp(1, 9) as usize);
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
                widgets::hint(ui, "Mit leerem Suchtext und gewählter Vorlage findest du ganze Absätze dieser Vorlage. Mit leerem Suchtext und einem Format unten findest du alle Stellen mit diesem Format.");
            });
            ui.collapsing("Nur Text mit diesem Format", |ui| {
                widgets::tri(ui, &mut w.find.o.attrs.bold, "Fett");
                widgets::tri(ui, &mut w.find.o.attrs.italic, "Kursiv");
                widgets::tri(ui, &mut w.find.o.attrs.underline, "Unterstrichen");
                widgets::tri(ui, &mut w.find.o.attrs.strike, "Durchgestrichen");
                widgets::row(ui, "Schrift", |ui| widgets::text(ui, &mut self.font, "beliebig"));
                w.find.o.attrs.font = Some(self.font.trim().to_string()).filter(|f| !f.is_empty());
                ui.horizontal(|ui| {
                    widgets::check(ui, &mut self.size_on, "Größe");
                    ui.add_enabled_ui(self.size_on, |ui| widgets::num(ui, &mut self.size, 4.0..=200.0, 0.5, 1, " pt"));
                });
                w.find.o.attrs.size = self.size_on.then_some(self.size);
                widgets::row(ui, "Schriftfarbe", |ui| widgets::color_btn(ui, "find-color", &mut w.find.o.attrs.color, "Beliebig"));
                widgets::row(ui, "Hervorhebung", |ui| widgets::color_btn(ui, "find-hl", &mut w.find.o.attrs.highlight, "Beliebig"));
            });
            ui.collapsing("Beim Ersetzen formatieren", |ui| {
                widgets::check(ui, &mut self.rep_on, "Treffer zusätzlich formatieren");
                ui.add_enabled_ui(self.rep_on, |ui| {
                    widgets::tri(ui, &mut self.rep_bold, "Fett");
                    widgets::tri(ui, &mut self.rep_italic, "Kursiv");
                    widgets::tri(ui, &mut self.rep_underline, "Unterstrichen");
                    widgets::row(ui, "Schriftfarbe", |ui| widgets::color_btn(ui, "rep-color", &mut self.rep.color, "Unverändert"));
                    widgets::row(ui, "Hervorhebung", |ui| widgets::color_btn(ui, "rep-hl", &mut self.rep.highlight, "Unverändert"));
                });
                widgets::hint(ui, "Mit leerem Ersatztext wird nur das Format geändert, der Text bleibt.");
            });
            w.find.o.replace_fmt = self.rep_on.then(|| CharProps { bold: self.rep_bold, italic: self.rep_italic, underline: self.rep_underline.map(|u| if u { LineKind::Single } else { LineKind::None }), ..self.rep.clone() });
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
            // Treffer in Kommentartexten (Springen zum Kommentar)
            if !w.find.q.is_empty() {
                let cm = core_find::find_comments(&w.d, &w.find.q, &w.find.o);
                if !cm.is_empty() {
                    ui.collapsing(format!("Kommentare mit Treffer ({})", cm.len()), |ui| {
                        for id in cm.iter().take(30) {
                            let Some(c) = w.d.comments.iter().find(|c| c.id == *id) else { continue };
                            let label = format!("{}: {}", c.author, owndraw_core::ownwrite::richtext::plain(&c.text).chars().take(48).collect::<String>());
                            if ui.add(egui::Button::new(RichText::new(label).size(fs::SMALL)).frame(false)).on_hover_text("Zum Kommentar springen").clicked() {
                                if let Some((a, b)) = owndraw_core::ownwrite::notes::comment_range(&w.d, *id) {
                                    w.select(a, b);
                                }
                            }
                        }
                    });
                }
            }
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
                    // alle Treffer markieren, der erste ist die Auswahl
                    w.find_step(1);
                    w.find.mark_all = true;
                    w.zu.extra = w.find.hits.clone();
                    w.zu.block = None;
                    self.msg = format!("{n} Treffer gefunden und markiert");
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
