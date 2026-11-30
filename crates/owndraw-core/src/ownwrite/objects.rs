//! Objekte von OwnWrite zeichnen: Formen, Bilder, Zeichnungen, Formeln, Diagramme, Schriftgrafik.
//!
//! [`frame_ops`] liefert den Inhalt eines Rahmens als Vektor-Befehle im Koordinatenraum (0,0)–(w,h); der Aufrufer
//! ([`super::render`]) verschiebt/dreht ihn an die Stelle auf der Seite. Textrahmen malen hier nichts (ihr Text
//! kommt aus dem Satz).

use super::fonts::{self, Family, FontKey};
#[allow(unused_imports)]
use super::model::{ChartKind};
use super::model::{Arrow, Doc, Frame, FrameKind, Image, ShapeKind, StrokeStyle};
use super::props::{BorderStyle, Borders};
use crate::canvas::{Cap, Canvas, Paint, VOp};
use tiny_skia::{Path, PathBuilder, Pixmap, Rect as SkRect, Transform};

/// Bilddateien eines Dokuments (Dateiname → Rohdaten).
pub type Images = crate::ownwrite::io::Images;

/// Reihenfarben der Diagramme.
pub const SERIES: [u32; 6] = [0xFF2563EB, 0xFFF59E0B, 0xFF10B981, 0xFFEF4444, 0xFF8B5CF6, 0xFF64748B];
/// Standard-Tintenfarbe.
pub const INK: u32 = 0xFF1D1D24;

/// Bild-Datei → vormultipliziertes Pixmap.
pub fn decode(bytes: &[u8]) -> Option<Pixmap> {
    let im = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = im.dimensions();
    let mut pm = Pixmap::new(w, h)?;
    for (dst, px) in pm.pixels_mut().iter_mut().zip(im.pixels()) {
        let [r, g, b, a] = px.0;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(pm)
}

// ---------------------------------------------------------------- Hilfen

fn dimf(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.1, 100_000.0)
    } else {
        0.1
    }
}

/// Gefülltes Rechteck als Befehl.
pub fn rect_op(ops: &mut Vec<VOp>, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
    if color >> 24 == 0 {
        return;
    }
    if let Some(r) = SkRect::from_ltrb(x0.min(x1), y0.min(y1), x0.max(x1).max(x0.min(x1) + 0.01), y0.max(y1).max(y0.min(y1) + 0.01)) {
        ops.push(VOp::Fill(PathBuilder::from_rect(r), color));
    }
}

/// Gerade Linie der Breite `w` im Stil `style` (Doppellinien: zwei Linien mit je einem Drittel der Breite).
pub fn line_ops(ops: &mut Vec<VOp>, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, color: u32, style: BorderStyle) {
    let len = (x1 - x0).hypot(y1 - y0);
    if !(len > 0.0) || !len.is_finite() || !(w > 0.0) || color >> 24 == 0 {
        return;
    }
    let seg = |ops: &mut Vec<VOp>, ox: f32, oy: f32, lw: f32, round_cap: bool, dash: Option<(f32, f32)>| {
        let mut pb = PathBuilder::new();
        pb.move_to(x0 + ox, y0 + oy);
        pb.line_to(x1 + ox, y1 + oy);
        if let Some(path) = pb.finish() {
            ops.push(VOp::Stroke { path, color, width: lw, round_cap, dash });
        }
    };
    match style {
        BorderStyle::Solid => seg(ops, 0.0, 0.0, w, false, None),
        BorderStyle::Dotted => seg(ops, 0.0, 0.0, w, true, Some((0.01, w * 2.0))),
        BorderStyle::Dashed => seg(ops, 0.0, 0.0, w, false, Some((w * 4.0, w * 3.0))),
        BorderStyle::Double => {
            let (nx, ny) = (-(y1 - y0) / len, (x1 - x0) / len);
            let t = w / 3.0;
            seg(ops, nx * t, ny * t, t, false, None);
            seg(ops, -nx * t, -ny * t, t, false, None);
        }
    }
}

/// Befehle in einem Canvas-Aufnahmelauf erzeugen (Ausgaberaum = lokaler Raum, Maßstab 1).
fn record(w: f32, h: f32, f: impl FnOnce(&mut Canvas)) -> Vec<VOp> {
    let Some(mut pm) = Pixmap::new(1, 1) else { return Vec::new() };
    let mut c = Canvas::new(&mut pm);
    c.start_recording();
    f(&mut c);
    let (rec, _keep) = c.take_recording();
    rec.vector_ops(w, h)
}

/// Wendet eine Verschiebung/Drehung/Skalierung auf Befehle an.
pub fn transform_ops(ops: Vec<VOp>, t: Transform) -> Vec<VOp> {
    if t.is_identity() {
        return ops;
    }
    let s = (t.sx * t.sy - t.kx * t.ky).abs().sqrt();
    ops.into_iter()
        .filter_map(|op| match op {
            VOp::Fill(p, c) => p.transform(t).map(|p| VOp::Fill(p, c)),
            VOp::Stroke { path, color, width, round_cap, dash } => path.transform(t).map(|path| VOp::Stroke { path, color, width: width * s, round_cap, dash: dash.map(|(a, b)| (a * s, b * s)) }),
            VOp::Image(pm, m) => Some(VOp::Image(pm, m.post_concat(t))),
            VOp::Clip(p) => p.transform(t).map(VOp::Clip),
            o => Some(o),
        })
        .collect()
}

fn text_path(s: &str, font: FontKey, size: f32, x: f32, base: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let mut pen = x;
    for ch in s.chars() {
        fonts::outline(&mut pb, font, ch, pen, base, size);
        pen += fonts::advance(font, ch, size);
    }
    pb.finish()
}

pub(super) fn text_w(s: &str, font: FontKey, size: f32) -> f32 {
    fonts::width(font, s, size)
}

pub(super) fn put(c: &mut Canvas, s: &str, font: FontKey, size: f32, x: f32, base: f32, color: u32) {
    if let Some(p) = text_path(s, font, size, x, base) {
        c.draw_path(&p, &Paint::fill(color));
    }
}

// ---------------------------------------------------------------- Formen

fn poly(pts: &[(f32, f32)]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let (x, y) = pts.first()?;
    pb.move_to(*x, *y);
    for (x, y) in &pts[1..] {
        pb.line_to(*x, *y);
    }
    pb.close();
    pb.finish()
}

/// Skaliert Punkte so, dass sie das Rechteck 0..w × 0..h genau füllen.
fn fit_poly(pts: &[(f32, f32)], w: f32, h: f32) -> Option<Path> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in pts {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let (sx, sy) = (w / (x1 - x0).max(1e-6), h / (y1 - y0).max(1e-6));
    let v: Vec<(f32, f32)> = pts.iter().map(|(x, y)| ((x - x0) * sx, (y - y0) * sy)).collect();
    poly(&v)
}

/// Pfeil als Punktliste; `a` läuft entlang der Pfeilachse (0..len), `c` quer (0..thick); `dir`: 0 rechts, 1 links, 2 oben, 3 unten.
fn arrow(w: f32, h: f32, dir: u8) -> Option<Path> {
    let (len, thick) = if dir < 2 { (w, h) } else { (h, w) };
    let hl = (len * 0.45).min(thick * 0.5);
    let (m, t) = (thick / 2.0, thick * 0.2);
    let pts = [(0.0, m - t), (len - hl, m - t), (len - hl, 0.0), (len, m), (len - hl, thick), (len - hl, m + t), (0.0, m + t)];
    let map: Vec<(f32, f32)> = pts
        .iter()
        .map(|&(a, c)| match dir {
            0 => (a, c),
            1 => (len - a, c),
            2 => (c, len - a),
            _ => (c, a),
        })
        .collect();
    poly(&map)
}

/// Umriss einer Form in der Größe `w` × `h` (linke obere Ecke im Ursprung). Linie und Klammern sind offene Pfade.
pub fn shape_path(kind: ShapeKind, w: f32, h: f32) -> Option<Path> {
    shape_path_adj(kind, w, h, None)
}

