//! Dialoge „QR-Code und Strichcode“, „Signaturzeile“ und „ImageMap“.

use super::{dw, fit, ins_pos, paint_tex, tex_for, Cache};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{narrow, Dialog, Writer};
use egui::{pos2, vec2, Rect, Sense, Stroke, StrokeKind};
use owndraw_core::ownwrite::barcode::{self, CodeKind};
use owndraw_core::ownwrite::gfx::{MapArea, MapShape};
use owndraw_core::ownwrite::qr::Ecc;
use owndraw_core::ownwrite::{frames, objects, Anchor, Frame, FrameKind, Pos};

// ------------------------------------------------------------------------------------------------ Code

const KINDS: [CodeKind; 6] = [CodeKind::Qr, CodeKind::Ean13, CodeKind::Ean8, CodeKind::UpcA, CodeKind::Code128, CodeKind::Code39];

/// QR-Code oder Strichcode einfügen bzw. den ausgewählten bearbeiten.
pub struct CodeDlg {
    id: Option<u32>,
    at: Pos,
    kind: CodeKind,
    content: String,
    ecc: Ecc,
    quiet: bool,
    fg: Option<u32>,
    bg: Option<u32>,
    text: bool,
    tex: Cache,
}

impl CodeDlg {
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.kind.clone())));
        match cur {
            Some((id, FrameKind::Code { kind, content, ecc, quiet, fg, bg, text })) => {
                CodeDlg { id: Some(id), at, kind, content, ecc, quiet, fg: Some(fg), bg: if bg >> 24 == 0 { None } else { Some(bg) }, text, tex: None }
            }
            _ => CodeDlg { id: None, at, kind: CodeKind::Qr, content: "https://example.org".into(), ecc: Ecc::M, quiet: true, fg: Some(0xFF000000), bg: Some(0xFFFFFFFF), text: true, tex: None },
        }
    }

    fn frame_kind(&self) -> FrameKind {
        FrameKind::Code { kind: self.kind, content: self.content.clone(), ecc: self.ecc, quiet: self.quiet, fg: self.fg.unwrap_or(0xFF000000) | 0xFF00_0000, bg: self.bg.unwrap_or(0), text: self.text }
    }

    /// Fehlermeldung zur Eingabe (leer = in Ordnung).
    fn problem(&self) -> String {
        if self.kind.is_qr() {
            match owndraw_core::ownwrite::qr::encode(self.content.as_bytes(), self.ecc, 1) {
                Some(_) => String::new(),
                None => format!("Zu viele Daten für diese Fehlerkorrektur (höchstens {} Byte).", owndraw_core::ownwrite::qr::max_bytes(self.ecc)),
            }
        } else {
            barcode::encode(self.kind, &self.content).err().unwrap_or_default()
        }
    }
}

