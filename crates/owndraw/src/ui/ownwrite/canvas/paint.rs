//! Zeichnen: Seiten mit Text, Flächen, Linien, Objekten und Steuerelementen; darüber Hilfslinien,
//! Formatierungszeichen, Rechtschreibung, Auswahl, Suchtreffer, Schreibmarke, Objektgriffe und Kommentarspalte.
//! Geometrie wie in `owndraw_core::ownwrite::render` (PDF), nur in Bildschirmpunkten.

use super::{fonts_ready, State, GAP, SIDE_W};
use crate::style::{self, c};
use crate::ui::ownwrite::{Cmd, Writer};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use owndraw_core::ownwrite::fonts::{self, Family, FontKey};
use owndraw_core::ownwrite::layout::{self as wl, Item, Layout, Line, Page, Seg};
use owndraw_core::ownwrite::props::{self as wl_props, BorderStyle, LineKind, Strike};
use owndraw_core::ownwrite::{lang, notes, objects, ControlKind, FrameKind, Inline, Owner, Pos, LINE_BREAK};
use std::hash::{Hash, Hasher};

/// Tinte für „automatisch“ (wie im PDF).
const INK: u32 = objects::INK;

/// Farbe mit Alpha 0, aber Farbanteil gilt als deckend; 0 = `def` (wie im PDF).
fn col(v: u32, def: u32) -> Color32 {
    c(if v == 0 {
        def
    } else if v >> 24 == 0 {
        v | 0xFF00_0000
    } else {
        v
    })
}

fn alpha(v: u32, a: u8) -> Color32 {
    c((v & 0x00FF_FFFF) | ((a as u32) << 24))
}

/// Was das Zeichnen für die Eingabe übrig lässt.
#[derive(Default)]
pub(super) struct Out {
    /// Schreibmarke auf dem Bildschirm (auch wenn sie gerade nicht blinkt).
    pub caret: Option<Rect>,
    /// Aktion aus der Kommentarspalte: Kommentar, Befehl.
    pub comment: Option<(u32, Option<Cmd>)>,
    /// Kärtchen der Kommentarspalte (für Klicks im nächsten Bild).
    pub cards: Vec<(u32, Rect)>,
    /// In der Karte bearbeiteter Kommentar wurde gespeichert: Kennung, neuer Text.
    pub comment_edit: Option<(u32, String)>,
    /// Pfeil neben einer Überschrift angeklickt: Block der Überschrift (Kapitel ein-/ausklappen).
    pub fold_toggle: Option<usize>,
}

/// Farbe einer Vorlage für die Randmarke („Vorlagen hervorheben“): gleicher Name, gleiche Farbe.
pub(super) fn spot_color(name: &str) -> Color32 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    let v = h.finish();
    let hue = (v % 360) as f32 / 360.0;
    let (r, g, b) = hsv(hue, 0.65, if style::pal().dark { 0.95 } else { 0.8 });
    Color32::from_rgb(r, g, b)
}

fn hsv(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

/// Abbildung einer Seite auf den Bildschirm.
#[derive(Clone, Copy)]
struct Map {
    o: Pos2,
    k: f32,
}

impl Map {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.o.x + x * self.k, self.o.y + y * self.k)
    }
    fn r(&self, r: &wl::Rect) -> Rect {
        Rect::from_min_max(self.p(r.x, r.y), self.p(r.right(), r.bottom()))
    }
}

/// Text mit Grundlinie bei `base` zeichnen; liefert die Breite.
pub(super) fn text_at(p: &Painter, x: f32, base: f32, s: &str, font: egui::FontId, color: Color32) -> f32 {
    let g = p.layout_no_wrap(s.to_string(), font, color);
    let off = g.rows.first().map(|r| r.pos.y + r.row.glyphs.first().map(|gl| gl.pos.y).unwrap_or(0.0)).unwrap_or(0.0);
    let wd = g.size().x;
    p.galley(Pos2::new(x, base - off), g, color);
    wd
}

/// Umrechnung egui → Dokumentschrift: egui-Größe = Dokumentgröße × Faktor ergibt dieselbe Breite wie im Satz.
fn font_scale(st: &mut State, p: &Painter) -> f32 {
    *st.fscale.get_or_insert_with(|| {
        let k = FontKey { fam: Family::Serif, bold: false, italic: false };
        let s = "Hamburgefonstiv Quaxly";
        let g = p.layout_no_wrap(s.into(), super::font_id(k, 100.0), Color32::BLACK);
        let core = fonts::width(k, s, 100.0);
        if g.size().x > 1.0 { (core / g.size().x).clamp(0.5, 2.0) } else { 1.0 }
    })
}

/// Waagerechte Linie einer Art (Bildschirmkoordinaten, Dicke `th`).
fn hline(p: &Painter, kind: LineKind, x0: f32, x1: f32, y: f32, th: f32, color: Color32) {
    if x1 <= x0 {
        return;
    }
    let th = th.max(0.8);
    let bar = |y0: f32, y1: f32| {
        p.rect_filled(Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1.max(y0 + 0.8))), CornerRadius::ZERO, color);
    };
    match kind {
        LineKind::None => {}
        LineKind::Single => bar(y - th / 2.0, y + th / 2.0),
        LineKind::Bold => bar(y - th, y + th),
        LineKind::Double => {
            bar(y - th * 1.5, y - th * 0.5);
            bar(y + th * 0.5, y + th * 1.5);
        }
        LineKind::Dotted => {
            let mut x = x0;
            while x < x1 {
                p.circle_filled(Pos2::new(x + th * 0.6, y), th * 0.6, color);
                x += th * 2.4;
            }
        }
        LineKind::Dash => {
            p.extend(Shape::dashed_line(&[Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(th, color), th * 4.0, th * 2.0));
        }
        LineKind::Wave => wave(p, x0, x1, y, th * 1.3, th * 3.0, Stroke::new(th * 0.9, color)),
    }
}

/// Wellenlinie (Rechtschreibung, Unterstreichung „Welle“).
fn wave(p: &Painter, x0: f32, x1: f32, y: f32, amp: f32, half: f32, s: Stroke) {
    let mut pts = Vec::new();
    let mut x = x0;
    let mut up = true;
    let half = half.max(1.5);
    while x < x1 && pts.len() < 4000 {
        pts.push(Pos2::new(x, y + if up { -amp } else { amp }));
        x += half;
        up = !up;
    }
    pts.push(Pos2::new(x1, y));
    if pts.len() > 1 {
        p.add(Shape::line(pts, s));
    }
}

/// Farbe mit Deckkraft `a` (0..=1) multipliziert.
fn mulc(cl: Color32, a: f32) -> Color32 {
    if !(a < 0.999) {
        return cl;
    }
    let [r, g, b, al] = cl.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (al as f32 * a.clamp(0.0, 1.0)).round() as u8)
}