/// Wie [`shape_path`], mit Ziehpunkt der Form.
pub fn shape_path_adj(kind: ShapeKind, w: f32, h: f32, adj: Option<f32>) -> Option<Path> {
    let (w, h) = (dimf(w), dimf(h));
    match kind {
        ShapeKind::Std(s) => super::shapes::std_path(s, w, h, adj),
        ShapeKind::Rect => poly(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]),
        ShapeKind::Round => crate::canvas::round_rect_path(0.0, 0.0, w, h, w.min(h) * 0.18),
        ShapeKind::Ellipse => {
            let mut pb = PathBuilder::new();
            pb.push_oval(SkRect::from_xywh(0.0, 0.0, w, h)?);
            pb.finish()
        }
        ShapeKind::Triangle => poly(&[(w / 2.0, 0.0), (w, h), (0.0, h)]),
        ShapeKind::Diamond => poly(&[(w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0)]),
        ShapeKind::Pentagon => {
            let pts: Vec<(f32, f32)> = (0..5).map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 5.0 - std::f32::consts::FRAC_PI_2;
                (a.cos(), a.sin())
            }).collect();
            fit_poly(&pts, w, h)
        }
        ShapeKind::Hexagon => poly(&[(w * 0.25, 0.0), (w * 0.75, 0.0), (w, h / 2.0), (w * 0.75, h), (w * 0.25, h), (0.0, h / 2.0)]),
        ShapeKind::Star => {
            let pts: Vec<(f32, f32)> = (0..10).map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
                let r = if i % 2 == 0 { 1.0 } else { 0.4 };
                (a.cos() * r, a.sin() * r)
            }).collect();
            fit_poly(&pts, w, h)
        }
        ShapeKind::Heart => {
            let mut pb = PathBuilder::new();
            let p = |x: f32, y: f32| (x * w, y * h);
            let m = |pb: &mut PathBuilder, x: f32, y: f32| {
                let (x, y) = p(x, y);
                pb.move_to(x, y)
            };
            let cu = |pb: &mut PathBuilder, a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
                let (a, b, c) = (p(a.0, a.1), p(b.0, b.1), p(c.0, c.1));
                pb.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1)
            };
            m(&mut pb, 0.5, 1.0);
            cu(&mut pb, (0.15, 0.75), (0.0, 0.45), (0.0, 0.3));
            cu(&mut pb, (0.0, 0.1), (0.15, 0.0), (0.27, 0.0));
            cu(&mut pb, (0.4, 0.0), (0.5, 0.1), (0.5, 0.25));
            cu(&mut pb, (0.5, 0.1), (0.6, 0.0), (0.73, 0.0));
            cu(&mut pb, (0.85, 0.0), (1.0, 0.1), (1.0, 0.3));
            cu(&mut pb, (1.0, 0.45), (0.85, 0.75), (0.5, 1.0));
            pb.close();
            pb.finish()
        }
        ShapeKind::Cloud => {
            let n = 8usize;
            let (cx, cy, rx, ry) = (w / 2.0, h / 2.0, w * 0.36, h * 0.3);
            let at = |i: usize, k: f32| {
                let a = std::f32::consts::TAU * i as f32 / n as f32;
                (cx + a.cos() * rx * k, cy + a.sin() * ry * k)
            };
            let mut pb = PathBuilder::new();
            let (x, y) = at(0, 1.0);
            pb.move_to(x, y);
            for i in 0..n {
                let a = std::f32::consts::TAU * (i as f32 + 0.5) / n as f32;
                let (qx, qy) = (cx + a.cos() * rx * 1.75, cy + a.sin() * ry * 1.75);
                let (x, y) = at(i + 1, 1.0);
                pb.quad_to(qx, qy, x, y);
            }
            pb.close();
            let p = pb.finish()?;
            let b = p.bounds();
            p.transform(Transform::from_row(w / b.width().max(1e-3), 0.0, 0.0, h / b.height().max(1e-3), -b.left() * w / b.width().max(1e-3), -b.top() * h / b.height().max(1e-3)))
        }
        ShapeKind::Plus => {
            let (a, b, c, d) = (w / 3.0, w * 2.0 / 3.0, h / 3.0, h * 2.0 / 3.0);
            poly(&[(a, 0.0), (b, 0.0), (b, c), (w, c), (w, d), (b, d), (b, h), (a, h), (a, d), (0.0, d), (0.0, c), (a, c)])
        }
        ShapeKind::Line => {
            let mut pb = PathBuilder::new();
            pb.move_to(0.0, h / 2.0);
            pb.line_to(w, h / 2.0);
            pb.finish()
        }
        ShapeKind::Arrow => arrow(w, h, 0),
        ShapeKind::ArrowLeft => arrow(w, h, 1),
        ShapeKind::ArrowUp => arrow(w, h, 2),
        ShapeKind::ArrowDown => arrow(w, h, 3),
        ShapeKind::DoubleArrow => {
            let hl = (w * 0.3).min(h * 0.5);
            let (m, t) = (h / 2.0, h * 0.2);
            poly(&[(0.0, m), (hl, 0.0), (hl, m - t), (w - hl, m - t), (w - hl, 0.0), (w, m), (w - hl, h), (w - hl, m + t), (hl, m + t), (hl, h)])
        }
        ShapeKind::Callout => {
            let b = h * 0.75;
            let r = w.min(b) * 0.15;
            let mut pb = PathBuilder::new();
            pb.move_to(r, 0.0);
            pb.line_to(w - r, 0.0);
            pb.quad_to(w, 0.0, w, r);
            pb.line_to(w, b - r);
            pb.quad_to(w, b, w - r, b);
            pb.line_to(w * 0.4, b);
            pb.line_to(w * 0.18, h);
            pb.line_to(w * 0.25, b);
            pb.line_to(r, b);
            pb.quad_to(0.0, b, 0.0, b - r);
            pb.line_to(0.0, r);
            pb.quad_to(0.0, 0.0, r, 0.0);
            pb.close();
            pb.finish()
        }
        ShapeKind::Bracket => {
            let mut pb = PathBuilder::new();
            pb.move_to(w, 0.0);
            pb.line_to(0.0, 0.0);
            pb.line_to(0.0, h);
            pb.line_to(w, h);
            pb.finish()
        }
        ShapeKind::Brace => {
            let (x, m) = (w / 2.0, h / 2.0);
            let mut pb = PathBuilder::new();
            pb.move_to(w, 0.0);
            pb.quad_to(x, 0.0, x, h * 0.18);
            pb.line_to(x, m - h * 0.12);
            pb.quad_to(x, m, 0.0, m);
            pb.quad_to(x, m, x, m + h * 0.12);
            pb.line_to(x, h * 0.82);
            pb.quad_to(x, h, w, h);
            pb.finish()
        }
    }
}

/// Strichmuster der Linienart bei Linienbreite `lw`.
pub fn stroke_dash(st: StrokeStyle, lw: f32) -> Option<(f32, f32)> {
    let lw = lw.max(0.5);
    match st {
        StrokeStyle::Solid => None,
        StrokeStyle::Dashed => Some((lw * 4.0, lw * 3.0)),
        StrokeStyle::Dotted => Some((0.01, lw * 2.2)),
    }
}

/// Linienende bei (x, y); `dir` = +1, wenn die Linie nach links vom Ende weg verläuft (Ende rechts), −1 am linken Ende.
fn line_end(c: &mut Canvas, kind: Arrow, x: f32, y: f32, dir: f32, lw: f32, color: u32) {
    if kind == Arrow::None {
        return;
    }
    let len = (lw * 4.0).max(6.0);
    let half = len * 0.4;
    // Spitze zeigt nach außen (in Richtung `dir`)
    let tip = (x + dir * if kind == Arrow::Circle || kind == Arrow::Diamond { 0.0 } else { lw * 0.3 }, y);
    let back = (tip.0 - dir * len, y);
    let mut pb = PathBuilder::new();
    match kind {
        Arrow::None => return,
        Arrow::Arrow => {
            pb.move_to(tip.0, tip.1);
            pb.line_to(back.0, y - half);
            pb.line_to(back.0, y + half);
            pb.close();
        }
        Arrow::Open => {
            pb.move_to(back.0, y - half);
            pb.line_to(tip.0, tip.1);
            pb.line_to(back.0, y + half);
        }
        Arrow::Circle => pb.push_circle(x - dir * len * 0.35, y, len * 0.35),
        Arrow::Diamond => {
            let m = x - dir * len * 0.4;
            pb.move_to(m + dir * len * 0.4, y);
            pb.line_to(m, y - half * 0.8);
            pb.line_to(m - dir * len * 0.4, y);
            pb.line_to(m, y + half * 0.8);
            pb.close();
        }
    }
    if let Some(p) = pb.finish() {
        if kind == Arrow::Open {
            c.draw_path(&p, &Paint::stroke(color, lw.max(0.5), Cap::Round));
        } else {
            c.draw_path(&p, &Paint::fill(color));
        }
    }
}

