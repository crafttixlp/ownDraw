//! Seitenleisten „Barrierefreiheit“, „Änderungen“ und „Design“.

use super::super::dialogs::tools::{issue_row, jump};
use super::super::{widgets, Edit, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{RichText, Ui};
use owndraw_core::ownwrite::access::{self, Issue};
use owndraw_core::ownwrite::track::{self, Change, ChangeKind, Which};

fn dim(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(fs::SMALL).color(c(pal().dim)));
}

/// Barrierefreiheit: Befunde des Dokuments mit „Gehe zu“ und „Beheben“.
pub fn show_access(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let id = ui.scope_id().with("w-access");
    let cached: Option<(u64, Vec<Issue>)> = ui.data(|d| d.get_temp(id));
    let (rev, issues) = match cached {
        Some(c) if c.0 == w.rev => c,
        _ => (w.rev, access::check(&w.d)),
    };
    ui.data_mut(|d| d.insert_temp(id, (rev, issues.clone())));
    let tid = id.with("input");
    let mut input: String = ui.data(|d| d.get_temp(tid)).unwrap_or_default();
    if issues.is_empty() {
        widgets::hint(ui, "Keine Probleme gefunden.");
    } else {
        dim(ui, &format!("{} Hinweise", issues.len()));
    }
    let mut act = None;
    for (n, i) in issues.iter().enumerate().take(60) {
        let (go, fix) = issue_row(ui, i, &mut input);
        if go {
            act = Some((n, false));
        }
        if fix {
            act = Some((n, true));
        }
    }
    if let Some((n, fix)) = act {
        let i = &issues[n];
        jump(w, i.target);
        if fix {
            let inp = std::mem::take(&mut input);
            if !w.apply(sh.now, |d| access::fix(d, i, &inp)) {
                sh.toast("Das lässt sich nicht automatisch beheben.");
            }
            ui.data_mut(|d| d.remove::<(u64, Vec<Issue>)>(id));
        }
    }
    ui.data_mut(|d| d.insert_temp(tid, input));
}

/// Änderungen: Liste aller aufgezeichneten Änderungen mit Annehmen und Ablehnen.
pub fn show_changes(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let all: Vec<Change> = track::changes(&w.d);
    let ro = w.read_only();
    let p = pal();
    dim(ui, &if all.is_empty() { "Keine Änderungen".to_string() } else { format!("{} Änderungen", all.len()) });
    if all.is_empty() {
        widgets::hint(ui, "Schalte „Änderungen aufzeichnen“ ein, dann erscheint hier jede Änderung.");
    }
    let mut act: Option<(usize, u8)> = None;
    for (i, ch) in all.iter().enumerate().take(200) {
        let who = w.d.revs.iter().find(|r| r.id == ch.rev).map(|r| r.author.clone()).unwrap_or_default();
        let (kind, col) = match ch.kind {
            ChangeKind::Ins => ("Eingefügt", p.accent),
            ChangeKind::Del => ("Gelöscht", p.danger_text),
            ChangeKind::Fmt => ("Formatiert", p.dim),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(kind).size(fs::SMALL).strong().color(c(col)));
            ui.label(RichText::new(if who.is_empty() { "–" } else { &who }).size(fs::SMALL).color(c(p.dim)));
        });
        let t = ch.text.replace('\n', " ");
        let t = if t.trim().is_empty() { "(Absatzwechsel oder Format)".to_string() } else { t };
        if ui.add(egui::Label::new(RichText::new(t).size(fs::BODY).color(c(p.text))).truncate().sense(egui::Sense::click())).clicked() {
            act = Some((i, 2));
        }
        ui.horizontal(|ui| {
            if style::outline_btn(ui, "Annehmen", 28.0).clicked() && !ro {
                act = Some((i, 0));
            }
            if style::outline_btn(ui, "Ablehnen", 28.0).clicked() && !ro {
                act = Some((i, 1));
            }
        });
        ui.separator();
    }
    ui.horizontal_wrapped(|ui| {
        if style::primary_btn(ui, "Alle annehmen", 30.0).clicked() && !ro && !all.is_empty() {
            act = Some((usize::MAX, 0));
        }
        if style::outline_btn(ui, "Alle ablehnen", 30.0).clicked() && !ro && !all.is_empty() {
            act = Some((usize::MAX, 1));
        }
    });
    if let Some((i, what)) = act {
        if what == 2 {
            if let Some(ch) = all.get(i) {
                w.select(ch.a, ch.b);
                w.reveal = true;
            }
        } else {
            let now = sh.now;
            w.begin(Edit::Other, now);
            let which = match all.get(i) {
                Some(ch) => Which::Range(ch.a, ch.b),
                None => Which::All,
            };
            if what == 0 {
                track::accept(&mut w.d, which);
            } else {
                track::reject(&mut w.d, which);
            }
            w.changed(now);
        }
    }
}

/// Eine Farbpalette: Name und zwölf Farben (Text 1, Hintergrund 1, Text 2, Hintergrund 2, Akzent 1 bis 6, Link, besuchter Link).
pub struct Palette {
    pub name: &'static str,
    pub colors: [u32; 12],
}

