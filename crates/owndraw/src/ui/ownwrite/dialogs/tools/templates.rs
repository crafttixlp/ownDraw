//! „Neu aus Vorlage“ (Raster mit Vorschaubildern) und „Als Vorlage speichern“.
//!
//! Eigene Vorlagen heißen in den Einstellungen „Kategorie / Name“; ohne „ / “ gehören sie zur Kategorie „Eigene“.

use super::*;
use crate::session;
use owndraw_core::ownwrite::io::Images;
use owndraw_core::ownwrite::{layout, render, templates};
use std::collections::HashMap;

const OWN: &str = "Eigene";

/// Kategorie einer eingebauten Vorlage.
fn cat_of(name: &str) -> &'static str {
    match name {
        "Brief (DIN 5008)" | "Moderner Brief" | "Bewerbung" => "Briefe",
        "Bericht" | "Hausarbeit" | "Protokoll" => "Berichte",
        "Lebenslauf" | "Rechnung" | "Einladung" | "Fax" | "Agenda" => "Büro und Privat",
        _ => "Allgemein",
    }
}

/// Zerlegt „Kategorie / Name“.
fn split_user(full: &str) -> (String, String) {
    match full.split_once(" / ") {
        Some((c, n)) if !c.trim().is_empty() && !n.trim().is_empty() => (c.trim().to_string(), n.trim().to_string()),
        _ => (OWN.to_string(), full.to_string()),
    }
}

/// Eine Vorlage in der Auswahl.
struct Item {
    /// Name zum Laden (bei eigenen der volle Name in den Einstellungen).
    key: String,
    label: String,
    desc: String,
    cat: String,
    user: bool,
}

fn items(sh: &Shared) -> Vec<Item> {
    let mut v: Vec<Item> = templates::TEMPLATES.iter().map(|(n, d)| Item { key: n.to_string(), label: n.to_string(), desc: d.to_string(), cat: cat_of(n).to_string(), user: false }).collect();
    for full in files::user_templates(sh) {
        let (cat, name) = split_user(&full);
        v.push(Item { key: full, label: name, desc: "Eigene Vorlage".into(), cat, user: true });
    }
    v
}

/// Dialog „Neu aus Vorlage“.
#[derive(Default)]
pub struct NewFromTemplateDlg {
    q: String,
    cat: String,
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    del: Option<String>,
}

impl NewFromTemplateDlg {
    /// Zeichnet das Vorschaubild einer Vorlage (eine je Bild, damit nichts ruckelt).
    fn make_thumb(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &Shared, it: &Item) {
        let today = session::rfc3339_now();
        let doc = if it.user { files::user_template(sh, &it.key) } else { Some(templates::template(&it.key, &w.author, today.get(..10).unwrap_or("2026-01-01"))) };
        let tex = doc.and_then(|d| {
            let lay = layout::layout(&d, &w.cx());
            let imgs = if it.user { files::user_template_images(sh, &it.key) } else { Images::new() };
            let png = render::thumb(&d, &lay, &imgs)?;
            let img = image::load_from_memory(&png).ok()?.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ctx.load_texture(format!("owd-tpl-{}", it.key), ci, egui::TextureOptions::LINEAR))
        });
        self.thumbs.insert(it.key.clone(), tex);
    }
}