/// Offene Pfade (nur Strich, keine Füllung).
fn is_open(k: ShapeKind) -> bool {
    k.is_open()
}

// ---------------------------------------------------------------- Rahmen

/// Umrandung eines Kastens (Rahmenränder) als Linien innerhalb von (0,0)–(w,h).
pub fn borders_ops(ops: &mut Vec<VOp>, b: &Borders, w: f32, h: f32) {
    if b.t.visible() {
        line_ops(ops, 0.0, b.t.w / 2.0, w, b.t.w / 2.0, b.t.w, b.t.color, b.t.style);
    }
    if b.b.visible() {
        line_ops(ops, 0.0, h - b.b.w / 2.0, w, h - b.b.w / 2.0, b.b.w, b.b.color, b.b.style);
    }
    if b.l.visible() {
        line_ops(ops, b.l.w / 2.0, 0.0, b.l.w / 2.0, h, b.l.w, b.l.color, b.l.style);
    }
    if b.r.visible() {
        line_ops(ops, w - b.r.w / 2.0, 0.0, w - b.r.w / 2.0, h, b.r.w, b.r.color, b.r.style);
    }
}

/// Inhalt eines Rahmens im Raum (0,0)–(w,h): Hintergrund, Inhalt, Umrandung. Textrahmen: nichts (Text kommt aus dem Satz).
pub fn frame_ops(doc: &Doc, f: &Frame, w: f32, h: f32, imgs: &Images) -> Vec<VOp> {
    let _ = doc;
    let (w, h) = (dimf(w), dimf(h));
    let mut ops = Vec::new();
    if matches!(f.kind, FrameKind::Text { .. }) {
        return ops;
    }
    let b = &f.borders;
    if b.shadow > 0.0 && (b.any() || f.bg >> 24 != 0) {
        rect_op(&mut ops, b.shadow, b.shadow, w + b.shadow, h + b.shadow, if b.shadow_color >> 24 == 0 { 0xFF808080 } else { b.shadow_color });
    }
    // Hintergrund; bei Formen übernimmt die erweiterte Fläche die Füllung der Form (siehe unten)
    let shape_fill = matches!(f.kind, FrameKind::Shape { .. }) && f.fill.is_set();
    if !shape_fill {
        if f.fill.is_set() {
            ops.extend(super::fill::fill_rect_ops(&f.fill, 0.0, 0.0, w, h, imgs));
        } else if f.bg >> 24 != 0 {
            rect_op(&mut ops, 0.0, 0.0, w, h, f.bg);
        }
    } else if f.bg >> 24 != 0 {
        rect_op(&mut ops, 0.0, 0.0, w, h, f.bg);
    }
    match &f.kind {
        FrameKind::Text { .. } => {}
        FrameKind::Image(im) => image_ops(&mut ops, im, w, h, imgs),
        FrameKind::Shape { shape, fill, stroke, sw, .. } => {
            if let Some(p) = shape_path_adj(*shape, w, h, f.adj) {
                let lw = sw.max(0.5);
                let dash = stroke_dash(f.line, lw);
                let st_paint = |color: u32, width: f32| Paint { dash, ..Paint::stroke(color, width, Cap::Round) };
                if is_open(*shape) {
                    let col = if *stroke >> 24 != 0 { *stroke } else { INK };
                    ops.extend(record(w, h, |c| c.draw_path(&p, &st_paint(col, lw))));
                    if *shape == ShapeKind::Line {
                        // Pfeilenden: die Linie läuft waagerecht von links nach rechts
                        let (ys, ye) = (h / 2.0, h / 2.0);
                        ops.extend(record(w, h, |c| {
                            line_end(c, f.arrow_start, 0.0, ys, -1.0, lw, col);
                            line_end(c, f.arrow_end, w, ye, 1.0, lw, col);
                        }));
                    }
                } else {
                    let (fill, stroke, sw) = (*fill, *stroke, *sw);
                    if f.fill.is_set() {
                        ops.extend(super::fill::fill_path_ops(&f.fill, &p, imgs));
                    } else if fill >> 24 != 0 {
                        ops.extend(record(w, h, |c| c.draw_path(&p, &Paint::fill(fill))));
                    }
                    if stroke >> 24 != 0 && sw > 0.0 {
                        ops.extend(record(w, h, |c| c.draw_path(&p, &st_paint(stroke, sw))));
                    }
                }
            }
        }
        FrameKind::Drawing { strokes } => {
            ops.extend(record(w, h, |c| {
                for s in strokes {
                    if s.pts.len() < 2 {
                        continue;
                    }
                    let mut pb = PathBuilder::new();
                    pb.move_to(s.pts[0] * w, s.pts[1] * h);
                    if s.pts.len() < 4 {
                        pb.line_to(s.pts[0] * w + 0.01, s.pts[1] * h);
                    }
                    for q in s.pts[2..].chunks_exact(2) {
                        pb.line_to(q[0] * w, q[1] * h);
                    }
                    if let Some(p) = pb.finish() {
                        c.draw_path(&p, &Paint::stroke(if s.color >> 24 != 0 { s.color } else { INK }, s.w.max(0.25), Cap::Round));
                    }
                }
            }));
        }
        FrameKind::Formula { src } => {
            let fo = crate::math::layout(src, 16.0);
            if fo.w > 0.0 && fo.h > 0.0 && fo.w.is_finite() && fo.h.is_finite() {
                let k = (w / fo.w).min(h / fo.h);
                ops.extend(record(w, h, |c| {
                    c.translate((w - fo.w * k) / 2.0, (h - fo.h * k) / 2.0);
                    c.scale(k, k);
                    fo.draw(c, INK);
                }));
            }
        }
        FrameKind::Chart { kind, title, data, legend } => ops.extend(record(w, h, |c| super::chart::draw(c, *kind, title, data, *legend, &f.chart, w, h))),
        FrameKind::Code { kind, content, ecc, quiet, fg, bg, text } => ops.extend(record(w, h, |c| code_draw(c, *kind, content, *ecc, *quiet, *fg, *bg, *text, w, h))),
        FrameKind::Signature { name, title, email, hint, signed } => ops.extend(record(w, h, |c| signature_draw(c, name, title, email, hint, signed, w, h))),
        FrameKind::Path { nodes, closed, fill, stroke, sw } => {
            if let Some(p) = super::gfx::path_of(nodes, *closed, w, h) {
                let (fill, stroke, sw) = (*fill, *stroke, *sw);
                if *closed {
                    if f.fill.is_set() {
                        ops.extend(super::fill::fill_path_ops(&f.fill, &p, imgs));
                    } else if fill >> 24 != 0 {
                        ops.extend(record(w, h, |c| c.draw_path(&p, &Paint::fill(fill))));
                    }
                }
                let col = if stroke >> 24 != 0 { stroke } else { INK };
                if (stroke >> 24 != 0 || !*closed) && sw > 0.0 {
                    let lw = sw.max(0.5);
                    let dash = stroke_dash(f.line, lw);
                    ops.extend(record(w, h, |c| c.draw_path(&p, &Paint { dash, ..Paint::stroke(col, lw, Cap::Round) })));
                }
            }
        }
        FrameKind::Floating { src, name, border, preview, scroll, .. } => ops.extend(record(w, h, |c| floating_draw(c, src, name, *border, *scroll, preview, w, h))),
        FrameKind::Clip { id } => {
            if let Some((_, m)) = super::clipart::find(id) {
                ops.extend(super::clipart::motif_ops(m, w, h));
            } else {
                rect_op(&mut ops, 0.0, 0.0, w, h, 0xFFE5E7EB);
            }
        }
        FrameKind::Media { kind, name, dur, src, .. } => ops.extend(record(w, h, |c| media_draw(c, *kind, name, src, *dur, w, h))),
        FrameKind::Sheet { sheet } => ops.extend(record(w, h, |c| sheet_draw(c, sheet, w, h))),
        FrameKind::Fontwork { text, font, fill, stroke, curve } => {
            if let Some(p) = fontwork_path(text, font, *curve, f.fw, w, h) {
                let (fill, stroke) = (*fill, *stroke);
                let none = fill >> 24 == 0 && stroke >> 24 == 0;
                ops.extend(record(w, h, |c| {
                    if fill >> 24 != 0 || none {
                        c.draw_path(&p, &Paint::fill(if none { INK } else { fill }));
                    }
                    if stroke >> 24 != 0 {
                        c.draw_path(&p, &Paint::stroke(stroke, (h * 0.02).max(0.75), Cap::Round));
                    }
                }));
            }
        }
    }
    borders_ops(&mut ops, &f.borders, w, h);
    ops
}


