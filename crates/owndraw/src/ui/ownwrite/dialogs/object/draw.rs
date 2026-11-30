//! Dialoge „Zeichnung“ (Freihand-Zeichenfläche) und „Schriftgrafik“ (Text auf Bogen mit fertigen Stilen).

use super::{dw, fit, ins_pos, paint_tex, tex_for, Cache};
use crate::app::Shared;
use crate::style::{c, fs, outline_btn, pal, plain_btn};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{narrow, Dialog, Writer};
use egui::{pos2, vec2, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use owndraw_core::ownwrite::model::FwShape;
use owndraw_core::ownwrite::{frames, objects, Anchor, Frame, FrameKind, Pos, Stroke as DStroke};

// ------------------------------------------------------------------------------------------------ Zeichnung

/// Stiftfarben zur Schnellwahl.
const PEN_COLORS: [u32; 7] = [0xFF1D1D24, 0xFF1D4ED8, 0xFFB91C1C, 0xFF15803D, 0xFFF59E0B, 0xFF7C3AED, 0xFFFFFFFF];

/// Freihandzeichnung neu anlegen oder die ausgewählte bearbeiten.
pub struct DrawingDlg {
    id: Option<u32>,
    at: Pos,
    strokes: Vec<DStroke>,
    undo: Vec<Vec<DStroke>>,
    /// Größe des Rahmens in pt.
    size: (f32, f32),
    old: (Vec<DStroke>, (f32, f32)),
    color: u32,
    pen_w: f32,
    eraser: bool,
    cur: Option<DStroke>,
}

impl DrawingDlg {
    /// Öffnet mit der ausgewählten Zeichnung oder leer.
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.clone())));
        let (id, strokes, size) = match cur {
            Some((id, Frame { kind: FrameKind::Drawing { strokes }, w: fw, h: fh, .. })) => (Some(id), strokes, (fw, fh)),
            _ => (None, Vec::new(), (360.0, 200.0)),
        };
        DrawingDlg { id, at, old: (strokes.clone(), size), strokes, undo: Vec::new(), size, color: PEN_COLORS[0], pen_w: 2.5, eraser: false, cur: None }
    }

    fn tools(&mut self, ui: &mut Ui) {
        wd::group(ui, "Werkzeug", |ui| {
            ui.horizontal_wrapped(|ui| {
                wd::seg(ui, &mut self.eraser, &[(false, "Stift"), (true, "Radierer")]);
                ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                    if outline_btn(ui, "Rückgängig", 28.0).clicked() {
                        if let Some(s) = self.undo.pop() {
                            self.strokes = s;
                        }
                    }
                });
                ui.add_enabled_ui(!self.strokes.is_empty(), |ui| {
                    if outline_btn(ui, "Leeren", 28.0).clicked() {
                        self.undo.push(self.strokes.clone());
                        self.strokes.clear();
                    }
                });
            });
            ui.add_enabled_ui(!self.eraser, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for col in PEN_COLORS {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 10.0, c(col));
                        ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.0, c(pal().line)));
                        if self.color == col {
                            ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0, c(pal().accent)));
                        }
                        if resp.on_hover_text("Stiftfarbe").clicked() {
                            self.color = col;
                        }
                    }
                    let mut o = Some(self.color);
                    if wd::color_btn(ui, "w-draw-col", &mut o, "") {
                        self.color = o.unwrap_or(PEN_COLORS[0]);
                    }
                });
                wd::row(ui, "Dicke", |ui| {
                    ui.add(egui::Slider::new(&mut self.pen_w, 0.5..=16.0).suffix(" pt").clamping(egui::SliderClamping::Never));
                });
            });
        });
        wd::group(ui, "Größe der Zeichnung", |ui| {
            wd::row(ui, "Breite", |ui| {
                wd::len(ui, &mut self.size.0, 20.0..=2000.0);
            });
            wd::row(ui, "Höhe", |ui| {
                wd::len(ui, &mut self.size.1, 20.0..=2000.0);
            });
        });
    }

    fn canvas(&mut self, ui: &mut Ui) {
        let avail = ui.available_width();
        let k = (avail / self.size.0.max(1.0)).min(340.0 / self.size.1.max(1.0)).max(0.05);
        let (rect, resp) = ui.allocate_exact_size(vec2(self.size.0 * k, self.size.1 * k), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, egui::Color32::WHITE);
        p.rect_stroke(rect, 4.0, Stroke::new(1.0, c(pal().line)), StrokeKind::Inside);
        let to_screen = |x: f32, y: f32| pos2(rect.left() + x * rect.width(), rect.top() + y * rect.height());
        let scale = rect.width() / self.size.0.max(1.0);
        for s in self.strokes.iter().chain(self.cur.iter()) {
            let pts: Vec<Pos2> = s.pts.chunks_exact(2).map(|q| to_screen(q[0], q[1])).collect();
            let col = c(if s.color >> 24 == 0 { PEN_COLORS[0] } else { s.color });
            if pts.len() == 1 || pts.len() > 1 && pts.windows(2).all(|q| q[0] == q[1]) {
                p.circle_filled(pts[0], (s.w * scale / 2.0).max(0.75), col);
            } else if pts.len() > 1 {
                p.add(egui::Shape::line(pts, Stroke::new((s.w * scale).max(0.75), col)));
            }
        }
        let norm = |q: Pos2| ((q.x - rect.left()) / rect.width().max(1.0), (q.y - rect.top()) / rect.height().max(1.0));
        let erase_at = |this: &mut Self, q: Pos2| {
            let r = 10.0;
            this.strokes.retain(|s| !s.pts.chunks_exact(2).any(|a| to_screen(a[0], a[1]).distance(q) < r + s.w * scale / 2.0));
        };
        if self.eraser {
            if resp.hovered() {
                if let Some(q) = resp.hover_pos() {
                    p.circle_stroke(q, 10.0, Stroke::new(1.0, c(pal().danger)));
                }
            }
            if resp.drag_started() || resp.clicked() {
                self.undo.push(self.strokes.clone());
            }
            if resp.dragged() || resp.clicked() {
                if let Some(q) = resp.interact_pointer_pos() {
                    erase_at(self, q);
                }
            }
        } else {
            if let Some(q) = resp.interact_pointer_pos() {
                let (x, y) = norm(q);
                let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
                if resp.drag_started() || self.cur.is_none() && resp.dragged() {
                    self.cur = Some(DStroke { color: self.color, w: self.pen_w, pts: vec![x, y] });
                } else if resp.dragged() {
                    if let Some(s) = &mut self.cur {
                        let n = s.pts.len();
                        let (lx, ly) = (s.pts[n - 2], s.pts[n - 1]);
                        if ((x - lx) * rect.width()).hypot((y - ly) * rect.height()) > 1.5 {
                            s.pts.extend([x, y]);
                        }
                    }
                }
                if resp.clicked() && self.cur.is_none() {
                    self.undo.push(self.strokes.clone());
                    self.strokes.push(DStroke { color: self.color, w: self.pen_w, pts: vec![x, y, x, y] });
                }
            }
            if resp.drag_stopped() {
                if let Some(s) = self.cur.take() {
                    self.undo.push(self.strokes.clone());
                    let mut s = s;
                    if s.pts.len() == 2 {
                        let (a, b) = (s.pts[0], s.pts[1]);
                        s.pts.extend([a, b]);
                    }
                    self.strokes.push(s);
                }
            }
        }
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        wd::hint(ui, "Zeichne mit Maus, Finger oder Stift. Der Radierer löscht ganze Striche.");
    }
}