impl Dialog for NewFromTemplateDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let all = items(sh);
        if let Some(it) = all.iter().find(|i| !self.thumbs.contains_key(&i.key)) {
            self.make_thumb(ctx, w, sh, it);
            ctx.request_repaint();
        }
        let mut cats: Vec<String> = Vec::new();
        for i in &all {
            if !cats.contains(&i.cat) {
                cats.push(i.cat.clone());
            }
        }
        if self.cat.is_empty() {
            self.cat = "Alle".into();
        }
        let q = self.q.trim().to_lowercase();
        let mut create: Option<usize> = None;
        let mut delete: Option<String> = None;
        let done = widgets::Dlg::new("w-newtpl", "Neu aus Vorlage").width(700.0).ok("").cancel("Abbrechen").show(ctx, |ui| {
            widgets::text(ui, &mut self.q, "Vorlage suchen");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                for name in std::iter::once("Alle".to_string()).chain(cats.iter().cloned()) {
                    if style::chip(ui, &name, self.cat == name, 30.0).clicked() {
                        self.cat = name;
                    }
                }
            });
            let shown: Vec<(usize, &Item)> = all.iter().enumerate().filter(|(_, i)| (self.cat == "Alle" || i.cat == self.cat) && (q.is_empty() || i.label.to_lowercase().contains(&q) || i.desc.to_lowercase().contains(&q))).collect();
            if shown.is_empty() {
                widgets::hint(ui, "Keine Vorlage gefunden.");
            }
            let avail = ui.available_width();
            let gap = sp::M;
            let cols = (((avail + gap) / (150.0 + gap)).floor() as usize).max(1);
            let cw = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
            let ch = cw * 1.3 + 44.0;
            let p = pal();
            for chunk in shown.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (idx, it) in chunk {
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(cw, ch), egui::Sense::click());
                        ui.painter().rect_filled(rect, egui::CornerRadius::same(10), c(if resp.hovered() { p.hover } else { p.pill }));
                        ui.painter().rect_stroke(rect, egui::CornerRadius::same(10), egui::Stroke::new(1.0, c(if resp.hovered() { p.accent } else { p.line })), egui::StrokeKind::Inside);
                        let pv = egui::Rect::from_min_max(rect.min + egui::vec2(8.0, 8.0), egui::pos2(rect.max.x - 8.0, rect.max.y - 40.0));
                        ui.painter().rect_filled(pv, egui::CornerRadius::same(6), c(p.sunken));
                        if let Some(Some(t)) = self.thumbs.get(&it.key) {
                            let s = t.size_vec2();
                            let k = (pv.width() / s.x).min(pv.height() / s.y);
                            let r = egui::Rect::from_center_size(pv.center(), s * k);
                            ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        let tp = ui.painter().with_clip_rect(egui::Rect::from_min_max(egui::pos2(rect.min.x + 8.0, pv.max.y), egui::pos2(rect.max.x - 8.0, rect.max.y)));
                        tp.text(egui::pos2(rect.min.x + 10.0, pv.max.y + 6.0), egui::Align2::LEFT_TOP, &it.label, egui::FontId::proportional(fs::BODY), c(p.text));
                        tp.text(egui::pos2(rect.min.x + 10.0, pv.max.y + 24.0), egui::Align2::LEFT_TOP, &it.desc, egui::FontId::proportional(fs::CAPTION), c(p.dim));
                        let mut hit_del = false;
                        if it.user {
                            let dr = egui::Rect::from_min_size(egui::pos2(rect.max.x - 36.0, rect.min.y + 8.0), egui::vec2(28.0, 28.0));
                            let dresp = ui.interact(dr, resp.id.with("del"), egui::Sense::click());
                            ui.painter().rect_filled(dr, egui::CornerRadius::same(14), c(if dresp.hovered() { p.danger } else { p.card }));
                            super::super::super::icons::paint(ui.painter(), egui::Rect::from_center_size(dr.center(), egui::Vec2::splat(14.0)), cmd::Icon::Close, c(if dresp.hovered() { p.on_accent } else { p.dim }));
                            if dresp.on_hover_text("Eigene Vorlage löschen").clicked() {
                                delete = Some(it.key.clone());
                                hit_del = true;
                            }
                        }
                        if resp.on_hover_text(&it.desc).clicked() && !hit_del {
                            create = Some(*idx);
                        }
                    }
                });
            }
            if let Some(name) = self.del.clone() {
                ui.add_space(sp::S);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("„{}“ wirklich löschen?", split_user(&name).1)).size(fs::BODY).color(c(p.text)));
                    if style::danger_btn(ui, "Löschen", 30.0).clicked() {
                        files::delete_template(sh, &name);
                        self.thumbs.remove(&name);
                        self.del = None;
                    }
                    if style::plain_btn(ui, "Behalten", 30.0).clicked() {
                        self.del = None;
                    }
                });
            }
        });
        if let Some(k) = delete {
            self.del = Some(k);
        }
        if let Some(i) = create {
            let it = &all[i];
            let today = session::rfc3339_now();
            let doc = if it.user { files::user_template(sh, &it.key) } else { Some(templates::template(&it.key, &w.author, today.get(..10).unwrap_or("2026-01-01"))) };
            match doc {
                Some(mut d) => {
                    // Name der Vorlage für das Feld „Vorlage“
                    d.meta.template = it.label.clone();
                    let imgs = if it.user { files::user_template_images(sh, &it.key) } else { Images::new() };
                    files::new_from_doc(sh, d, imgs, &it.label);
                    return false;
                }
                None => sh.toast("Die Vorlage konnte nicht geladen werden."),
            }
        }
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

/// Dialog „Als Vorlage speichern“.
pub struct SaveAsTemplateDlg {
    name: String,
    cat: String,
    cats: Vec<String>,
    existing: Vec<String>,
}

impl SaveAsTemplateDlg {
    /// Liest die vorhandenen eigenen Vorlagen und Kategorien.
    pub fn new(sh: &Shared) -> Self {
        let existing = files::user_templates(sh);
        let mut cats = vec![OWN.to_string()];
        for f in &existing {
            let c = split_user(f).0;
            if !cats.contains(&c) {
                cats.push(c);
            }
        }
        SaveAsTemplateDlg { name: String::new(), cat: OWN.into(), cats, existing }
    }

    fn full(&self) -> String {
        let (n, c) = (self.name.trim(), self.cat.trim());
        if c.is_empty() || c == OWN {
            n.to_string()
        } else {
            format!("{c} / {n}")
        }
    }
}

impl Dialog for SaveAsTemplateDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let full = self.full();
        let exists = !self.name.trim().is_empty() && self.existing.contains(&full);
        let done = widgets::Dlg::new("w-savetpl", "Als Vorlage speichern").width(460.0).ok("Speichern").ok_enabled(!self.name.trim().is_empty()).show(ctx, |ui| {
            field(ui, "Name", &mut self.name, "z. B. Mein Briefkopf");
            widgets::row(ui, "Kategorie", |ui| widgets::combo_edit(ui, "tpl-cat", &mut self.cat, &self.cats, 0.0));
            if exists {
                widgets::hint(ui, "Eine Vorlage mit diesem Namen gibt es schon. Sie wird überschrieben.");
            }
            widgets::hint(ui, "Gespeichert wird das Dokument ohne Bilder, Versionen und Änderungen. Du findest es unter „Neu aus Vorlage“.");
        });
        match done {
            widgets::Done::Ok => {
                match files::save_template(w, sh, &full) {
                    Ok(()) => sh.toast("Vorlage gespeichert"),
                    Err(e) => sh.toast_for(&format!("Nicht gespeichert: {e}"), 4.0),
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}