/// QR-Code oder Strichcode als Vektorgrafik in den Kasten (0,0)–(w,h).
#[allow(clippy::too_many_arguments)]
fn code_draw(c: &mut Canvas, kind: super::barcode::CodeKind, content: &str, ecc: super::qr::Ecc, quiet: bool, fg: u32, bg: u32, text: bool, w: f32, h: f32) {
    let fg = if fg >> 24 == 0 { INK } else { fg };
    let bg = if bg >> 24 == 0 { 0xFFFF_FFFF } else { bg };
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let rect = |c: &mut Canvas, x: f32, y: f32, rw: f32, rh: f32, col: u32| {
        if let Some(r) = SkRect::from_xywh(x, y, rw, rh) {
            c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(col));
        }
    };
    if bg >> 24 != 0 {
        rect(c, 0.0, 0.0, w, h, bg);
    }
    if kind.is_qr() {
        let Some(qr) = super::qr::encode(content.as_bytes(), ecc, 1) else {
            put(c, "Zu viele Daten", font, (h / 8.0).clamp(6.0, 12.0), 2.0, h / 2.0, 0xFFB00020);
            return;
        };
        let q = if quiet { 4.0 } else { 0.0 };
        let n = qr.size as f32 + 2.0 * q;
        let m = w.min(h) / n;
        let (ox, oy) = ((w - m * n) / 2.0, (h - m * n) / 2.0);
        let mut pb = PathBuilder::new();
        for y in 0..qr.size {
            for x in 0..qr.size {
                if qr.get(x, y) {
                    if let Some(r) = SkRect::from_xywh(ox + (x as f32 + q) * m, oy + (y as f32 + q) * m, m + 0.02, m + 0.02) {
                        pb.push_rect(r);
                    }
                }
            }
        }
        if let Some(p) = pb.finish() {
            c.draw_path(&p, &Paint::fill(fg));
        }
        return;
    }
    let bars = match super::barcode::encode(kind, content) {
        Ok(b) => b,
        Err(e) => {
            put(c, &e, font, (h / 6.0).clamp(6.0, 10.0), 2.0, h / 2.0, 0xFFB00020);
            return;
        }
    };
    let qz = if quiet { 10.0 } else { 0.0 };
    let n = bars.modules.len() as f32 + 2.0 * qz;
    let m = w / n;
    let fs = (h * 0.16).clamp(5.0, 14.0);
    let bar_h = if text && !bars.text.is_empty() { h - fs * 1.3 } else { h };
    let mut pb = PathBuilder::new();
    let mut i = 0;
    while i < bars.modules.len() {
        if bars.modules[i] {
            let j = (i..bars.modules.len()).find(|&j| !bars.modules[j]).unwrap_or(bars.modules.len());
            if let Some(r) = SkRect::from_xywh((qz + i as f32) * m, 0.0, (j - i) as f32 * m, bar_h.max(1.0)) {
                pb.push_rect(r);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    if let Some(p) = pb.finish() {
        c.draw_path(&p, &Paint::fill(fg));
    }
    if text && !bars.text.is_empty() {
        let tw = text_w(&bars.text, font, fs);
        put(c, &bars.text, font, fs, ((w - tw) / 2.0).max(0.0), h - fs * 0.25, fg);
    }
}

/// Signaturzeile: Kreuz, Linie, darunter Name, Titel und E-Mail; oben der Hinweis in Grau. Mit verknüpfter digitaler
/// Signatur steht statt Hinweis und Kreuz der Signaturvermerk in Grün über der Linie.
#[allow(clippy::too_many_arguments)]
fn signature_draw(c: &mut Canvas, name: &str, title: &str, email: &str, hint: &str, signed: &str, w: f32, h: f32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let fs = (h / 7.0).clamp(7.0, 11.0);
    let ly = h * 0.55;
    if !signed.trim().is_empty() {
        let mut y = fs;
        for line in signed.lines().take(3) {
            put(c, line, FontKey { bold: y == fs, ..font }, fs * 0.95, 2.0, y.min(ly - 2.0), 0xFF15803D);
            y += fs * 1.15;
        }
    } else {
        if !hint.trim().is_empty() {
            put(c, hint, FontKey { italic: true, ..font }, fs * 0.9, 2.0, fs, 0xFF6B7280);
        }
        put(c, "X", font, fs * 1.8, 2.0, ly - 3.0, INK);
    }
    if let Some(r) = SkRect::from_xywh(0.0, ly, w, 0.75) {
        c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(INK));
    }
    let mut y = ly + fs * 1.2;
    for (i, t) in [name, title, email].into_iter().enumerate() {
        if !t.trim().is_empty() && y < h + fs {
            put(c, t, FontKey { bold: i == 0, ..font }, fs, 2.0, y, INK);
            y += fs * 1.2;
        }
    }
}

/// Schwebender Rahmen: Rand, Kopfzeile mit Name und Adresse, darunter die Vorschau (Textanfang der Datei) bzw. ein
/// Platzhalter; bei „Rollbalken ein“ ein angedeuteter Rollbalken rechts.
#[allow(clippy::too_many_arguments)]
fn floating_draw(c: &mut Canvas, src: &str, name: &str, border: u8, scroll: u8, preview: &str, w: f32, h: f32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    if let Some(r) = SkRect::from_xywh(0.0, 0.0, w, h) {
        c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(0xFFFFFFFF));
    }
    let fs = (h / 12.0).clamp(6.0, 10.0);
    let bar = (fs * 1.9).min(h);
    if let Some(r) = SkRect::from_xywh(0.0, 0.0, w, bar) {
        c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(0xFFE5E7EB));
    }
    let head = match (name.trim(), src.trim()) {
        ("", "") => "Schwebender Rahmen".to_string(),
        ("", s) => s.to_string(),
        (n, "") => n.to_string(),
        (n, s) => format!("{n} – {s}"),
    };
    let maxc = ((w - 6.0) / (fs * 0.52)).max(1.0) as usize;
    let clipc = |t: &str| -> String {
        if t.chars().count() > maxc { format!("{}…", t.chars().take(maxc.saturating_sub(1)).collect::<String>()) } else { t.to_string() }
    };
    put(c, &clipc(&head), FontKey { bold: true, ..font }, fs, 3.0, bar * 0.68, 0xFF374151);
    let mut y = bar + fs * 1.4;
    let lines: Vec<&str> = preview.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        let msg = if src.trim().is_empty() { "Keine Adresse oder Datei angegeben" } else { "Inhalt wird beim Export als Webseite eingebettet" };
        put(c, &clipc(msg), FontKey { italic: true, ..font }, fs, 3.0, y, 0xFF6B7280);
    } else {
        for l in lines {
            if y > h - 2.0 {
                break;
            }
            put(c, &clipc(l.trim()), font, fs, 3.0, y, INK);
            y += fs * 1.25;
        }
    }
    if scroll == 1 && w > 12.0 && h > bar + 8.0 {
        if let Some(r) = SkRect::from_xywh(w - 6.0, bar, 6.0, h - bar) {
            c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(0xFFF3F4F6));
        }
        if let Some(r) = SkRect::from_xywh(w - 5.0, bar + 2.0, 4.0, ((h - bar) * 0.3).max(4.0)) {
            c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(0xFF9CA3AF));
        }
    }
    if border != 2 {
        if let Some(r) = SkRect::from_xywh(0.25, 0.25, (w - 0.5).max(0.1), (h - 0.5).max(0.1)) {
            c.draw_path(&PathBuilder::from_rect(r), &Paint::stroke(0xFF6B7280, 0.75, Cap::Butt));
        }
    }
}

