//! Dialog „Formel“: Eingabefeld mit Schnellwahl-Leiste und Live-Vorschau.

use super::{dw, ins_pos, paint_tex, tex_for, Cache};
use crate::app::Shared;
use crate::style::{c, fs, outline_btn, pal};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{text::{CCursor, CCursorRange}, vec2, Id, Rect, Ui};
use owndraw_core::math;
use owndraw_core::ownwrite::{frames, objects, Anchor, Frame, FrameKind, Pos};

/// Schnellwahl: (Beschriftung, Einfügetext, Hinweis).
const QUICK: &[(&str, &str, &str)] = &[
    ("Bruch", "\\frac{a}{b}", "Bruch"),
    ("Wurzel", "\\sqrt{x}", "Quadratwurzel"),
    ("n-te Wurzel", "\\sqrt[n]{x}", "n-te Wurzel"),
    ("Potenz", "x^{2}", "Hochgestellt"),
    ("Index", "x_{i}", "Tiefgestellt"),
    ("Summe", "\\sum_{i=1}^{n}", "Summe mit Grenzen"),
    ("Produkt", "\\prod_{i=1}^{n}", "Produkt mit Grenzen"),
    ("Integral", "\\int_{a}^{b}", "Integral mit Grenzen"),
    ("Grenzwert", "\\lim_{x \\to 0}", "Grenzwert"),
    ("Klammern", "\\left( x \\right)", "Mitwachsende Klammern"),
    ("Matrix", "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}", "Matrix mit Klammern"),
    ("Fälle", "\\begin{cases} a & x > 0 \\\\ b & x \\le 0 \\end{cases}", "Fallunterscheidung"),
    ("Vektor", "\\vec{v}", "Pfeil über dem Zeichen"),
    ("Text", "\\text{Text}", "Normaler Text in der Formel"),
];

/// Griechische Buchstaben und häufige Zeichen: (Anzeige, Einfügetext, Hinweis).
const GREEK: &[(&str, &str, &str)] = &[
    ("α", "\\alpha ", "alpha"),
    ("β", "\\beta ", "beta"),
    ("γ", "\\gamma ", "gamma"),
    ("δ", "\\delta ", "delta"),
    ("ε", "\\varepsilon ", "epsilon"),
    ("θ", "\\theta ", "theta"),
    ("λ", "\\lambda ", "lambda"),
    ("μ", "\\mu ", "mü"),
    ("π", "\\pi ", "pi"),
    ("σ", "\\sigma ", "sigma"),
    ("φ", "\\varphi ", "phi"),
    ("ω", "\\omega ", "omega"),
    ("Δ", "\\Delta ", "Delta (groß)"),
    ("Σ", "\\Sigma ", "Sigma (groß)"),
    ("Ω", "\\Omega ", "Omega (groß)"),
    ("∞", "\\infty ", "unendlich"),
    ("≤", "\\le ", "kleiner oder gleich"),
    ("≥", "\\ge ", "größer oder gleich"),
    ("≠", "\\ne ", "ungleich"),
    ("±", "\\pm ", "plus minus"),
    ("·", "\\cdot ", "Malpunkt"),
];

/// Formel neu anlegen oder die ausgewählte bearbeiten.
pub struct FormulaDlg {
    id: Option<u32>,
    at: Pos,
    src: String,
    /// Schriftgröße in pt.
    size: f32,
    old: (String, f32),
    src_id: Option<Id>,
    tex: Cache,
}