/// Ein Textstück: Hintergrund, Umrandung, Text (Schatten, Relief, Kontur, Drehung), Betonungszeichen,
/// Unter-/Über-/Durchstreichung.
fn seg(p: &Painter, m: Map, fs: f32, l: &Line, s: &Seg, text: bool) {
    let k = m.k;
    let fx = &s.fx;
    let size = if s.size.is_finite() && s.size > 0.0 { s.size } else { 10.0 };
    let base = l.base + s.dy;
    // Blinken: nur am Bildschirm; im „aus“-Takt bleibt der Text blass sichtbar
    let mut opa = fx.alpha;
    if fx.blink {
        let t = p.ctx().input(|i| i.time);
        if (t * 1.6) as i64 % 2 != 0 {
            opa *= 0.2;
        }
        p.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
    let blank = s.text.trim().is_empty();
    let boxed = fx.border.visible() && !blank && s.w > 0.0;
    if boxed {
        let (asc, desc) = fonts::metrics(s.font, size);
        let pad = if fx.border_pad.is_finite() { fx.border_pad.max(0.0) } else { 1.0 };
        let r = Rect::from_min_max(m.p(s.x - pad, base - asc - pad), m.p(s.x + s.w + pad, base + desc + pad));
        if fx.border_shadow > 0.0 {
            let d = fx.border_shadow * k;
            p.rect_filled(r.translate(Vec2::splat(d)), CornerRadius::ZERO, mulc(col(fx.border_shadow_color, 0xFF808080), opa));
        }
        if s.bg != 0 {
            p.rect_filled(r, CornerRadius::ZERO, col(s.bg, 0));
        }
        let (bw, bc, st) = (fx.border.w * k, mulc(col(fx.border.color, INK), opa), fx.border.style);
        let q = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
        for i in 0..4 {
            stroke_line(p, q[i], q[(i + 1) % 4], bw, bc, st);
        }
    } else if s.bg != 0 {
        p.rect_filled(Rect::from_min_max(m.p(s.x, l.y), m.p(s.x + s.w, l.y + l.h)), CornerRadius::ZERO, col(s.bg, 0));
    }
    let color = mulc(col(s.color, INK), opa);
    let sx = if s.scale_x.is_finite() && s.scale_x > 0.0 { s.scale_x } else { 1.0 };
    let sp = if s.spacing.is_finite() { s.spacing } else { 0.0 };
    let rot = if matches!(fx.rot, 90 | 270) && !blank { fx.rot } else { 0 };
    let by = m.p(0.0, base).y;
    if text && !blank {
        let draw = |dx: f32, dy: f32, cl: Color32| {
            if rot != 0 {
                // gedrehtes Wort: senkrecht, in der Zeile mittig
                let len = wl::CharFx::text_len(s);
                let f = if fx.fit && len > l.h && len > 0.0 { (l.h / len).clamp(0.05, 1.0) } else { 1.0 };
                let font = super::font_id(s.font, size * f * k * fs);
                let g = p.layout_no_wrap(s.text.trim_end().to_string(), font, cl);
                let off = g.rows.first().map(|r| r.pos.y + r.row.glyphs.first().map(|gl| gl.pos.y).unwrap_or(0.0)).unwrap_or(0.0);
                let (asc, desc) = fonts::metrics(s.font, size);
                let cell_off = (asc + desc) * (1.0 - f) / 2.0;
                let mid = m.p(0.0, l.y + l.h / 2.0).y;
                let gw = g.size().x;
                let shape = if rot == 90 {
                    let bx = m.p(s.x + cell_off + f * asc, 0.0).x;
                    egui::epaint::TextShape::new(Pos2::new(bx - off + dx, mid + gw / 2.0 + dy), g, cl).with_angle(-std::f32::consts::FRAC_PI_2)
                } else {
                    let bx = m.p(s.x + cell_off + f * desc, 0.0).x;
                    egui::epaint::TextShape::new(Pos2::new(bx + off + dx, mid - gw / 2.0 + dy), g, cl).with_angle(std::f32::consts::FRAC_PI_2)
                };
                p.add(shape);
                return;
            }
            let font = super::font_id(s.font, size * k * fs);
            let whole = (sx - 1.0).abs() < 1e-3 && sp.abs() < 1e-3;
            if whole {
                // ganzes Wort auf einmal, wenn egui gleich breit setzt wie der Satz
                let want = if s.kern { fonts::width_kerned(s.font, &s.text, size) } else { fonts::width(s.font, &s.text, size) } * k;
                let g = p.layout_no_wrap(s.text.clone(), font.clone(), cl);
                if (g.size().x - want).abs() <= 0.75 {
                    let off = g.rows.first().map(|r| r.pos.y + r.row.glyphs.first().map(|gl| gl.pos.y).unwrap_or(0.0)).unwrap_or(0.0);
                    p.galley(Pos2::new(m.p(s.x, 0.0).x + dx, by + dy - off), g, cl);
                    return;
                }
            }
            let mut pen = s.x;
            let mut buf = [0u8; 4];
            let mut prev: Option<char> = None;
            for ch in s.text.chars() {
                if let (true, Some(pc)) = (s.kern, prev) {
                    pen += fonts::kern(s.font, pc, ch, size) * sx;
                }
                prev = Some(ch);
                if !ch.is_whitespace() && !ch.is_control() {
                    text_at(p, m.p(pen, 0.0).x + dx, by + dy, ch.encode_utf8(&mut buf), font.clone(), cl);
                }
                pen += fonts::advance(s.font, ch, size) * sx + sp;
            }
        };
        if s.shadow {
            let d = (size * 0.05).max(0.4) * k;
            draw(d, d, mulc(Color32::from_rgba_unmultiplied(128, 128, 128, 128), opa));
        }
        match fx.relief {
            wl_props::Relief::None => {}
            wl_props::Relief::Raised => {
                let r = (size * 0.04).max(0.3) * k;
                draw(r, r, mulc(Color32::from_gray(128), opa));
                draw(-r, -r, mulc(Color32::WHITE, opa));
            }
            wl_props::Relief::Engraved => {
                let r = (size * 0.04).max(0.3) * k;
                draw(-r, -r, mulc(Color32::from_gray(128), opa));
                draw(r, r, mulc(Color32::WHITE, opa));
            }
        }
        if s.outline {
            let d = ((size * 0.03).max(0.3) * k).max(0.6);
            for (dx, dy) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d)] {
                draw(dx, dy, color);
            }
            draw(0.0, 0.0, mulc(Color32::WHITE, opa));
        } else {
            draw(0.0, 0.0, color);
        }
        // Betonungszeichen
        let (marks, r) = fx.emph_marks(s, base);
        for (mx, my) in marks {
            let c0 = m.p(mx, my);
            let r = r * k;
            match fx.emph {
                wl_props::Emphasis::None => {}
                wl_props::Emphasis::Dot => {
                    p.circle_filled(c0, r, color);
                }
                wl_props::Emphasis::Disc => {
                    p.circle_filled(c0, r * 1.5, color);
                }
                wl_props::Emphasis::Circle => {
                    p.circle_stroke(c0, r * 1.3, Stroke::new((r * 0.45).max(0.6), color));
                }
                wl_props::Emphasis::Accent => {
                    p.line_segment([c0 + Vec2::new(-r, r * 1.2), c0 + Vec2::new(r, -r * 1.2)], Stroke::new((r * 0.8).max(0.8), color));
                }
            }
        }
    }
    if rot != 0 {
        return;
    }
    let th = (size * 0.06).max(0.5) * k;
    let lc = mulc(col(s.line_color, s.color), opa);
    let (x0, x1) = (m.p(s.x, 0.0).x, m.p(s.x + s.w, 0.0).x);
    hline(p, s.under, x0, x1, by + (size * 0.12) * k + th / 2.0, th, lc);
    if s.over != LineKind::None {
        hline(p, s.over, x0, x1, by - fonts::metrics(s.font, size).0 * k + th / 2.0, th, mulc(col(fx.over_color, s.line_color), opa));
    }
    let sy = by - size * 0.28 * k;
    let stc = mulc(col(fx.strike_color, s.color), opa);
    match s.strike {
        Strike::None => {}
        Strike::Single => hline(p, LineKind::Single, x0, x1, sy, th, stc),
        Strike::Double => hline(p, LineKind::Double, x0, x1, sy, th, stc),
        Strike::Bold => hline(p, LineKind::Bold, x0, x1, sy, th, stc),
        Strike::Slash | Strike::Cross => {
            // je Zeichen ein „/“ bzw. „X“ darüber
            let over = if s.strike == Strike::Slash { "/" } else { "X" };
            let font = super::font_id(s.font, size * k * fs);
            let ow = fonts::width(s.font, over, size) * sx;
            let mut pen = s.x;
            for ch in s.text.chars() {
                let a = fonts::advance(s.font, ch, size) * sx;
                if text && !ch.is_whitespace() {
                    text_at(p, m.p(pen + (a - ow) / 2.0, 0.0).x, by, over, font.clone(), stc);
                }
                pen += a + sp;
            }
        }
    }
}