/// Bild mit Zuschnitt und Spiegelung.
fn image_ops(ops: &mut Vec<VOp>, im: &Image, w: f32, h: f32, imgs: &Images) {
    let Some(pm) = imgs.get(&im.file).and_then(|b| super::imgfx::decode_fx(b, &im.fx)) else {
        rect_op(ops, 0.0, 0.0, w, h, 0xFFE5E7EB);
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(w, h);
        pb.move_to(w, 0.0);
        pb.line_to(0.0, h);
        if let Some(path) = pb.finish() {
            ops.push(VOp::Stroke { path, color: 0xFF9CA3AF, width: 0.75, round_cap: false, dash: None });
        }
        return;
    };
    let cr = |v: f32| if v.is_finite() { v.clamp(0.0, 0.95) } else { 0.0 };
    let (mut cl, ct, mut cr_, cb) = (cr(im.crop[0]), cr(im.crop[1]), cr(im.crop[2]), cr(im.crop[3]));
    if cl + cr_ > 0.98 {
        cl = 0.0;
        cr_ = 0.0;
    }
    let ctb = if ct + cb > 0.98 { (0.0, 0.0) } else { (ct, cb) };
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let (x0, x1) = ((cl * fw).round().min(fw - 1.0), ((1.0 - cr_) * fw).round().max(1.0));
    let (y0, y1) = ((ctb.0 * fh).round().min(fh - 1.0), ((1.0 - ctb.1) * fh).round().max(1.0));
    let (x1, y1) = (x1.max(x0 + 1.0), y1.max(y0 + 1.0));
    let pm = if x0 > 0.0 || y0 > 0.0 || x1 < fw || y1 < fh {
        match tiny_skia::IntRect::from_xywh(x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32).and_then(|r| pm.clone_rect(r)) {
            Some(c) => c,
            None => pm,
        }
    } else {
        pm
    };
    let (pw, ph) = (pm.width() as f32, pm.height() as f32);
    let mut t = Transform::from_row(w / pw, 0.0, 0.0, h / ph, 0.0, 0.0);
    if im.flip_h {
        t = t.post_concat(Transform::from_row(-1.0, 0.0, 0.0, 1.0, w, 0.0));
    }
    if im.flip_v {
        t = t.post_concat(Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, h));
    }
    ops.push(VOp::Save);
    if let Some(r) = SkRect::from_xywh(0.0, 0.0, w, h) {
        ops.push(VOp::Clip(PathBuilder::from_rect(r)));
    }
    ops.push(VOp::Image(pm, t));
    ops.push(VOp::Restore);
}

// ---------------------------------------------------------------- Schriftgrafik

/// Text entlang eines Bogens; `curve` −1..1 (0 = gerade, 1 = Halbkreis nach oben gewölbt, negativ = nach unten),
/// anschließend auf (0,0)–(w,h) eingepasst.
pub(super) fn fontwork_path(text: &str, font: &str, curve: f32, shape: super::model::FwShape, w: f32, h: f32) -> Option<Path> {
    use super::model::FwShape;
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    if text.trim().is_empty() {
        return None;
    }
    let key = FontKey::new(font, true, false);
    let size = 100.0;
    let tw = text_w(&text, key, size).max(1.0);
    let mut curve = if curve.is_finite() { curve.clamp(-1.5, 1.5) } else { 0.0 };
    match shape {
        FwShape::ArcDown => curve = if curve.abs() < 0.05 { -0.6 } else { -curve.abs() },
        FwShape::Circle => curve = 2.0,
        _ => {}
    }
    let theta = curve * std::f32::consts::PI;
    let mut all = PathBuilder::new();
    if theta.abs() < 0.01 {
        let mut pen = 0.0;
        for ch in text.chars() {
            fonts::outline(&mut all, key, ch, pen, 0.0, size);
            pen += fonts::advance(key, ch, size);
        }
    } else {
        let r = tw / theta.abs();
        let mut pen = 0.0;
        for ch in text.chars() {
            let adv = fonts::advance(key, ch, size);
            if !ch.is_whitespace() {
                let mut g = PathBuilder::new();
                fonts::outline(&mut g, key, ch, -adv / 2.0, 0.0, size);
                if let Some(gp) = g.finish() {
                    let s = pen + adv / 2.0;
                    let phi = (s / r - theta.abs() / 2.0) * theta.signum();
                    // Bogenmitte oben (curve > 0): Grundlinie auf dem Kreis, Zeichen stehen außen
                    let (px, py, rot) = if theta > 0.0 { (r * phi.sin(), -r * phi.cos(), phi) } else { (r * phi.sin(), r * phi.cos(), -phi) };
                    let t = Transform::from_translate(px, py).pre_concat(Transform::from_rotate(rot.to_degrees()));
                    if let Some(q) = gp.transform(t) {
                        all.push_path(&q);
                    }
                }
            }
            pen += adv;
        }
    }
    let mut p = all.finish()?;
    if theta.abs() < 0.01 && !matches!(shape, FwShape::Plain | FwShape::ArcDown | FwShape::Circle) {
        p = fw_warp(&p, shape)?;
    }
    let b = p.bounds();
    let (bw, bh) = (b.width().max(1e-3), b.height().max(1e-3));
    let m = 0.04;
    let (mx, my) = (w * m, h * m);
    let t = Transform::from_row((w - 2.0 * mx) / bw, 0.0, 0.0, (h - 2.0 * my) / bh, mx - b.left() * (w - 2.0 * mx) / bw, my - b.top() * (h - 2.0 * my) / bh);
    p.transform(t)
}

/// Verzerrt eine gerade Schrift entlang der Form (Welle, Wölbung, Dreieck …): x → u 0..1, y → v 0..1 (oben 0).
fn fw_warp(p: &Path, shape: super::model::FwShape) -> Option<Path> {
    use super::model::FwShape;
    use tiny_skia::PathSegment as S;
    let b = p.bounds();
    let (bw, bh) = (b.width().max(1e-3), b.height().max(1e-3));
    let pi = std::f32::consts::PI;
    let f = |pt: tiny_skia::Point| -> tiny_skia::Point {
        let u = ((pt.x - b.left()) / bw).clamp(0.0, 1.0);
        let v = (pt.y - b.top()) / bh;
        let (nx, ny) = match shape {
            FwShape::Wave => (u, v + 0.45 * (2.0 * pi * u).sin()),
            FwShape::DoubleWave => (u, v + 0.3 * (4.0 * pi * u).sin()),
            FwShape::Inflate => {
                let k = 0.45 + 0.55 * (pi * u).sin();
                (u, 0.5 + (v - 0.5) * k)
            }
            FwShape::Deflate => {
                let k = 1.0 - 0.55 * (pi * u).sin();
                (u, 0.5 + (v - 0.5) * k)
            }
            FwShape::TriangleUp => {
                let k = 0.25 + 0.75 * (1.0 - (2.0 * u - 1.0).abs());
                (u, 1.0 - (1.0 - v) * k)
            }
            FwShape::TriangleDown => {
                let k = 0.25 + 0.75 * (1.0 - (2.0 * u - 1.0).abs());
                (u, v * k)
            }
            FwShape::FadeRight => {
                let k = 1.0 - 0.65 * u;
                (u, 0.5 + (v - 0.5) * k)
            }
            FwShape::SlantUp => {
                let k = 0.35 + 0.65 * u;
                (u, 1.0 - (1.0 - v) * k)
            }
            _ => (u, v),
        };
        tiny_skia::Point::from_xy(b.left() + nx * bw, b.top() + ny * bh)
    };
    // Kurven werden vorher in kurze Strecken zerlegt, damit die Verzerrung glatt bleibt.
    let mut pb = PathBuilder::new();
    let mut cur = tiny_skia::Point::from_xy(0.0, 0.0);
    let n = 8;
    for seg in p.segments() {
        match seg {
            S::MoveTo(a) => {
                pb.move_to(f(a).x, f(a).y);
                cur = a;
            }
            S::LineTo(a) => {
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let q = tiny_skia::Point::from_xy(cur.x + (a.x - cur.x) * t, cur.y + (a.y - cur.y) * t);
                    pb.line_to(f(q).x, f(q).y);
                }
                cur = a;
            }
            S::QuadTo(c1, a) => {
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let m = 1.0 - t;
                    let q = tiny_skia::Point::from_xy(m * m * cur.x + 2.0 * m * t * c1.x + t * t * a.x, m * m * cur.y + 2.0 * m * t * c1.y + t * t * a.y);
                    pb.line_to(f(q).x, f(q).y);
                }
                cur = a;
            }
            S::CubicTo(c1, c2, a) => {
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let m = 1.0 - t;
                    let q = tiny_skia::Point::from_xy(m * m * m * cur.x + 3.0 * m * m * t * c1.x + 3.0 * m * t * t * c2.x + t * t * t * a.x, m * m * m * cur.y + 3.0 * m * m * t * c1.y + 3.0 * m * t * t * c2.y + t * t * t * a.y);
                    pb.line_to(f(q).x, f(q).y);
                }
                cur = a;
            }
            S::Close => pb.close(),
        }
    }
    pb.finish()
}