impl Dialog for CodeDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let nar = narrow(ctx);
        let problem = self.problem();
        let title = if self.id.is_some() { "Code bearbeiten" } else { "QR-Code und Strichcode einfügen" };
        let wr: &Writer = w;
        let r = wd::Dlg::new("w-code", title).width(dw(ctx, 520.0)).ok_enabled(problem.is_empty() && !self.content.is_empty()).enter_ok(false).show(ctx, |ui| {
            let (rect, p) = wd::preview(ui, vec2(ui.available_width(), if nar { 120.0 } else { 150.0 }));
            let (fw, fh) = if self.kind.is_qr() { (100.0, 100.0) } else { (170.0, 70.0) };
            let f = Frame { kind: self.frame_kind(), w: fw, h: fh, ..Default::default() };
            let key = format!("{:?}", f.kind);
            p.rect_filled(rect, 4.0, egui::Color32::from_gray(238));
            if let Some(t) = tex_for(ctx, &mut self.tex, "w-code-preview", key, || objects::frame_pixmap(&wr.d, &f, 3.0, &wr.doc.images.files)) {
                paint_tex(&p, t, fit(rect.shrink(8.0), fw, fh));
            }
            wd::group(ui, "Inhalt", |ui| {
                let kinds: Vec<(CodeKind, &str)> = KINDS.iter().map(|k| (*k, k.label())).collect();
                wd::row(ui, "Art", |ui| {
                    let old = self.kind;
                    if wd::combo(ui, "w-code-kind", &mut self.kind, &kinds) && old != self.kind && (self.content.is_empty() || KINDS.iter().any(|k| k.sample() == self.content)) {
                        self.content = self.kind.sample().to_string();
                    }
                });
                wd::row(ui, "Text", |ui| {
                    wd::text_multi(ui, &mut self.content, self.kind.sample(), if self.kind.is_qr() { 3 } else { 1 });
                });
                wd::hint(ui, self.kind.hint());
                if !problem.is_empty() {
                    ui.label(egui::RichText::new(&problem).size(fs::SMALL).color(c(0xFFB00020)));
                }
            });
            wd::group(ui, "Aussehen", |ui| {
                if self.kind.is_qr() {
                    let eccs = [(Ecc::L, "L – 7 %"), (Ecc::M, "M – 15 %"), (Ecc::Q, "Q – 25 %"), (Ecc::H, "H – 30 %")];
                    wd::row(ui, "Fehlerkorrektur", |ui| {
                        wd::combo(ui, "w-code-ecc", &mut self.ecc, &eccs);
                    });
                } else {
                    wd::check(ui, &mut self.text, "Lesbaren Text darunter zeigen");
                }
                wd::check(ui, &mut self.quiet, "Ruhezone (leerer Rand) lassen");
                wd::row(ui, "Farben", |ui| {
                    wd::color_btn(ui, "w-code-fg", &mut self.fg, "Schwarz");
                    ui.label(egui::RichText::new("auf").size(fs::SMALL).color(c(pal().dim)));
                    wd::color_btn(ui, "w-code-bg", &mut self.bg, "Durchsichtig");
                });
            });
        });
        match r {
            Done::Ok => {
                let kind = self.frame_kind();
                let (k, content, ecc) = (self.kind, self.content.clone(), self.ecc);
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = kind;
                            f.alt = format!("{}: {}", k.label(), content);
                            if k.is_qr() != matches!(f.kind, FrameKind::Code { kind, .. } if kind.is_qr()) {
                                f.keep_ratio = k.is_qr();
                            }
                        }
                    }),
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| {
                            let id = frames::insert_code(d, at, k, &content, ecc);
                            if let Some(f) = d.frames.get_mut(&id) {
                                f.kind = kind;
                            }
                            id
                        });
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Open | Done::Extra(_) => true,
            Done::Cancel => false,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Signaturzeile

/// Signaturzeile einfügen bzw. bearbeiten.
pub struct SignatureDlg {
    id: Option<u32>,
    at: Pos,
    name: String,
    title: String,
    email: String,
    hint: String,
    tex: Cache,
}

impl SignatureDlg {
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.kind.clone())));
        match cur {
            Some((id, FrameKind::Signature { name, title, email, hint, .. })) => SignatureDlg { id: Some(id), at, name, title, email, hint, tex: None },
            _ => {
                let o = &w.opts.user;
                SignatureDlg { id: None, at, name: o.full_name(), title: String::new(), email: o.email.clone(), hint: "Bitte hier unterschreiben".into(), tex: None }
            }
        }
    }

    fn kind(&self) -> FrameKind {
        FrameKind::Signature { name: self.name.trim().into(), title: self.title.trim().into(), email: self.email.trim().into(), hint: self.hint.trim().into(), signed: String::new() }
    }
}

impl Dialog for SignatureDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let wr: &Writer = w;
        let title = if self.id.is_some() { "Signaturzeile bearbeiten" } else { "Signaturzeile einfügen" };
        let r = wd::Dlg::new("w-signature", title).width(dw(ctx, 480.0)).enter_ok(false).show(ctx, |ui| {
            let (rect, p) = wd::preview(ui, vec2(ui.available_width(), 100.0));
            let f = Frame { kind: self.kind(), w: 220.0, h: 70.0, ..Default::default() };
            let key = format!("{:?}", f.kind);
            p.rect_filled(rect, 4.0, egui::Color32::WHITE);
            if let Some(t) = tex_for(ctx, &mut self.tex, "w-signature-preview", key, || objects::frame_pixmap(&wr.d, &f, 2.0, &wr.doc.images.files)) {
                paint_tex(&p, t, fit(rect.shrink(8.0), 220.0, 70.0));
            }
            wd::group(ui, "Angaben zum Unterzeichner", |ui| {
                wd::row(ui, "Name", |ui| {
                    wd::text(ui, &mut self.name, "Vorname Nachname");
                });
                wd::row(ui, "Titel oder Funktion", |ui| {
                    wd::text(ui, &mut self.title, "z. B. Geschäftsführerin");
                });
                wd::row(ui, "E-Mail-Adresse", |ui| {
                    wd::text(ui, &mut self.email, "name@example.org");
                });
                wd::row(ui, "Hinweis", |ui| {
                    wd::text(ui, &mut self.hint, "Bitte hier unterschreiben");
                });
            });
        });
        match r {
            Done::Ok => {
                let kind = self.kind();
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = kind;
                        }
                    }),
                    None => {
                        let at = self.at;
                        let (n, t, e, h) = (self.name.trim().to_string(), self.title.trim().to_string(), self.email.trim().to_string(), self.hint.trim().to_string());
                        let id = w.apply(sh.now, |d| frames::insert_signature(d, at, &n, &t, &e, &h));
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Open | Done::Extra(_) => true,
            Done::Cancel => false,
        }
    }
}