/// Bild als Aufzählungszeichen (Seitenlänge `lb.size`, unten auf der Grundlinie).
fn bullet_image(w: &Writer, st: &mut State, p: &Painter, m: Map, l: &Line, lb: &Seg, file: &str) {
    let ctx = p.ctx().clone();
    let tex = st.imgs.entry(file.to_string()).or_insert_with(|| w.doc.images.files.get(file).and_then(|b| objects::decode(b)).map(|pm| pixmap_tex(&ctx, format!("wimg-{file}"), &pm))).clone();
    let side = if lb.size.is_finite() && lb.size > 0.0 { lb.size } else { 10.0 };
    let r = Rect::from_min_max(m.p(lb.x, l.base + lb.dy - side * 0.9), m.p(lb.x + side, l.base + lb.dy + side * 0.1));
    match tex {
        Some(t) => {
            let sz = t.size_vec2();
            let k = (r.width() / sz.x.max(1.0)).min(r.height() / sz.y.max(1.0));
            let fit = Rect::from_center_size(r.center(), sz * k);
            p.image(t.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            p.circle_filled(r.center(), r.width() * 0.2, Color32::from_gray(150));
        }
    }
}

/// Linie mit Art (Tabellen-, Absatz-, Seitenränder).
fn stroke_line(p: &Painter, a: Pos2, b: Pos2, wd: f32, color: Color32, style: BorderStyle) {
    let wd = wd.max(0.6);
    match style {
        BorderStyle::Solid => {
            p.line_segment([a, b], Stroke::new(wd, color));
        }
        BorderStyle::Dotted => p.extend(Shape::dotted_line(&[a, b], color, (wd * 2.5).max(2.0), wd * 0.5)),
        BorderStyle::Dashed => p.extend(Shape::dashed_line(&[a, b], Stroke::new(wd, color), wd * 4.0, wd * 2.5)),
        BorderStyle::Double => {
            let d = b - a;
            let n = Vec2::new(-d.y, d.x).normalized() * (wd / 3.0);
            p.line_segment([a + n, b + n], Stroke::new(wd / 3.0, color));
            p.line_segment([a - n, b - n], Stroke::new(wd / 3.0, color));
        }
    }
}

/// Ecken eines um `rot` Grad (im Uhrzeigersinn) um die Mitte gedrehten Rechtecks: oben links, oben rechts,
/// unten rechts, unten links.
pub(super) fn corners(r: Rect, rot: f32) -> [Pos2; 4] {
    let c0 = r.center();
    let (s, co) = rot.to_radians().sin_cos();
    let f = |p: Pos2| {
        let d = p - c0;
        Pos2::new(c0.x + d.x * co - d.y * s, c0.y + d.x * s + d.y * co)
    };
    [f(r.left_top()), f(r.right_top()), f(r.right_bottom()), f(r.left_bottom())]
}

/// Bild als Mesh (gedreht, Zuschnitt über `uv`).
fn image_mesh(p: &Painter, tex: egui::TextureId, r: Rect, rot: f32, uv: Rect, tint: Color32) {
    let q = corners(r, rot);
    let uvs = [uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()];
    let mut m = egui::Mesh::with_texture(tex);
    for i in 0..4 {
        m.vertices.push(egui::epaint::Vertex { pos: q[i], uv: uvs[i], color: tint });
    }
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(Shape::mesh(m));
}

/// Fläche (Verlauf, Bild, Muster, Schraffur) als Textur im Rechteck `r` zeichnen; Texturen werden zwischengespeichert.
fn area(w: &Writer, st: &mut State, p: &Painter, r: Rect, fill: &owndraw_core::ownwrite::Fill, k: f32) {
    if !r.is_positive() || !r.min.x.is_finite() || !r.min.y.is_finite() {
        return;
    }
    let ppp = p.ctx().pixels_per_point();
    let (fw, fh) = (r.width() / k.max(0.01), r.height() / k.max(0.01));
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    format!("{fill:?}").hash(&mut hs);
    ((fw * 4.0) as u32, (fh * 4.0) as u32, (k * ppp * 8.0) as u32).hash(&mut hs);
    w.doc.images.files.get(&fill.image).map(|b| b.len()).hash(&mut hs);
    let key = hs.finish();
    if st.fill_tex.len() > 48 && !st.fill_tex.contains_key(&key) {
        st.fill_tex.clear();
    }
    let ctx = p.ctx().clone();
    let t = match st.fill_tex.get(&key) {
        Some(t) => Some(t.clone()),
        None => owndraw_core::ownwrite::fill::render_pixmap(fill, fw, fh, k * ppp, &w.doc.images.files).map(|pm| {
            let t = pixmap_tex(&ctx, "wfill".into(), &pm);
            st.fill_tex.insert(key, t.clone());
            t
        }),
    };
    if let Some(t) = t {
        p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
}

fn pixmap_tex(ctx: &egui::Context, name: String, pm: &owndraw_core::tiny_skia::Pixmap) -> egui::TextureHandle {
    let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
    ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
}

/// Gedrehte Gruppe (senkrechter Text in Rahmen und Zellen) als gerasterte, gedrehte Fläche.
#[allow(clippy::too_many_arguments)]
fn rot_group(w: &Writer, st: &mut State, p: &Painter, m: Map, pi: usize, zi: usize, z: &wl::RotZone, items: &[Item]) {
    let ctx = p.ctx().clone();
    let kp = m.k * ctx.pixels_per_point();
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", items.get(z.first..=z.last.min(items.len().saturating_sub(1)))).hash(&mut hs);
    kp.to_bits().hash(&mut hs);
    let key = hs.finish();
    let hit = st.rot_tex.get(&(pi, zi)).filter(|(k, _, _)| *k == key).map(|(_, t, r)| (t.clone(), *r));
    let got = hit.or_else(|| {
        let lay = w.lay();
        let (pm, r) = owndraw_core::ownwrite::render::raster_rot_zone(&w.d, lay, pi, zi, kp, &w.doc.images.files)?;
        let t = pixmap_tex(&ctx, format!("wrot-{pi}-{zi}"), &pm);
        st.rot_tex.insert((pi, zi), (key, t.clone(), r));
        Some((t, r))
    });
    let Some((tex, r)) = got else { return };
    let q = [z.fwd(r.x, r.y), z.fwd(r.right(), r.y), z.fwd(r.right(), r.bottom()), z.fwd(r.x, r.bottom())];
    let uvs = [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)];
    let mut mesh = egui::Mesh::with_texture(tex.id());
    for i in 0..4 {
        mesh.vertices.push(egui::epaint::Vertex { pos: m.p(q[i].0, q[i].1), uv: uvs[i], color: Color32::WHITE });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(Shape::mesh(mesh));
}

/// Ein Rahmen (Bild, Form, Diagramm, Formel …); Textrahmen haben keinen eigenen Inhalt.
fn frame(w: &Writer, st: &mut State, p: &Painter, m: Map, fb: &wl::FrameBox) {
    let Some(f) = w.d.frames.get(&fb.id) else { return };
    if matches!(f.kind, FrameKind::Text { .. }) {
        return;
    }
    let r = m.r(&fb.r);
    if !r.is_positive() {
        return;
    }
    let rot = if fb.rot.is_finite() { fb.rot } else { 0.0 };
    let tint = Color32::from_white_alpha(f.opacity);
    if !w.view.show_images {
        let q = corners(r, rot);
        p.add(Shape::convex_polygon(q.to_vec(), Color32::from_gray(236), Stroke::new(1.0, Color32::from_gray(150))));
        p.line_segment([q[0], q[2]], Stroke::new(1.0, Color32::from_gray(170)));
        p.line_segment([q[1], q[3]], Stroke::new(1.0, Color32::from_gray(170)));
        return;
    }
    let ctx = p.ctx().clone();
    // Bilder ohne Rand und Schatten direkt als Textur (Zuschnitt und Spiegeln über UV)
    if let FrameKind::Image(im) = &f.kind {
        if !f.borders.any() && f.borders.shadow <= 0.0 && !f.fill.is_set() {
            // Schlüssel enthält die Bildeinstellungen (Farbe, Modus, Filter), damit Änderungen sofort sichtbar werden
            let key = if im.fx.is_plain() { im.file.clone() } else { format!("{}#{}", im.file, serde_json::to_string(&im.fx).unwrap_or_default()) };
            let tex = st.imgs.entry(key.clone()).or_insert_with(|| w.doc.images.files.get(&im.file).and_then(|b| owndraw_core::ownwrite::imgfx::decode_fx(b, &im.fx)).map(|pm| pixmap_tex(&ctx, format!("wimg-{key}"), &pm))).clone();
            if f.bg >> 24 != 0 {
                p.add(Shape::convex_polygon(corners(r, rot).to_vec(), c(f.bg), Stroke::NONE));
            }
            match tex {
                Some(t) => {
                    let cr = im.crop.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
                    let (mut u0, mut u1) = (cr[0], (1.0 - cr[2]).max(cr[0] + 0.001));
                    let (mut v0, mut v1) = (cr[1], (1.0 - cr[3]).max(cr[1] + 0.001));
                    if im.flip_h {
                        std::mem::swap(&mut u0, &mut u1);
                    }
                    if im.flip_v {
                        std::mem::swap(&mut v0, &mut v1);
                    }
                    image_mesh(p, t.id(), r, rot, Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)), tint);
                }
                None => {
                    let q = corners(r, rot);
                    p.add(Shape::convex_polygon(q.to_vec(), Color32::from_gray(229), Stroke::NONE));
                    p.line_segment([q[0], q[2]], Stroke::new(1.0, Color32::from_gray(160)));
                }
            }
            return;
        }
    }
    // alles andere: gerastert in Bildschirmauflösung, zwischengespeichert bis sich Rahmen oder Größe ändern
    let ppp = ctx.pixels_per_point();
    let kp = m.k * ppp;
    let (pw, ph) = ((f.w.max(1.0) * kp).ceil().min(4096.0) as u32, (f.h.max(1.0) * kp).ceil().min(4096.0) as u32);
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(f).unwrap_or_default().hash(&mut hs);
    (pw, ph).hash(&mut hs);
    if let FrameKind::Image(im) = &f.kind {
        w.doc.images.files.get(&im.file).map(|b| b.len()).hash(&mut hs);
    }
    let key = hs.finish();
    let tex = match st.tex.get(&fb.id) {
        Some((k0, t)) if *k0 == key => Some(t.clone()),
        _ => objects::frame_pixmap(&w.d, f, kp, &w.doc.images.files).map(|pm| {
            let t = pixmap_tex(&ctx, format!("wfr-{}", fb.id), &pm);
            st.tex.insert(fb.id, (key, t.clone()));
            t
        }),
    };
    if let Some(t) = tex {
        // Schatten ragt über den Rahmen hinaus: Rasterbild ist nur w×h groß, Schatten wird abgeschnitten (wie PDF-Vorschau)
        image_mesh(p, t.id(), r, rot, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
    }
}

fn on(v: &str) -> bool {
    let v = v.trim();
    v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("ja")
}

/// Formular-Steuerelement in `r` (Bildschirm), wie `render::control_ops`. `design`: Entwurfsmodus (gestrichelter
/// Rahmen), `tex`: Textur des Bildes (Bild-Steuerelement, grafische Schaltfläche).
fn control(p: &Painter, fs: f32, k: f32, ctl: &owndraw_core::ownwrite::Control, r: Rect, design: bool, tex: Option<&egui::TextureHandle>, nav: (usize, usize)) {
    use owndraw_core::ownwrite::forms;
    if !r.is_positive() {
        return;
    }
    let border = Color32::from_rgb(0x6B, 0x72, 0x80);
    let hint = Color32::from_rgb(0x9C, 0xA3, 0xAF);
    let ink = if ctl.color != 0 { c(ctl.color | 0xFF00_0000) } else { c(INK) };
    let hpt = r.height() / k;
    let size = if ctl.size.is_finite() && ctl.size >= 4.0 { ctl.size.min(hpt.max(6.0)) } else { (hpt * 0.7).clamp(6.0, 12.0) };
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let (asc, desc) = fonts::metrics(font, size);
    let base = r.center().y + (asc - desc) / 2.0 * k;
    let fid = super::font_id(font, size * k * fs);
    let shown = forms::shown(ctl);
    let caption = if !ctl.label.is_empty() { ctl.label.clone() } else if !ctl.value.is_empty() { shown.clone() } else { ctl.name.clone() };
    let miss = ctl.required && forms::has_value(ctl.kind) && forms::is_empty(ctl);
    let bg = if ctl.readonly { Color32::from_gray(243) } else { Color32::WHITE };
    let edge = if miss { Color32::from_rgb(0xDC, 0x26, 0x26) } else { border };
    let ew = if miss { 1.4 } else { 0.8 } * k.max(1.0);
    let boxed = || {
        p.rect_filled(r, CornerRadius::same(2), bg);
        p.rect_stroke(r, CornerRadius::same(2), Stroke::new(ew, edge), egui::StrokeKind::Inside);
    };
    let multi = ctl.kind == ControlKind::Rich || hpt > size * 2.6;
    // Text eines Eingabefelds in der Breite `rw` (Bildschirm)
    let field = |rw: f32, right: bool| {
        let cp = p.with_clip_rect(Rect::from_min_size(r.min, Vec2::new(rw, r.height())).shrink(1.0).intersect(p.clip_rect()));
        if shown.is_empty() {
            text_at(&cp, r.min.x + 3.0 * k, if multi { r.min.y + (2.0 + asc) * k } else { base }, &ctl.label, fid.clone(), hint);
        } else if multi && ctl.kind == ControlKind::Rich && !ctl.rich.is_empty() {
            // formatierter Inhalt: Fett, Kursiv, Unterstrichen
            for (n, ln) in forms::rich_lines(ctl).iter().enumerate() {
                let y = r.min.y + (2.0 + asc.min(size) + n as f32 * size * 1.25) * k;
                if y > r.max.y {
                    break;
                }
                let mut x = r.min.x + 3.0 * k;
                for sp in ln {
                    let f = FontKey { fam: Family::Sans, bold: sp.bold, italic: sp.italic };
                    let wd = text_at(&cp, x, y, &sp.text, super::font_id(f, size * k * fs), ink);
                    if sp.underline {
                        cp.line_segment([Pos2::new(x, y + 1.5 * k), Pos2::new(x + wd, y + 1.5 * k)], Stroke::new((0.8 * k).max(1.0), ink));
                    }
                    x += wd;
                }
            }
        } else if multi {
            for (n, ln) in shown.lines().enumerate() {
                let y = r.min.y + (2.0 + asc.min(size) + n as f32 * size * 1.25) * k;
                if y > r.max.y {
                    break;
                }
                text_at(&cp, r.min.x + 3.0 * k, y, ln, fid.clone(), ink);
            }
        } else {
            let x = if right { r.min.x + rw - 3.0 * k - fonts::width(font, &shown, size) * k } else { r.min.x + 3.0 * k };
            text_at(&cp, x.max(r.min.x + 1.0), base, &shown, fid.clone(), ink);
        }
    };
    let tri = |cx: f32, cy: f32, a: f32, up: bool| {
        let pts = if up { vec![Pos2::new(cx - a, cy + a * 0.5), Pos2::new(cx + a, cy + a * 0.5), Pos2::new(cx, cy - a * 0.7)] } else { vec![Pos2::new(cx - a, cy - a * 0.5), Pos2::new(cx + a, cy - a * 0.5), Pos2::new(cx, cy + a * 0.7)] };
        p.add(Shape::convex_polygon(pts, ink, Stroke::NONE));
    };
    match ctl.kind {
        ControlKind::Check | ControlKind::Radio => {
            let s = r.width().min(r.height()).min(16.0 * k);
            let b = Rect::from_min_size(Pos2::new(r.min.x, r.center().y - s / 2.0), Vec2::splat(s));
            if ctl.kind == ControlKind::Check {
                p.rect_filled(b, CornerRadius::same(2), bg);
                p.rect_stroke(b, CornerRadius::same(2), Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                if on(&ctl.value) {
                    let pt = |x: f32, y: f32| Pos2::new(b.min.x + s * x, b.min.y + s * y);
                    p.add(Shape::line(vec![pt(0.2, 0.55), pt(0.42, 0.77), pt(0.8, 0.25)], Stroke::new((s * 0.14).max(1.0), ink)));
                }
            } else {
                p.circle(b.center(), s / 2.0, bg, Stroke::new(1.0, edge));
                if on(&ctl.value) {
                    p.circle_filled(b.center(), s * 0.22, ink);
                }
            }
            if !ctl.label.is_empty() && r.width() > s + 3.0 * k {
                text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), b.max.x + 3.0 * k, base, &ctl.label, fid, ink);
            }
        }
        ControlKind::Text | ControlKind::Number | ControlKind::Time | ControlKind::Currency | ControlKind::Formatted | ControlKind::Pattern | ControlKind::File | ControlKind::Rich => {
            boxed();
            field(r.width(), matches!(ctl.kind, ControlKind::Number | ControlKind::Currency | ControlKind::Formatted));
        }
        ControlKind::List | ControlKind::Combo | ControlKind::Date => {
            boxed();
            let bw = (r.height()).min(14.0 * k).min(r.width() / 2.0);
            field(r.width() - bw, false);
            let br = Rect::from_min_max(Pos2::new(r.max.x - bw, r.min.y + 0.5), r.max - Vec2::splat(0.5));
            p.rect_filled(br, CornerRadius::ZERO, Color32::from_rgb(0xE5, 0xE7, 0xEB));
            if ctl.kind == ControlKind::Date {
                let s = (bw * 0.6).min(r.height() * 0.6);
                let cal = Rect::from_center_size(br.center(), Vec2::splat(s));
                p.rect_stroke(cal, CornerRadius::ZERO, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(cal.min, Vec2::new(s, s * 0.3)), CornerRadius::ZERO, ink);
            } else {
                tri(br.center().x, br.center().y, bw * 0.22, false);
            }
        }
        ControlKind::Spin => {
            boxed();
            let bw = (r.height()).min(14.0 * k).min(r.width() / 2.0);
            field(r.width() - bw, true);
            let br = Rect::from_min_max(Pos2::new(r.max.x - bw, r.min.y + 0.5), r.max - Vec2::splat(0.5));
            p.rect_filled(br, CornerRadius::ZERO, Color32::from_rgb(0xE5, 0xE7, 0xEB));
            let a = (bw * 0.22).min(r.height() * 0.12);
            tri(br.center().x, r.min.y + r.height() * 0.3, a, true);
            tri(br.center().x, r.min.y + r.height() * 0.7, a, false);
        }
        ControlKind::Scroll => {
            let (y, th) = (r.center().y, (r.height() * 0.18).clamp(2.0, 5.0 * k));
            let tr = Rect::from_min_max(Pos2::new(r.min.x + 2.0 * k, y - th / 2.0), Pos2::new(r.max.x - 2.0 * k, y + th / 2.0));
            p.rect_filled(tr, CornerRadius::same(2), Color32::from_rgb(0xD1, 0xD5, 0xDB));
            let kx = tr.min.x + tr.width() * forms::fraction(ctl);
            p.rect_filled(Rect::from_min_max(tr.min, Pos2::new(kx, tr.max.y)), CornerRadius::same(2), Color32::from_rgb(0x93, 0xC5, 0xFD));
            p.circle(Pos2::new(kx, y), (r.height() * 0.3).clamp(3.0, 7.0 * k), Color32::WHITE, Stroke::new(1.0, edge));
        }
        ControlKind::Group => {
            let top = r.min.y + size * 0.6 * k;
            p.rect_stroke(Rect::from_min_max(Pos2::new(r.min.x, top), r.max), CornerRadius::same(3), Stroke::new(0.8 * k.max(1.0), border), egui::StrokeKind::Inside);
            if !ctl.label.is_empty() {
                let tw = fonts::width(font, &ctl.label, size) * k;
                p.rect_filled(Rect::from_min_max(Pos2::new(r.min.x + 6.0 * k, top - 1.5), Pos2::new((r.min.x + 12.0 * k + tw).min(r.max.x), top + 1.5)), CornerRadius::ZERO, Color32::WHITE);
                text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), r.min.x + 9.0 * k, r.min.y + size * 0.9 * k, &ctl.label, fid, ink);
            }
        }
        ControlKind::Button | ControlKind::ImageButton => {
            p.rect_filled(r, CornerRadius::same(3), Color32::from_rgb(0xE5, 0xE7, 0xEB));
            p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, border), egui::StrokeKind::Inside);
            match (ctl.kind, tex) {
                (ControlKind::ImageButton, Some(t)) => image_mesh(p, t.id(), r.shrink(2.0 * k), 0.0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE),
                _ => {
                    let x = r.min.x + ((r.width() - fonts::width(font, &caption, size) * k) / 2.0).max(1.0);
                    text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), x, base, &caption, fid, ink);
                }
            }
        }
        ControlKind::Image => match tex {
            Some(t) => image_mesh(p, t.id(), r, 0.0, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE),
            None => {
                boxed();
                p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(0.6, hint));
                p.line_segment([r.right_top(), r.left_bottom()], Stroke::new(0.6, hint));
                text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), r.min.x + 4.0 * k, base, if ctl.label.is_empty() { "Bild" } else { &ctl.label }, fid, hint);
            }
        },
        ControlKind::Label => {
            text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), r.min.x, base, &caption, fid, ink);
        }
        ControlKind::NavBar => {
            boxed();
            let bw = (r.height() * 1.4).min(r.width() / 5.0).max(6.0);
            for (i, t) in ["|<", "<"].iter().enumerate() {
                let x0 = r.min.x + bw * i as f32;
                p.line_segment([Pos2::new(x0 + bw, r.min.y + 1.0), Pos2::new(x0 + bw, r.max.y - 1.0)], Stroke::new(0.6, Color32::from_rgb(0xD1, 0xD5, 0xDB)));
                text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), x0 + (bw - fonts::width(font, t, size) * k) / 2.0, base, t, fid.clone(), ink);
            }
            for (i, t) in [">", ">|"].iter().enumerate() {
                let x0 = r.max.x - bw * (2 - i) as f32;
                p.line_segment([Pos2::new(x0, r.min.y + 1.0), Pos2::new(x0, r.max.y - 1.0)], Stroke::new(0.6, Color32::from_rgb(0xD1, 0xD5, 0xDB)));
                text_at(&p.with_clip_rect(r.intersect(p.clip_rect())), x0 + (bw - fonts::width(font, t, size) * k) / 2.0, base, t, fid.clone(), ink);
            }
            let n = nav.1;
            let label = if n == 0 { "Keine Datensätze".to_string() } else { format!("Datensatz {} von {n}", nav.0 + 1) };
            let (x0, x1) = (r.min.x + 2.0 * bw, r.max.x - 2.0 * bw);
            let tw = fonts::width(font, &label, size) * k;
            text_at(&p.with_clip_rect(Rect::from_min_max(Pos2::new(x0, r.min.y), Pos2::new(x1.max(x0), r.max.y)).intersect(p.clip_rect())), x0 + ((x1 - x0 - tw) / 2.0).max(1.0), base, &label, fid.clone(), ink);
        }
        ControlKind::Table => {
            boxed();
            let cols = forms::table_cols(ctl);
            let rows = forms::table_rows(ctl);
            let rh = forms::TABLE_ROW_H * k;
            let cw = r.width() / cols as f32;
            let ts = size.min(forms::TABLE_ROW_H * 0.72);
            let grid = Color32::from_rgb(0xD1, 0xD5, 0xDB);
            let (reg, bold) = (FontKey { fam: Family::Sans, bold: false, italic: false }, FontKey { fam: Family::Sans, bold: true, italic: false });
            p.rect_filled(Rect::from_min_max(r.min + Vec2::splat(0.5), Pos2::new(r.max.x - 0.5, (r.min.y + rh).min(r.max.y - 0.5))), CornerRadius::ZERO, Color32::from_rgb(0xE5, 0xE7, 0xEB));
            for ci in 0..cols {
                let x0 = r.min.x + cw * ci as f32;
                if ci > 0 {
                    p.line_segment([Pos2::new(x0, r.min.y + 0.5), Pos2::new(x0, r.max.y - 0.5)], Stroke::new(0.6, grid));
                }
                let cp = p.with_clip_rect(Rect::from_min_max(Pos2::new(x0 + 1.0, r.min.y), Pos2::new(x0 + cw - 1.0, r.max.y)).intersect(p.clip_rect()));
                text_at(&cp, x0 + 3.0 * k, r.min.y + rh * 0.5 + ts * 0.35 * k, &forms::table_col_title(ctl, ci), super::font_id(bold, ts * k * fs), ink);
            }
            for (i, row) in rows.iter().enumerate() {
                let y0 = r.min.y + rh * (i as f32 + 1.0);
                if y0 + rh * 0.5 > r.max.y {
                    break;
                }
                p.line_segment([Pos2::new(r.min.x + 0.5, y0), Pos2::new(r.max.x - 0.5, y0)], Stroke::new(0.6, grid));
                for (ci, cell) in row.iter().enumerate() {
                    let x0 = r.min.x + cw * ci as f32;
                    let cp = p.with_clip_rect(Rect::from_min_max(Pos2::new(x0 + 1.0, r.min.y), Pos2::new(x0 + cw - 1.0, r.max.y)).intersect(p.clip_rect()));
                    text_at(&cp, x0 + 3.0 * k, y0 + rh * 0.5 + ts * 0.35 * k, cell, super::font_id(reg, ts * k * fs), ink);
                }
            }
        }
    }
    if ctl.noprint {
        // Hinweis auf dem Bildschirm: wird nicht gedruckt
        p.circle_filled(r.right_top(), 2.5 * k.max(1.0), Color32::from_rgb(0xF5, 0x9E, 0x0B));
    }
    if design {
        let col = Color32::from_rgb(0x25, 0x63, 0xEB);
        let rr = r.expand(1.5);
        let mut pts = vec![rr.left_top(), rr.right_top(), rr.right_bottom(), rr.left_bottom(), rr.left_top()];
        pts.dedup();
        p.extend(Shape::dashed_line(&pts, Stroke::new(1.0, col), 3.0, 2.0));
        // Griffe zum Ändern der Größe: rechts, unten, Ecke
        if !matches!(ctl.kind, ControlKind::Check | ControlKind::Radio) {
            let hs = 2.5 * k.max(1.0);
            for c0 in [Pos2::new(rr.max.x, rr.center().y), Pos2::new(rr.center().x, rr.max.y), rr.right_bottom()] {
                let hr = Rect::from_center_size(c0, Vec2::splat(hs * 2.0));
                p.rect_filled(hr, CornerRadius::ZERO, Color32::WHITE);
                p.rect_stroke(hr, CornerRadius::ZERO, Stroke::new(1.0, col), egui::StrokeKind::Inside);
            }
        }
    }
}