/// Medienrahmen: Platzhalter mit Abspielzeichen, Name, Art und Dauer.
fn media_draw(c: &mut Canvas, kind: super::media::MediaKind, name: &str, src: &str, dur: f32, w: f32, h: f32) {
    use super::media::MediaKind;
    let video = kind == MediaKind::Video;
    let (bg, fg, sub) = if video { (0xFF1F2937, 0xFFFFFFFF, 0xFFD1D5DB) } else { (0xFFE8EEF8, 0xFF1E3A8A, 0xFF475569) };
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    if let Some(r) = SkRect::from_xywh(0.0, 0.0, w, h) {
        c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(bg));
    }
    let r = (h * 0.28).clamp(8.0, 28.0).min(w / 4.0).max(4.0);
    let (cx, cy) = if video { (w / 2.0, h / 2.0 - h * 0.08) } else { (r + 10.0, h / 2.0) };
    if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
        c.draw_path(&circle, &Paint::fill(if video { 0xCCFFFFFF } else { 0xFF2563EB }));
    }
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.3, cy - r * 0.45);
    pb.line_to(cx + r * 0.5, cy);
    pb.line_to(cx - r * 0.3, cy + r * 0.45);
    pb.close();
    if let Some(t) = pb.finish() {
        c.draw_path(&t, &Paint::fill(if video { 0xFF1F2937 } else { 0xFFFFFFFF }));
    }
    let fs = (h * 0.13).clamp(6.0, 12.0);
    let title = if name.trim().is_empty() { super::media::base_name(src) } else { name.to_string() };
    let mut title = if title.is_empty() { kind.label().to_string() } else { title };
    let avail = if video { w - 8.0 } else { (w - (2.0 * r + 24.0)).max(10.0) };
    while title.chars().count() > 1 && text_w(&title, font, fs) > avail {
        title.pop();
        title.pop();
        title.push('…');
        if text_w(&title, font, fs) <= avail || title.chars().count() <= 2 {
            break;
        }
        title.pop();
    }
    let info = if dur > 0.0 { format!("{} · {}", kind.label(), super::media::time_text(dur)) } else { kind.label().to_string() };
    if video {
        let tw = text_w(&title, font, fs);
        put(c, &title, font, fs, ((w - tw) / 2.0).max(2.0), h - fs * 1.9, fg);
        let iw = text_w(&info, font, fs * 0.9);
        put(c, &info, font, fs * 0.9, ((w - iw) / 2.0).max(2.0), h - fs * 0.6, sub);
    } else {
        let x = 2.0 * r + 24.0;
        put(c, &title, FontKey { bold: true, ..font }, fs, x, h / 2.0 - fs * 0.2, fg);
        put(c, &info, font, fs * 0.9, x, h / 2.0 + fs * 1.2, sub);
    }
}

/// Tabellendokument: Raster mit Zellwerten, Überschriftszeile und Köpfen.
fn sheet_draw(c: &mut Canvas, sh: &super::sheet::Sheet, w: f32, h: f32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let shown = sh.shown();
    let (nr, nc) = (sh.nrows(), sh.ncols());
    let rh = if sh.row_h.is_finite() { sh.row_h.clamp(6.0, 400.0) } else { 18.0 };
    let fs = (rh * 0.55).clamp(5.0, 14.0);
    let hdr_w = if sh.headers { 22.0 } else { 0.0 };
    let hdr_h = if sh.headers { rh } else { 0.0 };
    let rect = |c: &mut Canvas, x: f32, y: f32, rw: f32, rh: f32, col: u32| {
        if rw > 0.0 && rh > 0.0 {
            if let Some(r) = SkRect::from_xywh(x, y, rw, rh) {
                c.draw_path(&PathBuilder::from_rect(r), &Paint::fill(col));
            }
        }
    };
    rect(c, 0.0, 0.0, w, h, 0xFFFFFFFF);
    let line = 0xFFBFC5CE;
    // Spaltenbreiten auf die Rahmenbreite abbilden
    let total: f32 = (0..nc).map(|i| sh.col_width(i)).sum::<f32>().max(1.0);
    let k = ((w - hdr_w) / total).clamp(0.05, 20.0);
    let mut xs = vec![hdr_w];
    for i in 0..nc {
        xs.push(xs[i] + sh.col_width(i) * k);
    }
    let clip_to = |s: &str, avail: f32, bold: bool| -> String {
        let f = FontKey { bold, ..font };
        let mut t = s.to_string();
        while t.chars().count() > 1 && text_w(&t, f, fs) > avail {
            t.pop();
        }
        t
    };
    if sh.headers {
        rect(c, 0.0, 0.0, w, hdr_h, 0xFFEEF0F4);
        rect(c, 0.0, 0.0, hdr_w, h, 0xFFEEF0F4);
        for i in 0..nc {
            let t = super::sheet::col_name(i);
            let tw = text_w(&t, font, fs);
            put(c, &t, font, fs, xs[i] + ((xs[i + 1] - xs[i] - tw) / 2.0).max(0.0), hdr_h * 0.5 + fs * 0.35, 0xFF475569);
        }
    }
    for r in 0..nr {
        let y = hdr_h + r as f32 * rh;
        if y > h {
            break;
        }
        if sh.headers {
            let t = (r + 1).to_string();
            let tw = text_w(&t, font, fs);
            put(c, &t, font, fs, ((hdr_w - tw) / 2.0).max(0.0), y + rh * 0.5 + fs * 0.35, 0xFF475569);
        }
        for col in 0..nc {
            let cell = sh.get(r, col);
            let head = sh.head_row && r == 0;
            let bg = cell.map_or(0, |x| x.bg);
            if bg >> 24 != 0 {
                rect(c, xs[col], y, xs[col + 1] - xs[col], rh, bg);
            } else if head {
                rect(c, xs[col], y, xs[col + 1] - xs[col], rh, 0xFFDDE6F5);
            }
            let txt = shown.text.get(r).and_then(|x| x.get(col)).cloned().unwrap_or_default();
            if txt.is_empty() {
                continue;
            }
            let bold = head || cell.is_some_and(|x| x.bold);
            let colr = if shown.red[r][col] { 0xFFC0392B } else { INK };
            let avail = (xs[col + 1] - xs[col] - 4.0).max(2.0);
            let t = clip_to(&txt, avail, bold);
            let f = FontKey { bold, ..font };
            let tw = text_w(&t, f, fs);
            let x = if shown.right[r][col] { (xs[col + 1] - tw - 2.0).max(xs[col] + 1.0) } else { xs[col] + 2.0 };
            put(c, &t, f, fs, x, y + rh * 0.5 + fs * 0.35, colr);
        }
    }
    if sh.grid {
        let mut pb = PathBuilder::new();
        for r in 0..=nr {
            let y = hdr_h + r as f32 * rh;
            if y > h + 0.5 {
                break;
            }
            pb.move_to(0.0, y);
            pb.line_to(w, y);
        }
        for x in &xs {
            pb.move_to(*x, 0.0);
            pb.line_to(*x, h);
        }
        if let Some(p) = pb.finish() {
            c.draw_path(&p, &Paint::stroke(line, 0.5, Cap::Butt));
        }
    }
    if let Some(r) = SkRect::from_xywh(0.25, 0.25, (w - 0.5).max(0.5), (h - 0.5).max(0.5)) {
        c.draw_path(&PathBuilder::from_rect(r), &Paint::stroke(0xFF8A94A6, 0.75, Cap::Butt));
    }
}