pub const PALETTES: [Palette; 4] = [
    Palette { name: "Büro", colors: [0xFF000000, 0xFFFFFFFF, 0xFF1F3864, 0xFFE7E6E6, 0xFF2F5597, 0xFFC55A11, 0xFF548235, 0xFFBF9000, 0xFF7030A0, 0xFFC00000, 0xFF0563C1, 0xFF954F72] },
    Palette { name: "Meer", colors: [0xFF0B1F2A, 0xFFFFFFFF, 0xFF0E4F6B, 0xFFE3F1F6, 0xFF0E7C9E, 0xFF2BA6B8, 0xFF3C8D6E, 0xFFE0A030, 0xFF5B6FB5, 0xFFB5483C, 0xFF0A66C2, 0xFF7A4E8C] },
    Palette { name: "Natur", colors: [0xFF1E2A1E, 0xFFFFFFFF, 0xFF3B5B2E, 0xFFEEF2E4, 0xFF4F7F3A, 0xFF8AA33A, 0xFFB5782E, 0xFF8C5A3C, 0xFF5E8C86, 0xFFA84B3A, 0xFF2F6F9F, 0xFF7A5F8C] },
    Palette { name: "Grau", colors: [0xFF111111, 0xFFFFFFFF, 0xFF333333, 0xFFEEEEEE, 0xFF404040, 0xFF666666, 0xFF808080, 0xFF999999, 0xFFB3B3B3, 0xFF202020, 0xFF1A4F8B, 0xFF5A4A7A] },
];

/// Wendet Palette und Schriften auf die Vorlagen an: Überschriften in den Akzentfarben, Text in Schrift und Farbe.
pub fn apply_design(d: &mut owndraw_core::ownwrite::Doc, pal: &Palette, heading_font: &str, text_font: &str) {
    let heads = ["Überschrift", "Titel", "Untertitel", "Überschrift 1", "Überschrift 2", "Überschrift 3", "Überschrift 4", "Überschrift 5"];
    for (k, name) in heads.iter().enumerate() {
        if let Some(ps) = d.styles.para.iter_mut().find(|p| p.name == *name) {
            ps.c.color = Some(pal.colors[if k < 2 { 2 } else { 4 + (k - 2) % 6 }]);
            if !heading_font.trim().is_empty() {
                ps.c.font = Some(heading_font.trim().to_string());
            }
        }
    }
    for name in ["Standard", "Textkörper"] {
        if let Some(ps) = d.styles.para.iter_mut().find(|p| p.name == name) {
            ps.c.color = Some(pal.colors[0]);
            if !text_font.trim().is_empty() {
                ps.c.font = Some(text_font.trim().to_string());
            }
        }
    }
}

/// Design: Palette und Schriften wählen und auf das Dokument anwenden.
pub fn show_design(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let id = ui.scope_id().with("w-design");
    let (mut sel, mut hf, mut tf): (usize, String, String) = ui.data(|d| d.get_temp(id)).unwrap_or((0, "OwnDraw Sans".into(), "OwnDraw Serif".into()));
    dim(ui, "Farbpalette");
    for (i, p) in PALETTES.iter().enumerate() {
        ui.horizontal(|ui| {
            widgets::radio(ui, &mut sel, i, p.name);
            for col in p.colors {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, c(col));
            }
        });
    }
    ui.add_space(sp::S);
    widgets::row(ui, "Überschriften", |ui| widgets::font_combo(ui, "w-design-hf", &mut hf, 150.0));
    widgets::row(ui, "Text", |ui| widgets::font_combo(ui, "w-design-tf", &mut tf, 150.0));
    if style::primary_btn(ui, "Auf Dokument anwenden", 34.0).clicked() && !w.read_only() {
        let pal = &PALETTES[sel.min(PALETTES.len() - 1)];
        w.apply(sh.now, |d| apply_design(d, pal, &hf, &tf));
        w.engine.reset();
        w.relayout();
        sh.toast("Design angewendet.");
    }
    // Gespeicherte Designs
    ui.add_space(sp::S);
    dim(ui, "Gespeicherte Designs");
    let nid = id.with("name");
    let mut name: String = ui.data(|d| d.get_temp(nid)).unwrap_or_default();
    ui.horizontal(|ui| {
        widgets::text(ui, &mut name, "Name des Designs");
        if style::outline_btn(ui, "Speichern", 28.0).clicked() {
            let d = super::super::custom::SavedDesign { name: name.clone(), palette: sel, heading_font: hf.clone(), text_font: tf.clone() };
            if w.opts.custom.save_design(d) {
                w.opts.save(sh);
                sh.toast("Design gespeichert.");
            } else {
                sh.toast("Gib dem Design einen Namen.");
            }
        }
    });
    let mut load: Option<usize> = None;
    let mut del: Option<String> = None;
    for (i, d) in w.opts.custom.designs.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&d.name).size(fs::BODY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Löschen").clicked() {
                    del = Some(d.name.clone());
                }
                if ui.small_button("Laden").clicked() {
                    load = Some(i);
                }
            });
        });
    }
    if let Some(i) = load {
        let d = w.opts.custom.designs[i].clone();
        sel = d.palette.min(PALETTES.len() - 1);
        hf = d.heading_font;
        tf = d.text_font;
        name = d.name;
    }
    if let Some(n) = del {
        w.opts.custom.delete_design(&n);
        w.opts.save(sh);
    }
    ui.data_mut(|d| d.insert_temp(nid, name));
    ui.data_mut(|d| d.insert_temp(id, (sel, hf, tf)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn design_setzt_ueberschriftfarbe_und_schrift() {
        let mut d = owndraw_core::ownwrite::Doc::default();
        apply_design(&mut d, &PALETTES[1], "OwnDraw Mono", "");
        if let Some(ps) = d.styles.para.iter().find(|p| p.name == "Überschrift 1") {
            assert_eq!(ps.c.color, Some(PALETTES[1].colors[5]));
            assert_eq!(ps.c.font.as_deref(), Some("OwnDraw Mono"));
        }
    }
}