/// Wasserzeichen mittig, gedreht, mit Transparenz.
fn watermark(w: &Writer, p: &Painter, fs: f32, pr: Rect, pg: &Page, k: f32) {
    let wm = &w.d.set.watermark;
    let text = wm.text.trim();
    if text.is_empty() {
        return;
    }
    let font = FontKey::new(&wm.font, true, false);
    let angle = if wm.angle.is_finite() { wm.angle } else { 0.0 };
    let tw100 = fonts::width(font, text, 100.0).max(1.0);
    let avail = if angle.abs() % 180.0 < 1.0 { pg.w * 0.8 } else { pg.w.hypot(pg.h) * 0.6 };
    let size = (100.0 * avail / tw100).clamp(8.0, 150.0);
    let base = if wm.color == 0 { 0xFFC0C0C0 } else { wm.color | if wm.color >> 24 == 0 { 0xFF00_0000 } else { 0 } };
    let a = ((base >> 24) as f32 * (100 - wm.transparency.min(100)) as f32 / 100.0).round() as u8;
    if a == 0 {
        return;
    }
    let g = p.layout_no_wrap(text.to_string(), super::font_id(font, size * k * fs), alpha(base, a));
    let ang = -angle.to_radians();
    let (sz, cen) = (g.size(), pr.center());
    let (cs, sn) = (ang.cos(), ang.sin());
    let off = Vec2::new(-sz.x / 2.0 * cs + sz.y / 2.0 * sn, -sz.x / 2.0 * sn - sz.y / 2.0 * cs);
    p.add(egui::epaint::TextShape::new(cen + off, g, alpha(base, a)).with_angle(ang));
}

