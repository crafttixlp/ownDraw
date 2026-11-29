//! Objekte von OwnWrite zeichnen: Formen, Bilder, Zeichnungen, Formeln, Diagramme, Schriftgrafik.
//!
//! [`frame_ops`] liefert den Inhalt eines Rahmens als Vektor-Befehle im Koordinatenraum (0,0)–(w,h); der Aufrufer
//! ([`super::render`]) verschiebt/dreht ihn an die Stelle auf der Seite. Textrahmen malen hier nichts (ihr Text
//! kommt aus dem Satz).

use super::fonts::{self, Family, FontKey};
use super::model::{Arrow, ChartKind, Doc, Frame, FrameKind, Image, ShapeKind, StrokeStyle};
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

fn text_w(s: &str, font: FontKey, size: f32) -> f32 {
    fonts::width(font, s, size)
}

fn put(c: &mut Canvas, s: &str, font: FontKey, size: f32, x: f32, base: f32, color: u32) {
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
    let (w, h) = (dimf(w), dimf(h));
    match kind {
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
    matches!(k, ShapeKind::Line | ShapeKind::Bracket | ShapeKind::Brace)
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
    if f.bg >> 24 != 0 {
        rect_op(&mut ops, 0.0, 0.0, w, h, f.bg);
    }
    match &f.kind {
        FrameKind::Text { .. } => {}
        FrameKind::Image(im) => image_ops(&mut ops, im, w, h, imgs),
        FrameKind::Shape { shape, fill, stroke, sw, .. } => {
            if let Some(p) = shape_path(*shape, w, h) {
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
                    ops.extend(record(w, h, |c| {
                        if fill >> 24 != 0 {
                            c.draw_path(&p, &Paint::fill(fill));
                        }
                        if stroke >> 24 != 0 && sw > 0.0 {
                            c.draw_path(&p, &st_paint(stroke, sw));
                        }
                    }));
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
        FrameKind::Chart { kind, title, data, legend } => ops.extend(record(w, h, |c| chart(c, *kind, title, data, *legend, w, h))),
        FrameKind::Fontwork { text, font, fill, stroke, curve } => {
            if let Some(p) = fontwork_path(text, font, *curve, w, h) {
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
fn fontwork_path(text: &str, font: &str, curve: f32, w: f32, h: f32) -> Option<Path> {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    if text.trim().is_empty() {
        return None;
    }
    let key = FontKey::new(font, true, false);
    let size = 100.0;
    let tw = text_w(&text, key, size).max(1.0);
    let curve = if curve.is_finite() { curve.clamp(-1.5, 1.5) } else { 0.0 };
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
    let p = all.finish()?;
    let b = p.bounds();
    let (bw, bh) = (b.width().max(1e-3), b.height().max(1e-3));
    let m = 0.04;
    let (mx, my) = (w * m, h * m);
    let t = Transform::from_row((w - 2.0 * mx) / bw, 0.0, 0.0, (h - 2.0 * my) / bh, mx - b.left() * (w - 2.0 * mx) / bw, my - b.top() * (h - 2.0 * my) / bh);
    p.transform(t)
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

fn chart(c: &mut Canvas, kind: ChartKind, title: &str, data: &[Vec<String>], legend: bool, w: f32, h: f32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let bold = FontKey { bold: true, ..font };
    let small = 8.0;
    let (labels, series) = chart_series(data);
    let mut top = 8.0;
    if !title.trim().is_empty() {
        let tw = text_w(title, bold, 12.0);
        put(c, title, bold, 12.0, ((w - tw) / 2.0).max(2.0), 18.0, INK);
        top = 28.0;
    }
    // Legende unten
    let names: Vec<String> = if kind == ChartKind::Pie { labels.clone() } else { series.iter().map(|s| s.0.clone()).collect() };
    let show_leg = legend && names.iter().any(|n| !n.trim().is_empty());
    let leg_h = if show_leg { 18.0 } else { 0.0 };
    if show_leg {
        let total: f32 = names.iter().map(|n| text_w(n, font, small) + 22.0).sum();
        let mut x = ((w - total) / 2.0).max(4.0);
        for (i, n) in names.iter().enumerate() {
            c.draw_rect(x, h - 13.0, x + 8.0, h - 5.0, &Paint::fill(SERIES[i % SERIES.len()]));
            put(c, n, font, small, x + 11.0, h - 5.5, 0xFF4A4A55);
            x += text_w(n, font, small) + 22.0;
        }
    }
    let avail_bottom = h - 6.0 - leg_h;
    if kind == ChartKind::Pie {
        let vals: Vec<f32> = series.first().map(|s| s.1.iter().map(|v| v.max(0.0)).collect()).unwrap_or_default();
        let sum: f32 = vals.iter().sum();
        if sum <= 0.0 {
            return;
        }
        let r = ((avail_bottom - top) / 2.0).min(w / 2.0 - 8.0).max(4.0);
        let (cx, cy) = (w / 2.0, top + (avail_bottom - top) / 2.0);
        let mut a0 = -90.0f32;
        for (i, v) in vals.iter().enumerate() {
            let sweep = v / sum * 360.0;
            if sweep <= 0.0 {
                continue;
            }
            let mut pb = PathBuilder::new();
            if sweep >= 359.99 {
                if let Some(rc) = SkRect::from_ltrb(cx - r, cy - r, cx + r, cy + r) {
                    pb.push_oval(rc);
                }
            } else {
                pb.move_to(cx, cy);
                crate::canvas::arc_to(&mut pb, cx - r, cy - r, cx + r, cy + r, a0, sweep);
                pb.close();
            }
            if let Some(p) = pb.finish() {
                c.draw_path(&p, &Paint::fill(SERIES[i % SERIES.len()]));
                c.draw_path(&p, &Paint::stroke(0xFFFFFFFF, 1.0, Cap::Round));
            }
            if v / sum > 0.07 {
                let am = (a0 + sweep / 2.0).to_radians();
                let s = format!("{:.0} %", v / sum * 100.0);
                put(c, &s, bold, small + 1.0, cx + am.cos() * r * 0.64 - text_w(&s, bold, small + 1.0) / 2.0, cy + am.sin() * r * 0.64 + 3.0, 0xFFFFFFFF);
            }
            a0 += sweep;
        }
        return;
    }
    if series.is_empty() || labels.is_empty() && kind != ChartKind::Scatter {
        return;
    }
    let all = || series.iter().flat_map(|s| s.1.iter().copied());
    let (minv, maxv) = (all().fold(0.0f32, f32::min), all().fold(0.0f32, f32::max));
    let (vlo, vhi, vstep) = nice_ticks(minv, maxv, 5);
    let vticks = tick_values(vlo, vhi, vstep);
    let vlab: Vec<String> = vticks.iter().map(|v| fmt_tick(*v, vstep)).collect();
    let grid = |major: bool| Paint::stroke(if major { 0xFF9CA3AF } else { 0xFFE5E7EB }, 0.6, Cap::Butt);
    let n = labels.len().max(1);
    if kind == ChartKind::HBar {
        let lw = labels.iter().map(|l| text_w(l, font, small)).fold(0.0, f32::max);
        let (left, right) = (8.0 + lw + 4.0, w - 14.0);
        let (pt, pb_) = (top + 2.0, avail_bottom - small - 6.0);
        let (pw, ph) = ((right - left).max(4.0), (pb_ - pt).max(4.0));
        let xp = |v: f32| left + pw * (v - vlo) / (vhi - vlo);
        for (v, s) in vticks.iter().zip(&vlab) {
            let x = xp(*v);
            c.draw_line(x, pt, x, pb_, &grid(*v == 0.0));
            put(c, s, font, small, x - text_w(s, font, small) / 2.0, pb_ + small + 2.0, 0xFF6B7280);
        }
        let slot = ph / n as f32;
        let ns = series.len() as f32;
        let bh = slot * 0.7 / ns;
        for (i, l) in labels.iter().enumerate() {
            put(c, l, font, small, left - 4.0 - text_w(l, font, small), pt + slot * (i as f32 + 0.5) + 3.0, 0xFF4A4A55);
        }
        for (si, (_, vals)) in series.iter().enumerate() {
            for (i, v) in vals.iter().enumerate() {
                let y = pt + slot * i as f32 + slot * 0.15 + bh * si as f32;
                c.draw_rect(xp(0.0).min(xp(*v)), y, xp(0.0).max(xp(*v)), y + bh * 0.92, &Paint::fill(SERIES[si % SERIES.len()]));
            }
        }
        return;
    }
    let lw = vlab.iter().map(|l| text_w(l, font, small)).fold(0.0, f32::max);
    let (left, right) = (8.0 + lw + 4.0, w - 10.0);
    let (pt, pb_) = (top + 2.0, avail_bottom - small - 6.0);
    let (pw, ph) = ((right - left).max(4.0), (pb_ - pt).max(4.0));
    let yp = |v: f32| pb_ - ph * (v - vlo) / (vhi - vlo);
    for (v, s) in vticks.iter().zip(&vlab) {
        let y = yp(*v);
        c.draw_line(left, y, right, y, &grid(*v == 0.0));
        put(c, s, font, small, left - 4.0 - text_w(s, font, small), y + 3.0, 0xFF6B7280);
    }
    let slot = pw / n as f32;
    let color = |si: usize| SERIES[si % SERIES.len()];
    match kind {
        ChartKind::Scatter => {
            let xs: Vec<f32> = {
                let parsed: Vec<Option<f32>> = labels.iter().map(|l| l.trim().replace(',', ".").parse::<f32>().ok().filter(|x| x.is_finite())).collect();
                if parsed.iter().all(Option::is_some) { parsed.into_iter().flatten().collect() } else { (1..=labels.len()).map(|i| i as f32).collect() }
            };
            let (xmin, xmax) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
            let (xlo, xhi, xstep) = if xs.is_empty() { (0.0, 1.0, 0.2) } else { nice_ticks(xmin.min(0.0).max(xmin - (xmax - xmin).abs()), xmax, 5) };
            let xp = |v: f32| left + pw * (v - xlo) / (xhi - xlo);
            for v in tick_values(xlo, xhi, xstep) {
                let s = fmt_tick(v, xstep);
                put(c, &s, font, small, xp(v) - text_w(&s, font, small) / 2.0, pb_ + small + 2.0, 0xFF4A4A55);
            }
            for (si, (_, vals)) in series.iter().enumerate() {
                for (x, v) in xs.iter().zip(vals) {
                    c.draw_circle(xp(*x), yp(*v), 3.0, &Paint::fill(color(si)));
                }
            }
            if xs.is_empty() {
                c.draw_line(left, pb_, right, pb_, &grid(true));
            }
        }
        _ => {
            for (i, l) in labels.iter().enumerate() {
                let tw = text_w(l, font, small);
                put(c, l, font, small, left + slot * (i as f32 + 0.5) - tw / 2.0, pb_ + small + 2.0, 0xFF4A4A55);
            }
            match kind {
                ChartKind::Bar => {
                    let bw = slot * 0.7 / series.len() as f32;
                    for (si, (_, vals)) in series.iter().enumerate() {
                        for (i, v) in vals.iter().enumerate() {
                            let x = left + slot * i as f32 + slot * 0.15 + bw * si as f32;
                            c.draw_rect(x, yp(*v).min(yp(0.0)), x + bw * 0.92, yp(*v).max(yp(0.0)), &Paint::fill(color(si)));
                        }
                    }
                }
                ChartKind::Line | ChartKind::Area => {
                    for (si, (_, vals)) in series.iter().enumerate() {
                        let pts: Vec<(f32, f32)> = vals.iter().enumerate().map(|(i, v)| (left + slot * (i as f32 + 0.5), yp(*v))).collect();
                        if pts.is_empty() {
                            continue;
                        }
                        if kind == ChartKind::Area {
                            let mut pb = PathBuilder::new();
                            pb.move_to(pts[0].0, yp(0.0));
                            for (x, y) in &pts {
                                pb.line_to(*x, *y);
                            }
                            pb.line_to(pts[pts.len() - 1].0, yp(0.0));
                            pb.close();
                            if let Some(p) = pb.finish() {
                                c.draw_path(&p, &Paint::fill((color(si) & 0x00FF_FFFF) | 0x99000000));
                            }
                        }
                        let mut pb = PathBuilder::new();
                        for (i, (x, y)) in pts.iter().enumerate() {
                            if i == 0 {
                                pb.move_to(*x, *y);
                            } else {
                                pb.line_to(*x, *y);
                            }
                        }
                        if pts.len() == 1 {
                            pb.line_to(pts[0].0 + 0.01, pts[0].1);
                        }
                        if let Some(p) = pb.finish() {
                            c.draw_path(&p, &Paint::stroke(color(si), 1.8, Cap::Round));
                        }
                        if kind == ChartKind::Line {
                            for (x, y) in &pts {
                                c.draw_circle(*x, *y, 2.2, &Paint::fill(color(si)));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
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