impl FormulaDlg {
    /// Öffnet mit der ausgewählten Formel oder leer.
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.clone())));
        let (id, src, size) = match cur {
            Some((id, Frame { kind: FrameKind::Formula { src }, h, .. })) => {
                let fo = math::layout(&src, 16.0);
                let size = if fo.h > 0.0 && fo.h.is_finite() { (16.0 * h / fo.h * 2.0).round() / 2.0 } else { 16.0 };
                (Some(id), src, size.clamp(6.0, 120.0))
            }
            _ => (None, String::new(), 16.0),
        };
        FormulaDlg { id, at, old: (src.clone(), size), src, size, src_id: None, tex: None }
    }

    /// Fügt `s` an der Schreibmarke des Eingabefelds ein (sonst am Ende).
    fn insert(&mut self, ctx: &egui::Context, s: &str) {
        let n = self.src.chars().count();
        let mut pos = n;
        if let Some(id) = self.src_id {
            if let Some(r) = egui::TextEdit::load_state(ctx, id).and_then(|st| st.cursor.char_range()) {
                pos = usize::from(r.primary.index).min(n);
            }
        }
        let byte = self.src.char_indices().nth(pos).map(|(b, _)| b).unwrap_or(self.src.len());
        self.src.insert_str(byte, s);
        if let Some(id) = self.src_id {
            let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(pos + s.chars().count()))));
            st.store(ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    fn body(&mut self, ui: &mut Ui, wr: &Writer) {
        let ctx = ui.ctx().clone();
        wd::group(ui, "Formel", |ui| {
            let r = wd::text_multi(ui, &mut self.src, "z. B. \\frac{a}{b} + x^2", 3);
            self.src_id = Some(r.id);
            wd::hint(ui, "Schreibweise wie in LaTeX: \\frac{a}{b}, \\sqrt{x}, x^2, x_i, \\sum, \\int, \\alpha …");
        });
        wd::group(ui, "Schnellwahl", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (l, ins, tip) in QUICK {
                    if outline_btn(ui, l, 28.0).on_hover_text(*tip).clicked() {
                        self.insert(&ctx, ins);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (l, ins, tip) in GREEK {
                    let b = ui.add(egui::Button::new(egui::RichText::new(*l).size(fs::BODY)).min_size(vec2(28.0, 28.0)));
                    if b.on_hover_text(*tip).clicked() {
                        self.insert(&ctx, ins);
                    }
                }
            });
        });
        wd::group(ui, "Größe", |ui| {
            wd::row(ui, "Schriftgröße", |ui| {
                wd::num(ui, &mut self.size, 6.0..=120.0, 1.0, 0, "pt");
            });
        });
        // Vorschau
        let fo = math::layout(&self.src, self.size);
        let (rect, p) = wd::preview(ui, vec2(ui.available_width(), 120.0));
        if !self.src.trim().is_empty() && fo.w > 0.0 && fo.h > 0.0 && fo.w.is_finite() && fo.h.is_finite() {
            let f = Frame { kind: FrameKind::Formula { src: self.src.clone() }, w: fo.w, h: fo.h, ..Default::default() };
            let k = (2.0 * 16.0 / self.size).clamp(0.5, 4.0).max(1.0);
            if let Some(t) = tex_for(&ctx, &mut self.tex, "w-formula-preview", format!("{}|{}", self.src, self.size), || objects::frame_pixmap(&wr.d, &f, k, &wr.doc.images.files)) {
                let box_ = rect.shrink(10.0);
                let s = (box_.width() / fo.w).min(box_.height() / fo.h).min(3.0);
                let r = Rect::from_center_size(rect.center(), vec2(fo.w * s, fo.h * s));
                p.rect_filled(r.expand(6.0).intersect(rect.shrink(2.0)), 4.0, egui::Color32::WHITE);
                paint_tex(&p, t, r);
            }
        } else {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "Hier erscheint die Vorschau", egui::FontId::proportional(fs::SMALL), c(pal().dim));
        }
        if !fo.ok() {
            ui.label(egui::RichText::new(fo.errors.join("; ")).size(fs::SMALL).color(c(pal().danger_text)));
        }
    }
}

impl Dialog for FormulaDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let wr: &Writer = w;
        let title = if self.id.is_some() { "Formel bearbeiten" } else { "Formel einfügen" };
        let ok = !self.src.trim().is_empty();
        let r = wd::Dlg::new("w-formula", title).width(dw(ctx, 600.0)).extra(&["Zurücksetzen"]).ok_enabled(ok).enter_ok(false).show(ctx, |ui| self.body(ui, wr));
        match r {
            Done::Ok => {
                let src = self.src.trim().to_string();
                let fo = math::layout(&src, self.size);
                let (fw, fh) = if fo.w > 0.0 && fo.h > 0.0 && fo.w.is_finite() && fo.h.is_finite() { (fo.w.max(6.0), fo.h.max(6.0)) } else { (60.0, 28.0) };
                let changed = (src.as_str(), self.size) != (self.old.0.trim(), self.old.1);
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = FrameKind::Formula { src };
                            if changed {
                                f.w = fw;
                                f.h = fh;
                            }
                        }
                    }),
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| frames::insert_frame(d, at, Frame { kind: FrameKind::Formula { src }, w: fw, h: fh, anchor: Anchor::AsChar, ..Default::default() }));
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Extra(_) => {
                (self.src, self.size) = self.old.clone();
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