/// Absatzmarke ¶ (selbst gemalt): Stamm, Bauch, Höhe `h` mit Grundlinie bei `base`.
fn pilcrow(p: &Painter, x: f32, base: f32, h: f32, color: Color32) {
    let t = (h * 0.09).max(1.0);
    let top = base - h * 0.72;
    let r = h * 0.17;
    p.circle_filled(Pos2::new(x + r, top + r), r, color);
    p.rect_filled(Rect::from_min_max(Pos2::new(x + r, top), Pos2::new(x + r * 2.0 + t * 0.2, top + r * 2.0)), CornerRadius::ZERO, color);
    for sx in [x + r * 2.0, x + r * 2.0 + t * 2.0] {
        p.line_segment([Pos2::new(sx, top), Pos2::new(sx, base)], Stroke::new(t, color));
    }
    p.line_segment([Pos2::new(x + r, top), Pos2::new(x + r * 2.0 + t * 2.5, top)], Stroke::new(t, color));
}

/// Pfeil nach rechts (Tabulator) von `x0` bis `x1` auf Höhe `y`.
fn arrow(p: &Painter, x0: f32, x1: f32, y: f32, s: f32, color: Color32) {
    let st = Stroke::new((s * 0.08).max(1.0), color);
    let x1 = x1.max(x0 + s * 0.6);
    p.line_segment([Pos2::new(x0 + 1.0, y), Pos2::new(x1 - 1.0, y)], st);
    p.line_segment([Pos2::new(x1 - 1.0, y), Pos2::new(x1 - 1.0 - s * 0.25, y - s * 0.2)], st);
    p.line_segment([Pos2::new(x1 - 1.0, y), Pos2::new(x1 - 1.0 - s * 0.25, y + s * 0.2)], st);
}

/// Zeilenumbruch ↵ (selbst gemalt).
fn line_break(p: &Painter, x: f32, base: f32, s: f32, color: Color32) {
    let st = Stroke::new((s * 0.08).max(1.0), color);
    let (y0, y1) = (base - s * 0.6, base - s * 0.2);
    let x1 = x + s * 0.55;
    p.line_segment([Pos2::new(x1, y0), Pos2::new(x1, y1)], st);
    p.line_segment([Pos2::new(x1, y1), Pos2::new(x + 1.0, y1)], st);
    p.line_segment([Pos2::new(x + 1.0, y1), Pos2::new(x + s * 0.22, y1 - s * 0.16)], st);
    p.line_segment([Pos2::new(x + 1.0, y1), Pos2::new(x + s * 0.22, y1 + s * 0.16)], st);
}

/// Bereiche je Seite, die über den Text gelegt werden.
#[derive(Default)]
struct Over {
    sel: Vec<(usize, wl::Rect)>,
    find: Vec<(usize, wl::Rect, bool)>,
    pre: Vec<(usize, wl::Rect)>,
}