// ------------------------------------------------------------------------------------------------ ImageMap

/// Klickbare Bereiche eines Bilds festlegen.
pub struct ImageMapDlg {
    id: u32,
    areas: Vec<MapArea>,
    sel: usize,
    shape: MapShape,
    /// Polygon im Entstehen (Anteile 0..1).
    poly: Vec<f32>,
    drag: Option<(f32, f32)>,
    tex: Cache,
}

impl ImageMapDlg {
    pub fn new(w: &mut Writer, id: u32) -> Self {
        let areas = match w.d.frames.get(&id).map(|f| &f.kind) {
            Some(FrameKind::Image(im)) => im.map.clone(),
            _ => Vec::new(),
        };
        ImageMapDlg { id, areas, sel: 0, shape: MapShape::Rect, poly: Vec::new(), drag: None, tex: None }
    }
}

impl Dialog for ImageMapDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let wr: &Writer = w;
        let Some(fr) = wr.d.frames.get(&self.id).cloned() else { return false };
        let (fw, fh) = (fr.w.max(1.0), fr.h.max(1.0));
        let r = wd::Dlg::new("w-imagemap", "ImageMap – klickbare Bereiche").width(dw(ctx, 640.0)).enter_ok(false).show(ctx, |ui| {
            wd::hint(ui, "Bereich im Bild aufziehen (Rechteck, Kreis) oder Punkte anklicken (Polygon; Doppelklick schließt ab). Im Dokument führt ein Klick auf den Bereich zum Ziel.");
            wd::row(ui, "Form", |ui| {
                let shapes = [(MapShape::Rect, MapShape::Rect.label()), (MapShape::Circle, MapShape::Circle.label()), (MapShape::Poly, MapShape::Poly.label())];
                if wd::seg(ui, &mut self.shape, &shapes) {
                    self.poly.clear();
                }
            });
            let avail = ui.available_width().min(560.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(avail, (avail * fh / fw).clamp(60.0, 320.0)), Sense::click_and_drag());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 4.0, egui::Color32::from_gray(238));
            let box_ = fit(rect.shrink(4.0), fw, fh);
            let key = format!("{:?}", fr.kind);
            if let Some(t) = tex_for(ctx, &mut self.tex, "w-imagemap-preview", key, || objects::frame_pixmap(&wr.d, &Frame { borders: Default::default(), ..fr.clone() }, 2.0, &wr.doc.images.files)) {
                paint_tex(&p, t, box_);
            }
            let to_scr = |x: f32, y: f32| pos2(box_.min.x + x * box_.width(), box_.min.y + y * box_.height());
            let to_frac = |q: egui::Pos2| ((q.x - box_.min.x) / box_.width().max(1.0), (q.y - box_.min.y) / box_.height().max(1.0));
            for (i, a) in self.areas.iter().enumerate() {
                let st = Stroke::new(if i == self.sel { 2.5 } else { 1.5 }, c(if i == self.sel { pal().accent } else { 0xFFE11D48 }));
                let fill = c((if i == self.sel { pal().accent } else { 0xFFE11D48 } & 0x00FF_FFFF) | 0x33 << 24);
                match a.shape {
                    MapShape::Rect if a.pts.len() >= 4 => {
                        let rr = Rect::from_two_pos(to_scr(a.pts[0], a.pts[1]), to_scr(a.pts[2], a.pts[3]));
                        p.rect(rr, 0.0, fill, st, StrokeKind::Middle);
                    }
                    MapShape::Circle if a.pts.len() >= 3 => {
                        p.circle(to_scr(a.pts[0], a.pts[1]), a.pts[2] * box_.width(), fill, st);
                    }
                    MapShape::Poly if a.pts.len() >= 6 => {
                        let pts: Vec<_> = a.pts.chunks_exact(2).map(|q| to_scr(q[0], q[1])).collect();
                        p.add(egui::Shape::convex_polygon(pts.clone(), fill, st));
                    }
                    _ => {}
                }
            }
            if let Some(q) = resp.interact_pointer_pos() {
                let (fx, fy) = to_frac(q);
                let (fx, fy) = (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0));
                match self.shape {
                    MapShape::Rect | MapShape::Circle => {
                        if resp.drag_started() {
                            self.drag = Some((fx, fy));
                        }
                        if let Some((x0, y0)) = self.drag {
                            let st = Stroke::new(1.5, c(pal().accent));
                            if self.shape == MapShape::Rect {
                                p.rect_stroke(Rect::from_two_pos(to_scr(x0, y0), to_scr(fx, fy)), 0.0, st, StrokeKind::Middle);
                            } else {
                                p.circle_stroke(to_scr(x0, y0), (((fx - x0) * box_.width()).powi(2) + ((fy - y0) * box_.height()).powi(2)).sqrt(), st);
                            }
                        }
                        if resp.drag_stopped() {
                            if let Some((x0, y0)) = self.drag.take() {
                                let a = if self.shape == MapShape::Rect {
                                    MapArea { shape: MapShape::Rect, pts: vec![x0.min(fx), y0.min(fy), x0.max(fx), y0.max(fy)], href: String::new(), text: String::new() }
                                } else {
                                    let rad = (((fx - x0) * fw).powi(2) + ((fy - y0) * fh).powi(2)).sqrt() / fw;
                                    MapArea { shape: MapShape::Circle, pts: vec![x0, y0, rad], href: String::new(), text: String::new() }
                                };
                                if a.is_valid() {
                                    self.areas.push(a);
                                    self.sel = self.areas.len() - 1;
                                }
                            }
                        }
                    }
                    MapShape::Poly => {
                        if resp.clicked() {
                            self.poly.extend([fx, fy]);
                        }
                        if resp.double_clicked() && self.poly.len() >= 6 {
                            let a = MapArea { shape: MapShape::Poly, pts: std::mem::take(&mut self.poly), href: String::new(), text: String::new() };
                            if a.is_valid() {
                                self.areas.push(a);
                                self.sel = self.areas.len() - 1;
                            }
                        }
                    }
                }
            }
            if !self.poly.is_empty() {
                let pts: Vec<_> = self.poly.chunks_exact(2).map(|q| to_scr(q[0], q[1])).collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.5, c(pal().accent))));
            }
            // Liste und Ziel
            wd::group(ui, "Bereiche", |ui| {
                let names: Vec<String> = self.areas.iter().enumerate().map(|(i, a)| format!("{}. {} → {}", i + 1, a.shape.label(), if a.href.is_empty() { "(kein Ziel)" } else { &a.href })).collect();
                if names.is_empty() {
                    ui.label(egui::RichText::new("Noch kein Bereich.").size(fs::SMALL).color(c(pal().dim)));
                } else {
                    self.sel = self.sel.min(names.len() - 1);
                    wd::list_box(ui, "w-imagemap-list", &names, &mut self.sel, 90.0);
                    if let Some(a) = self.areas.get_mut(self.sel) {
                        wd::row(ui, "Ziel (Link)", |ui| {
                            wd::text(ui, &mut a.href, "https://… oder #Textmarke");
                        });
                        wd::row(ui, "Alternativtext", |ui| {
                            wd::text(ui, &mut a.text, "Beschreibung des Bereichs");
                        });
                        if ui.button("Bereich löschen").clicked() {
                            self.areas.remove(self.sel);
                        }
                    }
                }
            });
        });
        match r {
            Done::Ok => {
                let areas: Vec<MapArea> = self.areas.iter().filter(|a| a.is_valid()).cloned().collect();
                let id = self.id;
                w.apply(sh.now, |d| {
                    if let Some(FrameKind::Image(im)) = d.frames.get_mut(&id).map(|f| &mut f.kind) {
                        im.map = areas;
                    }
                });
                false
            }
            Done::Open | Done::Extra(_) => true,
            Done::Cancel => false,
        }
    }
}

#[allow(dead_code)]
fn unused(_: Anchor) {}