// ---------------------------------------------------------------- Diagramme

fn nice_num(x: f32, round: bool) -> f32 {
    let e = 10f32.powf(x.log10().floor());
    let f = x / e;
    let nf = if round {
        if f < 1.5 { 1.0 } else if f < 3.0 { 2.0 } else if f < 7.0 { 5.0 } else { 10.0 }
    } else if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    nf * e
}

/// „Schöne“ Teilstriche: (untere Grenze, obere Grenze, Schrittweite) mit etwa `n` Strichen.
pub fn nice_ticks(lo: f32, hi: f32, n: usize) -> (f32, f32, f32) {
    let (lo, hi) = if lo.is_finite() && hi.is_finite() { (lo, hi) } else { (0.0, 1.0) };
    let hi = if hi - lo <= 0.0 { lo + 1.0 } else { hi };
    let range = nice_num(hi - lo, false);
    let step = nice_num(range / (n.max(2) - 1) as f32, true);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

#[allow(dead_code)]
fn tick_values(lo: f32, hi: f32, step: f32) -> Vec<f32> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < 60 {
        let x = lo + step * i as f32;
        if x > hi + step * 0.001 {
            break;
        }
        v.push(if x.abs() < step * 1e-4 { 0.0 } else { x });
        i += 1;
    }
    v
}

#[allow(dead_code)]
fn fmt_tick(v: f32, step: f32) -> String {
    let dec = (-(step.log10().floor())).max(0.0) as usize;
    let s = format!("{v:.dec$}");
    s.replace('.', ",")
}

/// Zahlenwerte eines Diagramms: (Beschriftungen, Reihen (Name, Werte)).
pub fn chart_series(data: &[Vec<String>]) -> (Vec<String>, Vec<(String, Vec<f32>)>) {
    let ncol = data.iter().map(Vec::len).max().unwrap_or(0);
    let labels: Vec<String> = data.iter().skip(1).map(|r| r.first().cloned().unwrap_or_default()).collect();
    let mut series = Vec::new();
    for c in 1..ncol {
        let name = data.first().and_then(|r| r.get(c)).cloned().unwrap_or_default();
        let vals = data.iter().skip(1).map(|r| r.get(c).and_then(|x| x.trim().replace(',', ".").parse::<f32>().ok()).filter(|x| x.is_finite()).unwrap_or(0.0)).collect();
        series.push((name, vals));
    }
    (labels, series)
}

// ---------------------------------------------------------------- Raster

/// Rahmeninhalt als transparentes Rasterbild mit `k` Pixel je pt (für Texturen der Oberfläche und Exporte).
pub fn frame_pixmap(doc: &Doc, f: &Frame, k: f32, imgs: &Images) -> Option<Pixmap> {
    let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
    let (w, h) = (dimf(f.w), dimf(f.h));
    let (pw, ph) = ((w * k).ceil().clamp(1.0, 4096.0), (h * k).ceil().clamp(1.0, 4096.0));
    let mut pm = Pixmap::new(pw as u32, ph as u32)?;
    let ops = frame_ops(doc, f, w, h, imgs);
    super::render::raster_ops(&mut pm, &ops, Transform::from_scale(pw / w, ph / h));
    Some(pm)
}