/// Zeichnet alle sichtbaren Seiten samt Überlagerungen.
pub(super) fn pages(w: &Writer, st: &mut State, ui: &egui::Ui, focused: bool, now: f64) -> Out {
    let mut out = Out::default();
    let lay = w.lay();
    let clip = ui.clip_rect();
    let base = ui.painter_at(clip);
    let pal = style::pal();
    let ready = fonts_ready(ui.ctx());
    if !ready {
        ui.ctx().request_repaint();
    }
    let fs = if ready { font_scale(st, &base) } else { 1.0 };
    let k = w.geo.k;
    // Überlagerungen einmal berechnen
    let mut ov = Over::default();
    if !w.zu.extra.is_empty() {
        for (a, b) in w.multi_ranges() {
            ov.sel.extend(lay.sel_rects(a, b));
        }
    } else if w.has_text_sel() {
        let (a, b) = w.sel();
        ov.sel = lay.sel_rects(a, b);
    }
    if let Some(cs) = w.cells {
        let (r0, c0, r1, c1) = cs.rect();
        for r in r0..=r1 {
            for cc in c0..=c1 {
                ov.sel.extend(lay.cell_rects(cs.story, cs.b, r, cc));
            }
        }
    }
    if w.find.open || w.find.mark_all {
        for (i, (a, b)) in w.find.hits.iter().enumerate().take(3000) {
            for (pg, r) in lay.sel_rects(*a, *b) {
                ov.find.push((pg, r, i == w.find.at));
            }
        }
    }
    if let Some((a, b)) = w.preedit() {
        ov.pre = lay.sel_rects(a, b);
    }
    let in_hf = match w.d.root_owner(w.cur.s).1 {
        Owner::Header(n) => Some((false, n)),
        Owner::Footer(n) => Some((true, n)),
        _ => None,
    };
    let web = w.view.web;
    for (pi, pg) in lay.pages.iter().enumerate() {
        let Some(&full) = w.geo.pages.get(pi) else { continue };
        // „Leerraum ausblenden“: nur der sichtbare Ausschnitt der Seite
        let pr = w.geo.vis.get(pi).copied().unwrap_or(full);
        if !pr.intersects(clip.expand(8.0)) {
            continue;
        }
        let m = Map { o: full.min, k };
        // Papier
        if !web {
            let sh = if pal.dark { 110 } else { 30 };
            base.rect_filled(pr.translate(Vec2::new(0.0, 2.0)).expand(1.5), CornerRadius::same(3), Color32::from_black_alpha(sh));
            base.rect_filled(pr.translate(Vec2::new(0.0, 0.5)).expand(0.5), CornerRadius::same(2), Color32::from_black_alpha(sh / 2));
        }
        base.rect_filled(pr, CornerRadius::ZERO, if pg.bg != 0 { col(pg.bg, 0xFFFFFFFF) } else { Color32::WHITE });
        let pp = base.with_clip_rect(pr.intersect(clip));
        if pg.bg_fill.is_set() {
            area(w, st, &pp, full, &pg.bg_fill, k);
        }
        // Textgitter
        if let Some(g) = pg.text_grid.as_ref().filter(|g| g.show) {
            let gc = { let c = col(g.color, 0xFFB0B0B0); Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110) };
            for (x0, y0, x1, y1) in g.strokes() {
                pp.line_segment([m.p(x0, y0), m.p(x1, y1)], Stroke::new(1.0, gc));
            }
        }
        // Raster (Extras ▸ Optionen ▸ Raster)
        if w.opts.grid_show && !web && w.opts.grid_size >= 2.0 && w.opts.grid_size * k >= 5.0 {
            let gc = Color32::from_rgba_unmultiplied(120, 140, 170, 70);
            let step = w.opts.grid_size * k;
            let (mut x, mut n) = (full.min.x, 0);
            while x <= full.max.x && n < 400 {
                pp.vline(x, full.y_range(), Stroke::new(1.0, gc));
                x += step;
                n += 1;
            }
            let (mut y, mut n) = (full.min.y, 0);
            while y <= full.max.y && n < 600 {
                pp.hline(full.x_range(), y, Stroke::new(1.0, gc));
                y += step;
                n += 1;
            }
        }
        // Zeilennummern
        for l in &pg.numbers {
            for s in &l.segs {
                seg(&pp, m, fs, l, s, ready);
            }
        }
        if ready {
            watermark(w, &pp, fs, pr, pg, k);
        }
        // Hilfslinien der Tabellen unter allem anderen
        if w.view.table_bounds {
            let hc = alpha(pal.dim, 70);
            for g in &pg.grids {
                let (y0, y1) = (g.rows.first().map(|r| r.1).unwrap_or(0.0), g.rows.last().map(|r| r.2).unwrap_or(0.0));
                for x in &g.xs {
                    pp.line_segment([m.p(*x, y0), m.p(*x, y1)], Stroke::new(1.0, hc));
                }
                let (x0, x1) = (g.xs.first().copied().unwrap_or(0.0), g.xs.last().copied().unwrap_or(0.0));
                for (i, (_, t, b)) in g.rows.iter().enumerate() {
                    if i == 0 {
                        pp.line_segment([m.p(x0, *t), m.p(x1, *t)], Stroke::new(1.0, hc));
                    }
                    pp.line_segment([m.p(x0, *b), m.p(x1, *b)], Stroke::new(1.0, hc));
                }
            }
        }
        // Inhalt
        let mut clips: Vec<Rect> = Vec::new();
        let mut p = pp.clone();
        let mut skip_to = 0usize;
        for (ii, it) in pg.items.iter().enumerate() {
            if ii < skip_to {
                continue;
            }
            match it {
                Item::RotStart { .. } => {
                    // senkrechter Text: Gruppe ungedreht rastern und gedreht als Fläche zeichnen
                    if let Some(zi) = pg.rots.iter().position(|z| z.first == ii) {
                        let z = &pg.rots[zi];
                        skip_to = z.last + 1;
                        rot_group(w, st, &p, m, pi, zi, z, &pg.items);
                    }
                }
                Item::RotEnd => {}
                Item::Fill { r, color } => {
                    p.rect_filled(m.r(r), CornerRadius::ZERO, col(*color, 0));
                }
                Item::Area { r, fill } => {
                    let sr = m.r(r);
                    if sr.intersects(p.clip_rect()) {
                        area(w, st, &p, sr, fill, k);
                    }
                }
                Item::Stroke { x0, y0, x1, y1, w: lw, color, style } => stroke_line(&p, m.p(*x0, *y0), m.p(*x1, *y1), lw * k, col(*color, INK), *style),
                Item::ClipStart(r) => {
                    let cur = clips.last().copied().unwrap_or(pp.clip_rect());
                    let n = m.r(r).intersect(cur);
                    clips.push(n);
                    p = pp.with_clip_rect(n);
                }
                Item::ClipEnd => {
                    clips.pop();
                    p = pp.with_clip_rect(clips.last().copied().unwrap_or(pp.clip_rect()));
                }
                Item::Line(l) => {
                    let lr = Rect::from_min_max(m.p(l.x.min(l.xs.first().copied().unwrap_or(l.x)) - 20.0, l.y), m.p(l.x + l.w + 20.0, l.y + l.h));
                    if !lr.intersects(p.clip_rect()) {
                        continue;
                    }
                    // Unterlagen: Feld- und Kommentarhinterlegung
                    for s in &l.segs {
                        let r = Rect::from_min_max(m.p(s.x, l.y), m.p(s.x + s.w, l.y + l.h));
                        if s.cmt != 0 {
                            let done = w.d.comments.iter().find(|x| x.id == s.cmt).is_some_and(|x| x.done);
                            if !done {
                                p.rect_filled(r, CornerRadius::ZERO, if w.opts.col_comment != 0 { alpha(w.opts.col_comment, 90) } else { Color32::from_rgba_unmultiplied(255, 214, 10, 70) });
                            }
                        } else if s.field && w.view.field_shading {
                            p.rect_filled(r, CornerRadius::ZERO, if w.opts.col_fields != 0 { col(w.opts.col_fields, 0xFFDEDEDE) } else { Color32::from_gray(222) });
                        }
                    }
                    for s in &l.segs {
                        seg(&p, m, fs, l, s, ready);
                    }
                    if let Some(lb) = &l.label {
                        match &lb.img {
                            Some(file) => bullet_image(w, st, &p, m, l, lb, file),
                            None => seg(&p, m, fs, l, lb, ready),
                        }
                    }
                    // Änderungsstrich am Rand
                    if w.view.show_changes {
                        if let Some(s) = l.segs.iter().find(|s| s.ins != 0 || s.del != 0) {
                            let x = (pg.body.x - 14.0).max(4.0);
                            let cl = c(owndraw_core::ownwrite::layout::engine::rev_color(&w.d, if s.ins != 0 { s.ins } else { s.del }));
                            pp.line_segment([m.p(x, l.y), m.p(x, l.y + l.h)], Stroke::new(2.0, cl));
                        }
                    }
                    // Vorlagen hervorheben, Kapitel falten
                    if l.root == 0 && (w.view.spot_para || w.view.spot_char || (l.first && l.story == 0)) {
                        if let Some(para) = w.d.para(Pos::new(l.story, l.b, 0)) {
                            if w.view.spot_para {
                                let x = (pg.body.x - 8.0).max(2.0);
                                pp.rect_filled(Rect::from_min_max(m.p(x, l.y), m.p(x + 3.0, l.y + l.h)), CornerRadius::ZERO, spot_color(&para.style));
                            }
                            if w.view.spot_char {
                                for s in &l.segs {
                                    if s.len == 0 {
                                        continue;
                                    }
                                    let (ri, _) = para.run_at(s.start);
                                    if let Some(run) = para.runs.get(ri).filter(|r| !r.a.cs.is_empty()) {
                                        let cc = spot_color(&run.a.cs);
                                        let r = Rect::from_min_max(m.p(s.x, l.y + l.h * 0.15), m.p(s.x + s.w, l.y + l.h));
                                        pp.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(cc.r(), cc.g(), cc.b(), 60));
                                        pp.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.5, cc));
                                    }
                                }
                            }
                            if l.first && l.story == 0 && w.d.styles.para_fmt(para).outline_level > 0 {
                                let folded = w.folds.contains(&l.b);
                                let ctr = m.p((pg.body.x - 16.0).max(9.0), l.y + l.h * 0.5);
                                let ar = Rect::from_center_size(ctr, Vec2::splat(16.0));
                                let resp = ui.interact(ar, egui::Id::unique(("w-fold", l.b)), egui::Sense::click());
                                let cl = if resp.hovered() { c(pal.text) } else { alpha(pal.dim, 170) };
                                let pts = if folded { vec![ctr + Vec2::new(-2.5, -4.0), ctr + Vec2::new(-2.5, 4.0), ctr + Vec2::new(3.5, 0.0)] } else { vec![ctr + Vec2::new(-4.0, -2.5), ctr + Vec2::new(4.0, -2.5), ctr + Vec2::new(0.0, 3.5)] };
                                pp.add(Shape::convex_polygon(pts, cl, Stroke::NONE));
                                if resp.clicked() {
                                    out.fold_toggle = Some(l.b);
                                }
                                resp.on_hover_text(if folded { "Kapitel ausklappen" } else { "Kapitel einklappen" });
                            }
                        }
                    }
                    if w.view.auto_spell && ready {
                        spell_line(w, st, &p, m, l);
                    }
                    if w.view.marks {
                        marks(w, &p, m, l, c(pal.accent));
                    }
                    if w.view.bookmarks {
                        bookmark_marks(w, &p, m, l, c(pal.accent));
                    }
                }
                Item::Frame(fb) => frame(w, st, &p, m, fb),
                Item::Inline(ib) => {
                    if let Some(Inline::Control(ctl)) = w.d.para(w.d.clamp(ib.pos)).and_then(|q| q.inline_at(ib.pos.o)) {
                        if ready {
                            let tex = if ctl.img.is_empty() || !matches!(ctl.kind, ControlKind::Image | ControlKind::ImageButton) {
                                None
                            } else {
                                let ctx = p.ctx().clone();
                                st.imgs.entry(ctl.img.clone()).or_insert_with(|| w.doc.images.files.get(&ctl.img).and_then(|b| objects::decode(b)).map(|pm| pixmap_tex(&ctx, format!("wimg-{}", ctl.img), &pm))).clone()
                            };
                            control(&p, fs, k, ctl, m.r(&ib.r), w.view.design, tex.as_ref(), (w.form_rec.unwrap_or(0), w.d.merge.as_ref().map_or(0, |m| m.rows.len())));
                        }
                    }
                }
            }
        }
        // Textbegrenzungen
        if w.view.text_bounds && !web {
            let bc = if w.opts.col_bounds != 0 { alpha(w.opts.col_bounds, 190) } else { alpha(pal.dim, 150) };
            let br = m.r(&pg.body);
            let l = 10.0f32.min(br.width() / 4.0);
            for (cn, dx, dy) in [(br.left_top(), -1.0, -1.0), (br.right_top(), 1.0, -1.0), (br.right_bottom(), 1.0, 1.0), (br.left_bottom(), -1.0, 1.0)] {
                pp.line_segment([cn, cn + Vec2::new(dx * l, 0.0)], Stroke::new(1.0, bc));
                pp.line_segment([cn, cn + Vec2::new(0.0, dy * l)], Stroke::new(1.0, bc));
            }
        }
        // Globaldokument: Teildokumente als verknüpfte Bereiche kennzeichnen (Leiste am linken Rand und Dateiname)
        if w.d.set.master && !web {
            use owndraw_core::ownwrite::master::{self, EntryKind};
            let ac = c(pal.accent);
            for e in master::entries(&w.d).iter().filter(|e| e.kind == EntryKind::Sub) {
                let mut ls = pg.lines().filter(|l| l.story == owndraw_core::ownwrite::BODY && (e.first..=e.last).contains(&l.b));
                let Some(a) = ls.next() else { continue };
                let z = ls.last().unwrap_or(a);
                let bar = m.r(&wl::Rect { x: pg.body.x - 7.0, y: a.y, w: 2.5, h: (z.y + z.h - a.y).max(2.0) });
                pp.rect_filled(bar, CornerRadius::ZERO, alpha(pal.accent, 160));
                if a.b == e.first && a.start == 0 {
                    let g = pp.layout_no_wrap(format!("Teildokument: {}", e.name), egui::FontId::proportional(style::fs::CAPTION), ac);
                    let at = bar.left_top() + Vec2::new(4.0, -g.size().y - 1.0);
                    pp.galley(at, g, ac);
                }
            }
        }
        if let Some((footer, name)) = &in_hf {
            if let Some(r) = if *footer { pg.footer } else { pg.header } {
                if pg.style == *name {
                    let r = m.r(&r);
                    let ac = c(pal.accent);
                    let q = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                    pp.extend(Shape::dashed_line(&q, Stroke::new(1.0, ac), 5.0, 3.0));
                    let label = format!("{} ({})", if *footer { "Fußzeile" } else { "Kopfzeile" }, name);
                    let g = pp.layout_no_wrap(label, egui::FontId::proportional(style::fs::CAPTION), c(pal.on_accent));
                    let at = if *footer { r.left_top() - Vec2::new(0.0, g.size().y + 4.0) } else { r.left_bottom() };
                    let tag = Rect::from_min_size(at, g.size() + Vec2::new(10.0, 4.0));
                    pp.rect_filled(tag, CornerRadius::same(3), ac);
                    pp.galley(tag.min + Vec2::new(5.0, 2.0), g, c(pal.on_accent));
                }
            }
        }
        // Suchtreffer, Auswahl, IME-Vorschlag
        for (_, r, cur) in ov.find.iter().filter(|x| x.0 == pi) {
            pp.rect_filled(m.r(r), CornerRadius::ZERO, if *cur { Color32::from_rgba_unmultiplied(255, 150, 0, 120) } else { Color32::from_rgba_unmultiplied(255, 220, 0, 90) });
        }
        let sc = if focused { alpha(pal.accent, 80) } else { Color32::from_rgba_unmultiplied(128, 128, 128, 70) };
        for (_, r) in ov.sel.iter().filter(|x| x.0 == pi) {
            let mut rr = m.r(r);
            if rr.width() < 2.0 {
                rr.max.x = rr.min.x + 3.0;
            }
            pp.rect_filled(rr, CornerRadius::ZERO, sc);
        }
        for (_, r) in ov.pre.iter().filter(|x| x.0 == pi) {
            let rr = m.r(r);
            pp.line_segment([rr.left_bottom() - Vec2::new(0.0, 1.0), rr.right_bottom() - Vec2::new(0.0, 1.0)], Stroke::new(1.5, c(INK)));
        }
    }
    // Schreibmarke
    if let Some(cr) = lay.caret(w.cur) {
        if let Some(pr) = w.geo.pages.get(cr.page) {
            let a = Pos2::new(pr.min.x + cr.x * k, pr.min.y + cr.y * k);
            let mut r = Rect::from_min_size(a, Vec2::new(1.5, (cr.h * k).max(4.0)));
            // senkrechter Text: Schreibmarke mitdrehen
            let zone = lay.caret_zone(w.cur).map(|(_, z)| z);
            let rot_pts = zone.as_ref().map(|z| {
                let (x0, y0) = z.fwd(cr.x, cr.y);
                let (x1, y1) = z.fwd(cr.x, cr.y + cr.h);
                (Pos2::new(pr.min.x + x0 * k, pr.min.y + y0 * k), Pos2::new(pr.min.x + x1 * k, pr.min.y + y1 * k))
            });
            if let Some((p0, p1)) = rot_pts {
                r = Rect::from_two_pos(p0, p1).expand(1.0);
            }
            out.caret = Some(r);
            let cur = (w.cur, w.rev);
            if cur != st.last_cur {
                st.last_cur = cur;
                st.blink = now;
            }
            let t = (now - st.blink).max(0.0) % 1.06;
            let show = t < 0.53;
            if focused && !w.has_sel() {
                if show && clip.intersects(r) {
                    if w.overwrite {
                        let ch = w.d.para(w.cur).and_then(|q| q.text().chars().nth(w.cur.o)).unwrap_or(' ');
                        let font = owndraw_core::ownwrite::edit::attr_at(&w.d, w.cur);
                        let _ = font;
                        let wd = (fonts::advance(FontKey::default(), ch, cr.h * 0.7) * k).max(4.0);
                        base.rect_filled(Rect::from_min_size(a, Vec2::new(wd, r.height())), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(29, 29, 36, 110));
                    } else if let Some((p0, p1)) = rot_pts {
                        base.line_segment([p0, p1], Stroke::new(1.5, c(INK)));
                    } else {
                        base.rect_filled(r, CornerRadius::ZERO, c(INK));
                    }
                }
                let wait = if show { 0.53 - t } else { 1.06 - t };
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.02)));
            }
        }
    }
    // Verkettete Textrahmen: Verbindungslinie zum Vorgänger und Nachfolger des gewählten Rahmens
    if let Some(sel) = w.sel_frame() {
        let fpos = |id: u32, end: bool| -> Option<Pos2> {
            let (pi, fb) = w.lay().frame_box(id)?;
            let pr = w.geo.pages.get(pi)?;
            let m = Map { o: pr.min, k: w.geo.k };
            let r = m.r(&fb.r);
            Some(if end { r.right_bottom() } else { r.left_top() })
        };
        let ac = c(pal.accent);
        let prev = owndraw_core::ownwrite::frames::chain_prev(&w.d, sel);
        let next = w.d.frames.get(&sel).map(|f| f.next).filter(|n| *n != 0);
        for (a, b) in [(prev, Some(sel)), (Some(sel), next)] {
            if let (Some(a), Some(b)) = (a, b) {
                if let (Some(pa), Some(pb)) = (fpos(a, true), fpos(b, false)) {
                    base.extend(Shape::dashed_line(&[pa, pb], Stroke::new(1.5, ac), 6.0, 3.0));
                    base.circle_filled(pa, 3.5, ac);
                    base.circle_filled(pb, 3.5, ac);
                }
            }
        }
    }
    // Weitere gewählte Objekte (Umschalt+Klick) und Gruppenrahmen
    for &id in &w.frame_extra {
        if let Some((pi, fb)) = w.lay().frame_box(id) {
            if let Some(pr) = w.geo.pages.get(pi) {
                let m = Map { o: pr.min, k: w.geo.k };
                let q = corners(m.r(&fb.r), if fb.rot.is_finite() { fb.rot } else { 0.0 });
                base.add(Shape::closed_line(q.to_vec(), Stroke::new(1.5, c(pal.accent))));
            }
        }
    }
    if let Some(g) = w.sel_frame().and_then(|id| w.d.frames.get(&id)).map(|f| f.group).filter(|g| *g != 0 && *g != w.group_open) {
        for (id, _) in w.d.frames.iter().filter(|(_, f)| f.group == g) {
            if Some(*id) == w.sel_frame() {
                continue;
            }
            if let Some((pi, fb)) = w.lay().frame_box(*id) {
                if let Some(pr) = w.geo.pages.get(pi) {
                    let m = Map { o: pr.min, k: w.geo.k };
                    let q = corners(m.r(&fb.r), if fb.rot.is_finite() { fb.rot } else { 0.0 });
                    base.add(Shape::closed_line(q.to_vec(), Stroke::new(1.0, c(pal.accent).gamma_multiply(0.6))));
                }
            }
        }
    }
    // Ziel beim Ziehen von Text
    if let Some(t) = w.zu.drop {
        if let Some(cr) = lay.caret(t) {
            if let Some(pr) = w.geo.pages.get(cr.page) {
                let a = Pos2::new(pr.min.x + cr.x * k, pr.min.y + cr.y * k);
                base.rect_filled(Rect::from_min_size(a, Vec2::new(2.0, (cr.h * k).max(4.0))), CornerRadius::ZERO, c(pal.accent));
            }
        }
    }
    // Ausgewähltes Objekt
    if let Some(h) = handles(w, st.touch) {
        let ac = c(pal.accent);
        let q = h.quad;
        base.add(Shape::closed_line(q.to_vec(), Stroke::new(1.5, ac)));
        // Hilfslinien beim Verschieben (Option „Hilfslinien beim Verschieben von Objekten“)
        if w.opts.guides && matches!(st.drag, Some(super::Drag::Move { moving: true, as_char: false, .. })) {
            if let Some(pr) = w.lay().frame_box(h.id).and_then(|(pi, _)| w.geo.pages.get(pi)) {
                let g = Stroke::new(1.0, ac.gamma_multiply(0.6));
                let (x0, x1) = (q.iter().map(|p| p.x).fold(f32::MAX, f32::min), q.iter().map(|p| p.x).fold(f32::MIN, f32::max));
                let (y0, y1) = (q.iter().map(|p| p.y).fold(f32::MAX, f32::min), q.iter().map(|p| p.y).fold(f32::MIN, f32::max));
                for x in [x0, (x0 + x1) / 2.0, x1] {
                    base.add(Shape::dashed_line(&[Pos2::new(x, pr.min.y), Pos2::new(x, pr.max.y)], g, 4.0, 4.0));
                }
                for y in [y0, (y0 + y1) / 2.0, y1] {
                    base.add(Shape::dashed_line(&[Pos2::new(pr.min.x, y), Pos2::new(pr.max.x, y)], g, 4.0, 4.0));
                }
            }
        }
        if w.crop == Some(h.id) {
            let ink = Color32::BLACK;
            let l = 12.0;
            for i in 0..4 {
                let (a, b0, b1) = (q[i], q[(i + 3) % 4], q[(i + 1) % 4]);
                for o in [b0, b1] {
                    let d = (o - a).normalized() * l;
                    base.line_segment([a, a + d], Stroke::new(4.0, ink));
                }
            }
            for (_, p) in h.pts.iter().skip(4) {
                base.circle_filled(*p, 3.5, ink);
            }
        } else {
            if let Some(rp) = h.rot {
                base.line_segment([(q[0] + q[1].to_vec2()) / 2.0, rp], Stroke::new(1.0, ac));
                base.circle(rp, h.size * 0.55, Color32::WHITE, Stroke::new(1.5, ac));
            }
            for (_, p) in &h.pts {
                let r = Rect::from_center_size(*p, Vec2::splat(h.size));
                base.rect_filled(r, CornerRadius::same(2), ac);
                base.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
            }
        }
        // Anker
        if let Some(ap) = h.anchor {
            let ac = c(pal.accent);
            let s = 6.0;
            base.circle_stroke(ap + Vec2::new(0.0, -s), s * 0.35, Stroke::new(1.3, ac));
            base.line_segment([ap + Vec2::new(0.0, -s * 0.65), ap + Vec2::new(0.0, s)], Stroke::new(1.3, ac));
            base.line_segment([ap + Vec2::new(-s * 0.6, -s * 0.2), ap + Vec2::new(s * 0.6, -s * 0.2)], Stroke::new(1.3, ac));
            let arc: Vec<Pos2> = (0..=8).map(|i| {
                let t = std::f32::consts::PI * i as f32 / 8.0;
                ap + Vec2::new(-t.cos() * s * 0.8, t.sin() * s * 0.8 + s * 0.2)
            }).collect();
            base.add(Shape::line(arc, Stroke::new(1.3, ac)));
        }
    }
    // Anfasser der Auswahl (Finger)
    if st.touch && w.has_text_sel() {
        for (_, p) in sel_handles(w) {
            base.circle(p, 9.0, c(pal.accent), Stroke::new(2.0, Color32::WHITE));
        }
    }
    out
}