impl Dialog for DrawingDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let nar = narrow(ctx);
        let title = if self.id.is_some() { "Zeichnung bearbeiten" } else { "Zeichnung einfügen" };
        let r = wd::Dlg::new("w-drawing", title).width(dw(ctx, 640.0)).extra(&["Zurücksetzen"]).enter_ok(false).show(ctx, |ui| {
            let _ = nar;
            self.canvas(ui);
            self.tools(ui);
        });
        match r {
            Done::Ok => {
                let strokes = self.strokes.clone();
                let (fw, fh) = self.size;
                let size_changed = self.size != self.old.1;
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = FrameKind::Drawing { strokes };
                            if size_changed {
                                f.w = fw;
                                f.h = fh;
                            }
                        }
                    }),
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| frames::insert_drawing(d, at, strokes, fw, fh));
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Extra(_) => {
                (self.strokes, self.size) = self.old.clone();
                self.undo.clear();
                self.cur = None;
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Schriftgrafik

/// Fertige Stile: (Name, Füllung, Kontur, Bogen, Form).
const STYLES: [(&str, u32, u32, f32, FwShape); 16] = [
    ("Blau", 0xFF2A6099, 0, 0.0, FwShape::Plain),
    ("Bogen oben", 0xFFC0392B, 0, 0.6, FwShape::Plain),
    ("Bogen unten", 0xFF15803D, 0, -0.6, FwShape::Plain),
    ("Umriss", 0, 0xFF1D1D24, 0.0, FwShape::Plain),
    ("Halbkreis", 0xFFF59E0B, 0, 1.0, FwShape::Plain),
    ("Violett mit Kontur", 0xFF7C3AED, 0xFF3B1D82, 0.3, FwShape::Plain),
    ("Gold", 0xFFEAB308, 0xFF92400E, -0.3, FwShape::Plain),
    ("Schwarz", 0xFF1D1D24, 0, 0.0, FwShape::Plain),
    ("Siegel (Kreis)", 0xFF1D4ED8, 0, 0.0, FwShape::Circle),
    ("Welle", 0xFF0E7490, 0, 0.0, FwShape::Wave),
    ("Doppelwelle", 0xFFBE185D, 0, 0.0, FwShape::DoubleWave),
    ("Wölbung", 0xFFB45309, 0xFF451A03, 0.0, FwShape::Inflate),
    ("Einbuchtung", 0xFF4D7C0F, 0, 0.0, FwShape::Deflate),
    ("Dreieck", 0xFF7C3AED, 0, 0.0, FwShape::TriangleUp),
    ("Abnehmend", 0xFFDC2626, 0, 0.0, FwShape::FadeRight),
    ("Ansteigend", 0xFF15803D, 0xFF052E16, 0.0, FwShape::SlantUp),
];

/// Schriftgrafik neu anlegen oder die ausgewählte bearbeiten.
pub struct FontworkDlg {
    id: Option<u32>,
    at: Pos,
    text: String,
    font: String,
    fill: Option<u32>,
    stroke: Option<u32>,
    curve: f32,
    fw: FwShape,
    old: (String, String, Option<u32>, Option<u32>, f32, FwShape),
    tex: Cache,
    styles: Vec<Cache>,
}

impl FontworkDlg {
    /// Öffnet mit der ausgewählten Schriftgrafik oder mit dem ersten Stil.
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.kind.clone())));
        let nz = |x: u32| if x >> 24 == 0 { None } else { Some(x) };
        let cur_fw = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| f.fw)).unwrap_or_default();
        let (id, text, font, fill, stroke, curve, fw) = match cur {
            Some((id, FrameKind::Fontwork { text, font, fill, stroke, curve })) => (Some(id), text, font, nz(fill), nz(stroke), curve, cur_fw),
            _ => (None, "Schriftgrafik".to_string(), "OwnDraw Sans".to_string(), nz(STYLES[0].1), nz(STYLES[0].2), STYLES[0].3, STYLES[0].4),
        };
        FontworkDlg { id, at, old: (text.clone(), font.clone(), fill, stroke, curve, fw), text, font, fill, stroke, curve, fw, tex: None, styles: (0..STYLES.len()).map(|_| None).collect() }
    }

    fn kind(&self, text: &str) -> FrameKind {
        FrameKind::Fontwork { text: text.to_string(), font: self.font.clone(), fill: self.fill.unwrap_or(0), stroke: self.stroke.unwrap_or(0), curve: self.curve }
    }

    fn body(&mut self, ui: &mut Ui, wr: &Writer, nar: bool) {
        let ctx = ui.ctx().clone();
        // große Vorschau
        let (rect, p) = wd::preview(ui, vec2(ui.available_width(), 130.0));
        let shown = if self.text.trim().is_empty() { "Text".to_string() } else { self.text.clone() };
        let f = Frame { kind: self.kind(&shown), w: 300.0, h: 80.0, fw: self.fw, ..Default::default() };
        let key0 = self.fw;
        let key = format!("{:?}{:?}", f.kind, key0);
        if let Some(t) = tex_for(&ctx, &mut self.tex, "w-fontwork-preview", key, || objects::frame_pixmap(&wr.d, &f, 2.0, &wr.doc.images.files)) {
            let r = fit(rect.shrink(10.0), 300.0, 80.0);
            p.rect_filled(r.expand(4.0).intersect(rect.shrink(2.0)), 4.0, egui::Color32::WHITE);
            paint_tex(&p, t, r);
        }
        wd::group(ui, "Text und Schrift", |ui| {
            wd::row(ui, "Text", |ui| {
                wd::text(ui, &mut self.text, "Dein Text");
            });
            wd::row(ui, "Schrift", |ui| {
                wd::font_combo(ui, "w-fontwork-font", &mut self.font, 200.0);
            });
        });
        wd::group(ui, "Farben und Bogen", |ui| {
            wd::row(ui, "Füllung", |ui| {
                wd::color_btn(ui, "w-fontwork-fill", &mut self.fill, "Keine Füllung");
            });
            wd::row(ui, "Kontur", |ui| {
                wd::color_btn(ui, "w-fontwork-stroke", &mut self.stroke, "Keine Kontur");
            });
            wd::row(ui, "Form", |ui| {
                let opts: Vec<(FwShape, &str)> = FwShape::ALL.iter().map(|f| (*f, f.label())).collect();
                wd::combo(ui, "w-fontwork-shape", &mut self.fw, &opts);
            });
            wd::row(ui, "Bogen", |ui| {
                ui.add(egui::Slider::new(&mut self.curve, -1.0..=1.0).clamping(egui::SliderClamping::Never));
                if plain_btn(ui, "gerade", 28.0).clicked() {
                    self.curve = 0.0;
                }
            });
            wd::hint(ui, "Plus wölbt den Text nach oben, minus nach unten.");
        });
        wd::group(ui, "Fertige Stile", |ui| {
            let cols = if nar { 2 } else { 4 };
            let gap = 6.0;
            let cw = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            let mut pick = None;
            for row in 0..STYLES.len().div_ceil(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for i in row * cols..((row + 1) * cols).min(STYLES.len()) {
                        let (name, fill, stroke, curve, shape) = STYLES[i];
                        let (r, resp) = ui.allocate_exact_size(vec2(cw, 62.0), Sense::click());
                        let on = self.fill.unwrap_or(0) == fill && self.stroke.unwrap_or(0) == stroke && (self.curve - curve).abs() < 1e-3 && self.fw == shape;
                        let pl = pal();
                        ui.painter().rect_filled(r, 8.0, c(if resp.hovered() { pl.hover } else { pl.sunken }));
                        ui.painter().rect_stroke(r, 8.0, Stroke::new(if on { 2.0 } else { 1.0 }, c(if on { pl.accent } else { pl.line })), StrokeKind::Inside);
                        let inner = Rect::from_min_max(r.min + vec2(6.0, 6.0), r.max - vec2(6.0, 6.0));
                        ui.painter().rect_filled(inner, 4.0, egui::Color32::WHITE);
                        let sf = Frame { kind: FrameKind::Fontwork { text: shown.clone(), font: self.font.clone(), fill, stroke, curve }, w: 120.0, h: 40.0, fw: shape, ..Default::default() };
                        let key = format!("{:?}{:?}", sf.kind, shape);
                        if let Some(t) = tex_for(&ctx, &mut self.styles[i], "w-fontwork-style", key, || objects::frame_pixmap(&wr.d, &sf, 1.0, &wr.doc.images.files)) {
                            paint_tex(&ui.painter_at(inner), t, fit(inner.shrink(2.0), 120.0, 40.0));
                        }
                        if resp.on_hover_text(name).clicked() {
                            pick = Some(i);
                        }
                    }
                });
            }
            if let Some(i) = pick {
                let (_, fill, stroke, curve, shape) = STYLES[i];
                self.fw = shape;
                self.fill = if fill >> 24 == 0 { None } else { Some(fill) };
                self.stroke = if stroke >> 24 == 0 { None } else { Some(stroke) };
                self.curve = curve;
            }
        });
        let _ = fs::SMALL;
    }
}

impl Dialog for FontworkDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let wr: &Writer = w;
        let nar = narrow(ctx);
        let title = if self.id.is_some() { "Schriftgrafik bearbeiten" } else { "Schriftgrafik einfügen" };
        let ok = !self.text.trim().is_empty();
        let r = wd::Dlg::new("w-fontwork", title).width(dw(ctx, 600.0)).extra(&["Zurücksetzen"]).ok_enabled(ok).enter_ok(false).show(ctx, |ui| self.body(ui, wr, nar));
        match r {
            Done::Ok => {
                let kind = self.kind(self.text.trim());
                let fw = self.fw;
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = kind;
                            f.fw = fw;
                        }
                    }),
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| frames::insert_frame(d, at, Frame { kind, w: 300.0, h: 80.0, anchor: Anchor::AsChar, fw, ..Default::default() }));
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Extra(_) => {
                (self.text, self.font, self.fill, self.stroke, self.curve, self.fw) = self.old.clone();
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