/// Rahmeninhalt als PNG (für Exporte).
pub fn frame_png(doc: &Doc, f: &Frame, k: f32, imgs: &Images) -> Option<Vec<u8>> {
    frame_pixmap(doc, f, k, imgs)?.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::props::Border;

    fn frame(kind: FrameKind) -> Frame {
        Frame { kind, w: 200.0, h: 120.0, ..Frame::default() }
    }
    fn dark(pm: &Pixmap) -> usize {
        pm.pixels().iter().filter(|p| p.alpha() > 128).count()
    }

    #[test]
    fn jede_form_liefert_einen_pfad() {
        for k in ShapeKind::ALL {
            for (w, h) in [(100.0, 60.0), (10.0, 200.0), (0.0, 0.0), (f32::NAN, 5.0)] {
                let p = shape_path(k, w, h).unwrap_or_else(|| panic!("{k:?} {w}x{h}"));
                let b = p.bounds();
                assert!(b.right() <= dimf(w) + 0.01 && b.bottom() <= dimf(h) + 0.01, "{k:?} liegt im Rahmen");
                assert!(b.left() >= -0.01 && b.top() >= -0.01);
            }
        }
        assert_eq!(ShapeKind::ALL.len(), 20);
    }

    #[test]
    fn formen_fuellen_ihren_kasten() {
        // Fünfeck, Stern und Raute berühren alle vier Kanten
        for k in [ShapeKind::Pentagon, ShapeKind::Star, ShapeKind::Diamond, ShapeKind::Hexagon, ShapeKind::Plus] {
            let b = shape_path(k, 80.0, 50.0).unwrap().bounds();
            assert!(b.width() > 79.0 && b.height() > 49.0, "{k:?}");
        }
    }

    #[test]
    fn pfeile_zeigen_in_ihre_richtung() {
        let r = shape_path(ShapeKind::Arrow, 100.0, 40.0).unwrap();
        assert!(r.points().iter().any(|q| (q.x - 100.0).abs() < 0.01 && (q.y - 20.0).abs() < 0.01));
        let l = shape_path(ShapeKind::ArrowLeft, 100.0, 40.0).unwrap();
        assert!(l.points().iter().any(|q| q.x.abs() < 0.01 && (q.y - 20.0).abs() < 0.01));
        let u = shape_path(ShapeKind::ArrowUp, 40.0, 100.0).unwrap();
        assert!(u.points().iter().any(|q| q.y.abs() < 0.01 && (q.x - 20.0).abs() < 0.01));
        let d = shape_path(ShapeKind::ArrowDown, 40.0, 100.0).unwrap();
        assert!(d.points().iter().any(|q| (q.y - 100.0).abs() < 0.01 && (q.x - 20.0).abs() < 0.01));
    }

    #[test]
    fn formen_werden_gezeichnet() {
        let doc = Doc::new();
        for k in ShapeKind::ALL {
            let f = frame(FrameKind::Shape { shape: k, fill: 0xFFCC2222, stroke: 0xFF000000, sw: 1.5, story: 0 });
            let ops = frame_ops(&doc, &f, f.w, f.h, &Images::new());
            assert!(!ops.is_empty(), "{k:?}");
            let pm = frame_pixmap(&doc, &f, 1.0, &Images::new()).unwrap();
            assert!(dark(&pm) > 20, "{k:?} hat sichtbare Pixel");
        }
        // Rechteck: Füllung innen
        let f = frame(FrameKind::Shape { shape: ShapeKind::Rect, fill: 0xFF2040C0, stroke: 0, sw: 0.0, story: 0 });
        let pm = frame_pixmap(&doc, &f, 1.0, &Images::new()).unwrap();
        let px = pm.pixel(100, 60).unwrap();
        assert!(px.blue() > 150 && px.red() < 80);
    }

    #[test]
    fn diagramme_aller_arten() {
        let doc = Doc::new();
        let data: Vec<Vec<String>> = [["", "Nord", "Süd"], ["Q1", "10", "15,5"], ["Q2", "20", "8"], ["Q3", "35", "-4"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        for k in ChartKind::ALL {
            for legend in [true, false] {
                let f = frame(FrameKind::Chart { kind: k, title: "Umsatz".into(), data: data.clone(), legend });
                assert!(frame_ops(&doc, &f, f.w, f.h, &Images::new()).len() > 5, "{k:?}");
                let pm = frame_pixmap(&doc, &f, 2.0, &Images::new()).unwrap();
                assert!(dark(&pm) > 200, "{k:?}");
            }
        }
        // leere und kaputte Daten
        for d in [vec![], vec![vec![]], vec![vec!["a".to_string()]], vec![vec!["".to_string(), "x".to_string()], vec!["y".to_string(), "abc".to_string()]]] {
            for k in ChartKind::ALL {
                let f = frame(FrameKind::Chart { kind: k, title: String::new(), data: d.clone(), legend: true });
                let _ = frame_ops(&doc, &f, f.w, f.h, &Images::new());
            }
        }
        // Säulen: Reihenfarbe 1 und 2 kommen vor
        let f = frame(FrameKind::Chart { kind: ChartKind::Bar, title: String::new(), data, legend: true });
        let pm = frame_pixmap(&doc, &f, 1.0, &Images::new()).unwrap();
        let has = |c: u32| pm.pixels().iter().any(|p| (p.red() as i32 - ((c >> 16) & 255) as i32).abs() < 6 && (p.green() as i32 - ((c >> 8) & 255) as i32).abs() < 6 && (p.blue() as i32 - (c & 255) as i32).abs() < 6 && p.alpha() == 255);
        assert!(has(SERIES[0]) && has(SERIES[1]));
    }

    #[test]
    fn schoene_teilstriche() {
        assert_eq!(nice_ticks(0.0, 35.0, 5), (0.0, 40.0, 10.0));
        assert_eq!(nice_ticks(0.0, 1.0, 5), (0.0, 1.0, 0.2));
        let (lo, hi, s) = nice_ticks(-4.0, 35.0, 5);
        assert!(lo <= -4.0 && hi >= 35.0 && s > 0.0);
        let (lo, hi, _) = nice_ticks(0.0, 0.0, 5);
        assert!(hi > lo);
        assert_eq!(fmt_tick(2.5, 0.5), "2,5");
        assert_eq!(fmt_tick(20.0, 10.0), "20");
    }

    #[test]
    fn zeichnung_formel_schriftgrafik() {
        let doc = Doc::new();
        let d = frame(FrameKind::Drawing { strokes: vec![crate::ownwrite::Stroke { color: 0xFFFF0000, w: 3.0, pts: vec![0.1, 0.1, 0.9, 0.9, 0.9, 0.2] }, crate::ownwrite::Stroke { color: 0, w: 2.0, pts: vec![0.5, 0.5] }, crate::ownwrite::Stroke::default()] });
        let pm = frame_pixmap(&doc, &d, 1.0, &Images::new()).unwrap();
        assert!(pm.pixels().iter().any(|p| p.red() > 200 && p.alpha() > 200));
        let fo = frame(FrameKind::Formula { src: "\\frac{a}{b}+x^2".into() });
        assert!(!frame_ops(&doc, &fo, fo.w, fo.h, &Images::new()).is_empty());
        assert!(dark(&frame_pixmap(&doc, &fo, 2.0, &Images::new()).unwrap()) > 50);
        for curve in [0.0, 0.5, 1.0, -0.8, f32::NAN] {
            let f = frame(FrameKind::Fontwork { text: "Hallo Welt".into(), font: "OwnDraw Serif".into(), fill: 0xFF3050A0, stroke: 0xFF000000, curve });
            assert!(!frame_ops(&doc, &f, f.w, f.h, &Images::new()).is_empty(), "{curve}");
            let pm = frame_pixmap(&doc, &f, 1.0, &Images::new()).unwrap();
            assert!(dark(&pm) > 300, "{curve}");
        }
        let leer = frame(FrameKind::Fontwork { text: "  ".into(), font: String::new(), fill: 0, stroke: 0, curve: 0.0 });
        assert!(frame_ops(&doc, &leer, 50.0, 20.0, &Images::new()).is_empty());
    }

    #[test]
    fn bild_zuschnitt_spiegeln_fehlend() {
        let doc = Doc::new();
        // 2x1 Pixel: links rot, rechts blau
        let mut src = Pixmap::new(2, 1).unwrap();
        src.pixels_mut()[0] = tiny_skia::ColorU8::from_rgba(255, 0, 0, 255).premultiply();
        src.pixels_mut()[1] = tiny_skia::ColorU8::from_rgba(0, 0, 255, 255).premultiply();
        let mut imgs = Images::new();
        imgs.insert("a.png".into(), src.encode_png().unwrap());
        let img = |crop: [f32; 4], fh: bool| Frame { kind: FrameKind::Image(Image { file: "a.png".into(), crop, nat_w: 2.0, nat_h: 1.0, flip_h: fh, flip_v: false, ..Default::default() }), w: 40.0, h: 20.0, ..Frame::default() };
        let at = |f: &Frame, x: u32| {
            let pm = frame_pixmap(&doc, f, 1.0, &imgs).unwrap();
            let p = pm.pixel(x, 10).unwrap();
            (p.red(), p.blue())
        };
        let f = img([0.0; 4], false);
        assert!(at(&f, 5).0 > 200 && at(&f, 35).1 > 200);
        let f = img([0.0; 4], true);
        assert!(at(&f, 5).1 > 200 && at(&f, 35).0 > 200);
        let f = img([0.5, 0.0, 0.0, 0.0], false);
        assert!(at(&f, 5).1 > 200 && at(&f, 35).1 > 200, "rechte Hälfte füllt alles");
        let f = Frame { kind: FrameKind::Image(Image { file: "fehlt.png".into(), ..Image::default() }), w: 40.0, h: 20.0, ..Frame::default() };
        let ops = frame_ops(&doc, &f, 40.0, 20.0, &imgs);
        assert!(!ops.is_empty());
        let kaputt = img([2.0, f32::NAN, 1.0, -3.0], false);
        let _ = frame_ops(&doc, &kaputt, 40.0, 20.0, &imgs);
        imgs.insert("a.png".into(), vec![1, 2, 3]);
        let _ = frame_ops(&doc, &f, 40.0, 20.0, &imgs);
    }

    #[test]
    fn hintergrund_rand_textrahmen() {
        let doc = Doc::new();
        let mut f = frame(FrameKind::Shape { shape: ShapeKind::Rect, fill: 0, stroke: 0, sw: 0.0, story: 0 });
        f.bg = 0xFFFFE0A0;
        f.borders = Borders::all(Border::solid(4.0, 0xFF000000), 2.0);
        let pm = frame_pixmap(&doc, &f, 1.0, &Images::new()).unwrap();
        let (rand, innen) = (pm.pixel(1, 60).unwrap(), pm.pixel(100, 60).unwrap());
        assert!(rand.red() < 40 && innen.red() > 200 && innen.blue() < 200);
        let t = Frame { bg: 0xFFFF0000, ..Frame::default() };
        assert!(frame_ops(&doc, &t, 100.0, 50.0, &Images::new()).is_empty());
        for st in [BorderStyle::Solid, BorderStyle::Dotted, BorderStyle::Dashed, BorderStyle::Double] {
            let mut ops = Vec::new();
            line_ops(&mut ops, 0.0, 0.0, 50.0, 0.0, 2.0, 0xFF000000, st);
            assert!(!ops.is_empty());
        }
        let mut ops = Vec::new();
        line_ops(&mut ops, 5.0, 5.0, 5.0, 5.0, 2.0, 0xFF000000, BorderStyle::Solid);
        assert!(ops.is_empty());
    }

    #[test]
    fn befehle_verschieben() {
        let doc = Doc::new();
        let f = frame(FrameKind::Shape { shape: ShapeKind::Rect, fill: 0xFF000000, stroke: 0xFF000000, sw: 2.0, story: 0 });
        let ops = transform_ops(frame_ops(&doc, &f, 10.0, 10.0, &Images::new()), Transform::from_translate(100.0, 50.0).post_concat(Transform::from_scale(2.0, 2.0)));
        match &ops[0] {
            VOp::Fill(p, _) => assert!(p.bounds().left() > 199.0),
            _ => panic!(),
        }
        assert!(ops.iter().any(|o| matches!(o, VOp::Stroke { width, .. } if (*width - 4.0).abs() < 1e-3)));
    }
}