thread_local! {
    /// Grammatikhinweise je Absatz (Story, Block): (Schlüsseltext, Hinweise).
    static GRAM: std::cell::RefCell<std::collections::HashMap<(u32, usize), (String, Vec<(usize, usize)>)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Rechtschreibung und Grammatik einer Zeile: rote Wellenlinie unter falschen Wörtern, blaue unter Grammatikhinweisen.
fn spell_line(w: &Writer, st: &mut State, p: &Painter, m: Map, l: &Line) {
    if l.end <= l.start {
        return;
    }
    let pos = Pos::new(l.story, l.b, 0);
    let Some(para) = w.d.para(pos) else { return };
    let text = para.text();
    let key = (l.story, l.b);
    // Schlüssel: Text, Sprachbereiche und Einstellungen der Prüfung (ändern sich ohne Textänderung)
    let spans = lang::doc::para_scopes(&w.d, pos);
    let sig = format!("{text}\u{1}{}\u{1}{}", lang::doc::signature(&spans), lang::generation());
    let fresh = st.spell.get(&key).is_none_or(|(t, _)| *t != sig);
    if fresh {
        if st.spell.len() > 4000 {
            st.spell.clear();
        }
        let bad = lang::misspelled_in(&text, &|i| lang::doc::scope_in(&spans, i));
        st.spell.insert(key, (sig.clone(), bad));
        // Grammatik: Sprache des ersten Buchstabens
        let first = text.chars().position(|c| c.is_alphabetic()).unwrap_or(0);
        let gram: Vec<(usize, usize)> = match lang::doc::scope_in(&spans, first) {
            lang::Scope::Lang(lg) => owndraw_core::ownwrite::grammar::check(&text, lg).into_iter().map(|i| (i.start, i.end.max(i.start + 1))).collect(),
            _ => Vec::new(),
        };
        GRAM.with(|g| {
            let mut g = g.borrow_mut();
            if g.len() > 4000 {
                g.clear();
            }
            g.insert(key, (sig, gram));
        });
    }
    let typing = (w.cur.s == l.story && w.cur.b == l.b).then_some(w.cur.o);
    let draw = |bad: &[(usize, usize)], col: Color32| {
        for &(a, e) in bad {
            if typing.is_some_and(|o| o >= a && o <= e) {
                continue;
            }
            let (s0, e0) = (a.max(l.start), e.min(l.end));
            if s0 >= e0 {
                continue;
            }
            let (Some(x0), Some(x1)) = (l.xs.get(s0 - l.start), l.xs.get(e0 - l.start)) else { continue };
            let y = m.p(0.0, l.base).y + (l.h * 0.12 * m.k).max(2.0);
            wave(p, m.p(*x0, 0.0).x, m.p(*x1, 0.0).x, y, 1.3, 2.5, Stroke::new(1.0, col));
        }
    };
    if let Some((_, bad)) = st.spell.get(&key) {
        draw(bad, c(style::pal().danger));
    }
    GRAM.with(|g| {
        if let Some((_, bad)) = g.borrow().get(&key) {
            draw(bad, Color32::from_rgb(60, 120, 235));
        }
    });
}

/// Formatierungszeichen einer Zeile: · Leerzeichen, Pfeil für Tabulator, ↵ Zeilenumbruch, ¶ Absatzende.
/// Textmarken in der Zeile: Klammern um Bereichsmarken, Fähnchen bei Marken ohne Ende (Ansicht ▸ Textmarken).
fn bookmark_marks(w: &Writer, p: &Painter, m: Map, l: &Line, color: Color32) {
    let Some(para) = w.d.para(Pos::new(l.story, l.b, 0)) else { return };
    let top = m.p(0.0, l.y).y + 1.0;
    let bot = m.p(0.0, l.y + l.h).y - 1.0;
    let st = Stroke::new(1.2, color);
    let has_end = |name: &str| {
        let story = w.d.story(l.story);
        (l.b..story.blocks.len().min(l.b + 200)).any(|b| story.para(b).is_some_and(|q| q.inlines().iter().any(|(_, i)| matches!(i, Inline::BookmarkEnd(n) if n == name))))
    };
    for (o, inl) in para.inlines() {
        if o < l.start || o > l.end || (o == l.end && !l.last) {
            continue;
        }
        let Some(x) = l.xs.get(o - l.start).map(|x| m.p(*x, 0.0).x) else { continue };
        match inl {
            Inline::Bookmark(name) if has_end(name) => {
                p.line_segment([Pos2::new(x, top), Pos2::new(x, bot)], st);
                p.line_segment([Pos2::new(x, top), Pos2::new(x + 3.0, top)], st);
                p.line_segment([Pos2::new(x, bot), Pos2::new(x + 3.0, bot)], st);
            }
            Inline::Bookmark(_) => {
                // Fähnchen
                p.line_segment([Pos2::new(x, top), Pos2::new(x, bot)], st);
                let f = (bot - top).clamp(6.0, 14.0) * 0.45;
                p.add(egui::Shape::convex_polygon(vec![Pos2::new(x, top), Pos2::new(x + f * 1.2, top + f * 0.5), Pos2::new(x, top + f)], color, Stroke::NONE));
            }
            Inline::BookmarkEnd(_) => {
                p.line_segment([Pos2::new(x, top), Pos2::new(x, bot)], st);
                p.line_segment([Pos2::new(x - 3.0, top), Pos2::new(x, top)], st);
                p.line_segment([Pos2::new(x - 3.0, bot), Pos2::new(x, bot)], st);
            }
            _ => {}
        }
    }
}

fn marks(w: &Writer, p: &Painter, m: Map, l: &Line, color: Color32) {
    let Some(para) = w.d.para(Pos::new(l.story, l.b, 0)) else { return };
    let size = l.segs.first().map(|s| s.size).unwrap_or(l.h * 0.8) * m.k;
    let by = m.p(0.0, l.base).y;
    if l.end > l.start {
        for (i, ch) in para.text().chars().enumerate().skip(l.start).take(l.end - l.start) {
            let (Some(x0), Some(x1)) = (l.xs.get(i - l.start), l.xs.get(i + 1 - l.start)) else { break };
            let (x0, x1) = (m.p(*x0, 0.0).x, m.p(*x1, 0.0).x);
            match ch {
                ' ' | '\u{a0}' if w.opts.mk_spaces => {
                    p.circle_filled(Pos2::new((x0 + x1) / 2.0, by - size * 0.3), (size * 0.06).max(1.0), color);
                }
                '\t' if w.opts.mk_tabs => arrow(p, x0, x1, by - size * 0.3, size, color),
                LINE_BREAK if w.opts.mk_breaks => line_break(p, x0, by, size, color),
                _ => {}
            }
        }
    }
    if l.last && w.opts.mk_paras {
        let x = m.p(l.xs.last().copied().unwrap_or(l.x), 0.0).x + 1.0;
        pilcrow(p, x, by, size, color);
    }
}

/// Griffe des ausgewählten Objekts (Bildschirm).
pub(super) struct Handles {
    pub id: u32,
    pub quad: [Pos2; 4],
    /// (Griff 0..8, Mitte).
    pub pts: Vec<(u8, Pos2)>,
    pub rot: Option<Pos2>,
    pub center: Pos2,
    pub anchor: Option<Pos2>,
    pub size: f32,
    pub r: wl::Rect,
}

/// Griffe berechnen (nur wenn ein Objekt ausgewählt ist und auf einer bekannten Seite steht).
pub(super) fn handles(w: &Writer, touch: bool) -> Option<Handles> {
    let id = w.sel_frame()?;
    let (pi, fb) = w.lay().frame_box(id)?;
    let pr = w.geo.pages.get(pi)?;
    let m = Map { o: pr.min, k: w.geo.k };
    let r = m.r(&fb.r);
    let rot = if fb.rot.is_finite() { fb.rot } else { 0.0 };
    let q = corners(r, rot);
    let mid = |a: Pos2, b: Pos2| Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let mut pts: Vec<(u8, Pos2)> = (0..4).map(|i| (i as u8, q[i])).collect();
    pts.extend([(4u8, mid(q[0], q[1])), (5, mid(q[1], q[2])), (6, mid(q[2], q[3])), (7, mid(q[3], q[0]))]);
    let f = w.d.frames.get(&id)?;
    let up = (mid(q[0], q[1]) - r.center()).normalized();
    let rot_p = (!f.protect[2] && !fb.inline || matches!(f.kind, FrameKind::Image(_) | FrameKind::Shape { .. })).then(|| mid(q[0], q[1]) + up * 22.0);
    let anchor = (!fb.inline).then(|| w.lay().caret(fb.anchor)).flatten().and_then(|c| w.geo.pages.get(c.page).map(|p| Pos2::new(p.min.x + c.x * w.geo.k, p.min.y + c.y * w.geo.k + 6.0)));
    Some(Handles { id, quad: q, pts, rot: rot_p, center: r.center(), anchor, size: if touch { 16.0 } else { 9.0 }, r: fb.r })
}

/// Anfasser an Anfang (`false`) und Ende (`true`) der Textauswahl (Bildschirm, unter der Zeile).
pub(super) fn sel_handles(w: &Writer) -> Vec<(bool, Pos2)> {
    let mut v = Vec::new();
    let (a, b) = w.sel();
    let cur_is_end = w.cur == b;
    for (p, is_b) in [(a, false), (b, true)] {
        if let Some(c) = w.lay().caret(p) {
            if let Some(pr) = w.geo.pages.get(c.page) {
                let end = if cur_is_end { is_b } else { !is_b };
                v.push((end, Pos2::new(pr.min.x + c.x * w.geo.k, pr.min.y + (c.y + c.h) * w.geo.k + 9.0)));
            }
        }
    }
    v
}

/// Kommentarspalte rechts neben den Seiten: Kärtchen mit Autor, Zeit, Text, Antworten und Knöpfen.
pub(super) fn comments(w: &Writer, ui: &mut egui::Ui, out: &mut Out, gap: f32) {
    if !w.view.show_comments || w.d.comments.is_empty() || w.view.web || super::super::narrow(ui.ctx()) {
        return;
    }
    let lay: &Layout = w.lay();
    let k = w.geo.k;
    let clip = ui.clip_rect();
    let pal = style::pal();
    let active = w.cur_comment();
    // Ankerstellen sammeln: (Spalten-x, y, Textpunkt, Kommentar)
    let mut items: Vec<(f32, f32, Pos2, usize)> = Vec::new();
    for (i, cm) in w.d.comments.iter().enumerate() {
        let Some((a, _)) = notes::comment_range(&w.d, cm.id) else { continue };
        let Some(cr) = lay.caret(a) else { continue };
        let Some(pr) = w.geo.pages.get(cr.page) else { continue };
        // rechte Kante der Reihe
        let right = w.geo.pages.iter().filter(|r| (r.min.y - pr.min.y).abs() < 1.0).map(|r| r.max.x).fold(pr.max.x, f32::max);
        let at = Pos2::new(pr.min.x + cr.x * k, pr.min.y + (cr.y + cr.h) * k);
        items.push((right + gap, at.y - cr.h * k, at, i));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut bottom: (f32, f32) = (f32::MIN, f32::MIN);
    let cw = SIDE_W - GAP - 4.0;
    for (x, y, at, i) in items {
        let y = if (bottom.0 - x).abs() < 1.0 { y.max(bottom.1 + 8.0) } else { y };
        let cm = &w.d.comments[i];
        if y > clip.max.y + 20.0 || y + 400.0 < clip.min.y {
            // geschätzte Höhe, damit die Reihenfolge stimmt
            bottom = (x, y + 90.0);
            continue;
        }
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, 2000.0));
        let is_active = active == Some(cm.id);
        let fr = style::card().stroke(Stroke::new(if is_active { 2.0 } else { 1.0 }, c(if is_active { pal.accent } else { pal.line }))).inner_margin(egui::Margin::same(style::sp::S as i8));
        let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(("w-cmt", cm.id)), |ui| {
            fr.show(ui, |ui| {
                ui.set_width(cw - 2.0 * style::sp::S - 2.0);
                if cm.done {
                    ui.multiply_opacity(0.6);
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&cm.author).strong().size(style::fs::SMALL));
                    ui.label(egui::RichText::new(cm.time.replace('T', " ").chars().take(16).collect::<String>()).size(style::fs::CAPTION).color(c(pal.dim)));
                });
                // Bearbeiten direkt in der Karte: Text liegt zwischen den Bildern im Speicher von egui
                let eid = egui::Id::unique("w-cmt-edit").with(cm.id);
                let editing: Option<String> = ui.data(|d| d.get_temp(eid));
                if let Some(mut t) = editing {
                    let r = super::super::widgets::text_multi(ui, &mut t, "Dein Kommentar …", 4);
                    r.request_focus();
                    let (mut save, mut cancel) = (false, false);
                    ui.horizontal(|ui| {
                        save = style::plain_btn(ui, "Speichern", 28.0).clicked();
                        cancel = style::plain_btn(ui, "Abbrechen", 28.0).clicked();
                    });
                    if save && !t.trim().is_empty() {
                        out.comment_edit = Some((cm.id, t.clone()));
                    }
                    if save || cancel {
                        ui.data_mut(|d| d.remove::<String>(eid));
                    } else {
                        ui.data_mut(|d| d.insert_temp(eid, t));
                    }
                } else {
                    super::super::widgets::rich_label(ui, &cm.text, style::fs::SMALL, ui.visuals().text_color());
                }
                for r in &cm.replies {
                    ui.add_space(style::sp::XS);
                    ui.label(egui::RichText::new(format!("{}: {}", r.author, owndraw_core::ownwrite::richtext::plain(&r.text))).size(style::fs::CAPTION).color(c(pal.dim)));
                }
                if cm.done {
                    ui.label(egui::RichText::new("Erledigt").size(style::fs::CAPTION).color(c(pal.dim)));
                }
                ui.add_space(style::sp::XS);
                let mut act = None;
                ui.horizontal_wrapped(|ui| {
                    if style::plain_btn(ui, "Bearbeiten", 28.0).on_hover_text("Kommentartext direkt in der Karte ändern").clicked() {
                        let eid = egui::Id::unique("w-cmt-edit").with(cm.id);
                        ui.data_mut(|d| d.insert_temp(eid, cm.text.clone()));
                    }
                    if style::plain_btn(ui, "Antworten", 28.0).on_hover_text("Auf diesen Kommentar antworten").clicked() {
                        act = Some(Cmd::CommentReply);
                    }
                    if style::plain_btn(ui, if cm.done { "Wieder öffnen" } else { "Erledigt" }, 28.0).on_hover_text("Als erledigt markieren oder wieder öffnen").clicked() {
                        act = Some(Cmd::CommentDone);
                    }
                    if style::plain_btn(ui, "Löschen", 28.0).on_hover_text("Kommentar löschen").clicked() {
                        act = Some(Cmd::CommentDelete);
                    }
                });
                act
            })
        });
        let card = resp.response.rect;
        let inner = resp.inner.inner;
        if let Some(a) = inner {
            out.comment = Some((cm.id, Some(a)));
        }
        out.cards.push((cm.id, card));
        // Verbindungslinie zur Textstelle
        let lc = if is_active { c(pal.accent) } else { alpha(0xFFE0A800, 200) };
        let p = ui.painter_at(clip);
        p.line_segment([at, Pos2::new(at.x, at.y + 1.0)], Stroke::new(1.0, lc));
        p.add(Shape::line(vec![at, Pos2::new(x - gap * 0.5, at.y), Pos2::new(x - gap * 0.5, card.min.y + 14.0), Pos2::new(card.min.x, card.min.y + 14.0)], Stroke::new(1.0, lc)));
        bottom = (x, card.max.y);
    }
}
