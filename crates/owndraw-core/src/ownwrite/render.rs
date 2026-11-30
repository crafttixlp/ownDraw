//! Zeichnen: gesetzte Seiten ([`Layout`]) als Vektor-Befehle ([`VOp`]), PDF, SVG, Rasterbild und Vorschaubild.
//!
//! Text wird als Umriss gezeichnet (Schriften aus [`super::fonts`]), daher sieht das Ergebnis überall gleich aus.
//! Rechnet genau wie der Satz: Zeichen für Zeichen mit `fonts::advance * scale_x + spacing`.

use super::fonts::{self, Family, FontKey};
use super::layout::{CharFx, Item, Layout, Line, Page, Rect, Seg};
use super::model::{Control, ControlKind, Doc, Inline};
use super::objects::{self, line_ops, rect_op, transform_ops, INK};
use super::props::{BorderStyle, Emphasis, LineKind, Relief, Strike};
use crate::canvas::VOp;
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect as SkRect, Transform};

pub use super::objects::Images;

/// Farbe mit Alpha 0 aber Farbanteil gilt als deckend; 0 = `def`.
fn col(c: u32, def: u32) -> u32 {
    if c == 0 {
        def
    } else if c >> 24 == 0 {
        c | 0xFF00_0000
    } else {
        c
    }
}

fn fill(ops: &mut Vec<VOp>, p: Option<Path>, color: u32) {
    if let Some(p) = p {
        ops.push(VOp::Fill(p, color));
    }
}

fn stroke(ops: &mut Vec<VOp>, p: Option<Path>, color: u32, width: f32) {
    if let Some(path) = p {
        ops.push(VOp::Stroke { path, color, width, round_cap: true, dash: None });
    }
}

fn sk(r: &Rect) -> Option<SkRect> {
    SkRect::from_xywh(r.x, r.y, r.w.max(0.01), r.h.max(0.01))
}

// ---------------------------------------------------------------- Text

/// Waagerechte Linie (Unter-/Überstreichung, Durchstreichung) von `x0` bis `x1` mit Mitte bei `y`.
fn hline(ops: &mut Vec<VOp>, kind: LineKind, x0: f32, x1: f32, y: f32, th: f32, color: u32) {
    if x1 <= x0 {
        return;
    }
    let seg = |ops: &mut Vec<VOp>, y: f32, th: f32, round: bool, dash: Option<(f32, f32)>| {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y);
        pb.line_to(x1, y);
        if let Some(path) = pb.finish() {
            ops.push(VOp::Stroke { path, color, width: th, round_cap: round, dash });
        }
    };
    match kind {
        LineKind::None => {}
        LineKind::Single => rect_op(ops, x0, y - th / 2.0, x1, y + th / 2.0, color),
        LineKind::Bold => rect_op(ops, x0, y - th, x1, y + th, color),
        LineKind::Double => {
            rect_op(ops, x0, y - th * 1.5, x1, y - th * 0.5, color);
            rect_op(ops, x0, y + th * 0.5, x1, y + th * 1.5, color);
        }
        LineKind::Dotted => seg(ops, y, th * 1.2, true, Some((0.01, th * 2.4))),
        LineKind::Dash => seg(ops, y, th, false, Some((th * 4.0, th * 2.0))),
        LineKind::Wave => {
            let (amp, half) = (th * 1.3, th * 3.0);
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y);
            let (mut x, mut up) = (x0, true);
            let mut n = 0;
            while x < x1 && n < 100_000 {
                let xe = (x + half).min(x1);
                pb.quad_to((x + xe) / 2.0, y + if up { -amp * 2.0 } else { amp * 2.0 }, xe, y);
                x = xe;
                up = !up;
                n += 1;
            }
            if let Some(path) = pb.finish() {
                ops.push(VOp::Stroke { path, color, width: th * 0.9, round_cap: false, dash: None });
            }
        }
    }
}

/// Glyphenpfad für Zeichen an den x-Positionen `pos` auf der Grundlinie `base`.
fn glyph_path(pos: &[(char, f32)], font: FontKey, size: f32, base: f32, sx: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for &(ch, x) in pos {
        if ch.is_whitespace() || ch.is_control() {
            continue;
        }
        if (sx - 1.0).abs() < 1e-4 {
            fonts::outline(&mut pb, font, ch, x, base, size);
        } else {
            let mut g = PathBuilder::new();
            fonts::outline(&mut g, font, ch, 0.0, 0.0, size);
            if let Some(p) = g.finish().and_then(|p| p.transform(Transform::from_row(sx, 0.0, 0.0, 1.0, x, base))) {
                pb.push_path(&p);
            }
        }
    }
    pb.finish()
}

/// Deckkraft `a` (0..=1) in die Farbe einrechnen.
fn mul_alpha(c: u32, a: f32) -> u32 {
    if !(a < 0.999) {
        return c;
    }
    let al = ((c >> 24) as f32 * a.clamp(0.0, 1.0)).round() as u32;
    (al << 24) | (c & 0x00FF_FFFF)
}

/// Kreis als Pfad.
fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.push_circle(x, y, r.max(0.05));
    pb.finish()
}

/// Ein Textstück samt Hintergrund, Umrandung, Schatten, Relief, Kontur, Betonungszeichen und Linien.
fn seg_ops(ops: &mut Vec<VOp>, l: &Line, s: &Seg) {
    let fx = &s.fx;
    let (font, size) = (s.font, if s.size.is_finite() && s.size > 0.0 { s.size } else { 10.0 });
    let al = |c: u32| mul_alpha(c, fx.alpha);
    let blank = s.text.trim().is_empty();
    let base = l.base + s.dy;
    // Zeichenumrandung samt Schatten
    if fx.border.visible() && !blank && s.w > 0.0 {
        let (asc, desc) = fonts::metrics(font, size);
        let pad = if fx.border_pad.is_finite() { fx.border_pad.max(0.0) } else { 1.0 };
        let (x0, y0, x1, y1) = (s.x - pad, base - asc - pad, s.x + s.w + pad, base + desc + pad);
        if fx.border_shadow > 0.0 {
            let d = fx.border_shadow;
            rect_op(ops, x0 + d, y0 + d, x1 + d, y1 + d, al(col(fx.border_shadow_color, 0xFF808080)));
        }
        if s.bg != 0 {
            rect_op(ops, x0, y0, x1, y1, col(s.bg, 0));
        }
        let (bw, bc, st) = (fx.border.w, al(col(fx.border.color, INK)), fx.border.style);
        line_ops(ops, x0, y0, x1, y0, bw, bc, st);
        line_ops(ops, x1, y0, x1, y1, bw, bc, st);
        line_ops(ops, x1, y1, x0, y1, bw, bc, st);
        line_ops(ops, x0, y1, x0, y0, bw, bc, st);
    }
    if s.bg != 0 && !(fx.border.visible() && !blank && s.w > 0.0) {
        rect_op(ops, s.x, l.y, s.x + s.w, l.y + l.h, col(s.bg, 0));
    }
    let color = al(col(s.color, INK));
    let sx = if s.scale_x.is_finite() && s.scale_x > 0.0 { s.scale_x } else { 1.0 };
    let sp = if s.spacing.is_finite() { s.spacing } else { 0.0 };
    let rot = if matches!(fx.rot, 90 | 270) && !blank { fx.rot } else { 0 };
    let mut pos = Vec::with_capacity(s.text.len());
    let mut pen = if rot == 0 { s.x } else { 0.0 };
    let txt: &str = if rot == 0 { &s.text } else { s.text.trim_end() };
    let mut prev: Option<char> = None;
    for ch in txt.chars() {
        if let (true, Some(p)) = (s.kern, prev) {
            pen += fonts::kern(font, p, ch, size) * sx;
        }
        pos.push((ch, pen));
        pen += fonts::advance(font, ch, size) * sx + sp;
        prev = Some(ch);
    }
    // Lage des Textpfads: unverändert oder um 90° bzw. 270° gedreht (Wort steht senkrecht in der Zeile)
    let (path0, tr) = if rot == 0 {
        (glyph_path(&pos, font, size, base, sx), Transform::identity())
    } else {
        let len = CharFx::text_len(s);
        let f = if fx.fit && len > l.h && len > 0.0 { (l.h / len).clamp(0.05, 1.0) } else { 1.0 };
        let (asc, desc) = fonts::metrics(font, size);
        let off = (asc + desc) * (1.0 - f) / 2.0;
        let mid = l.y + l.h / 2.0;
        let t = if rot == 90 {
            Transform::from_row(0.0, -f, f, 0.0, s.x + off + f * asc, mid + len * f / 2.0)
        } else {
            Transform::from_row(0.0, f, -f, 0.0, s.x + off + f * desc, mid - len * f / 2.0)
        };
        (glyph_path(&pos, font, size, 0.0, sx), t)
    };
    let shifted = |p: &Path, dx: f32, dy: f32| -> Option<Path> { p.clone().transform(tr.post_translate(dx, dy)) };
    if let Some(p) = path0 {
        let d = (size * 0.05).max(0.4);
        if s.shadow {
            if let Some(q) = shifted(&p, d, d) {
                ops.push(VOp::Fill(q, al(0x80808080)));
            }
        }
        match fx.relief {
            Relief::None => {}
            Relief::Raised => {
                let r = (size * 0.04).max(0.3);
                for (dx, dy, c) in [(r, r, 0xFF808080u32), (-r, -r, 0xFFFFFFFF)] {
                    if let Some(q) = shifted(&p, dx, dy) {
                        ops.push(VOp::Fill(q, al(c)));
                    }
                }
            }
            Relief::Engraved => {
                let r = (size * 0.04).max(0.3);
                for (dx, dy, c) in [(-r, -r, 0xFF808080u32), (r, r, 0xFFFFFFFF)] {
                    if let Some(q) = shifted(&p, dx, dy) {
                        ops.push(VOp::Fill(q, al(c)));
                    }
                }
            }
        }
        if let Some(q) = shifted(&p, 0.0, 0.0) {
            if s.outline {
                ops.push(VOp::Stroke { path: q, color, width: (size * 0.03).max(0.3), round_cap: false, dash: None });
            } else {
                if rot == 0 {
                    rec_run(ops.len(), l, font, size, sx, color, base, &pos);
                }
                ops.push(VOp::Fill(q, color));
            }
        }
    }
    // Betonungszeichen
    let (marks, r) = fx.emph_marks(s, base);
    for (mx, my) in marks {
        match fx.emph {
            Emphasis::None => {}
            Emphasis::Dot => fill(ops, circle(mx, my, r), color),
            Emphasis::Disc => fill(ops, circle(mx, my, r * 1.5), color),
            Emphasis::Circle => stroke(ops, circle(mx, my, r * 1.3), color, (r * 0.45).max(0.3)),
            Emphasis::Accent => {
                let mut pb = PathBuilder::new();
                pb.move_to(mx - r, my + r * 1.2);
                pb.line_to(mx + r, my - r * 1.2);
                stroke(ops, pb.finish(), color, (r * 0.8).max(0.4));
            }
        }
    }
    if rot != 0 {
        return;
    }
    let th = (size * 0.06).max(0.5);
    let lc = al(col(s.line_color, color));
    let (x0, x1) = (s.x, s.x + s.w);
    hline(ops, s.under, x0, x1, base + size * 0.12 + th / 2.0, th, lc);
    if s.over != LineKind::None {
        hline(ops, s.over, x0, x1, base - fonts::metrics(font, size).0 + th / 2.0, th, al(col(fx.over_color, s.line_color)));
    }
    let stc = al(col(fx.strike_color, s.color));
    match s.strike {
        Strike::None => {}
        Strike::Single => hline(ops, LineKind::Single, x0, x1, base - size * 0.28, th, stc),
        Strike::Double => hline(ops, LineKind::Double, x0, x1, base - size * 0.28, th, stc),
        Strike::Bold => hline(ops, LineKind::Bold, x0, x1, base - size * 0.28, th, stc),
        Strike::Slash | Strike::Cross => {
            let over = if s.strike == Strike::Slash { '/' } else { 'X' };
            let ow = fonts::advance(font, over, size) * sx;
            let ov: Vec<(char, f32)> = pos.iter().filter(|(c, _)| !c.is_whitespace() && !c.is_control()).map(|&(c, x)| (over, x + (fonts::advance(font, c, size) * sx - ow) / 2.0)).collect();
            fill(ops, glyph_path(&ov, font, size, base, sx), stc);
        }
    }
}

// ---------------------------------------------------------------- Steuerelemente

fn text_at(ops: &mut Vec<VOp>, s: &str, x: f32, base: f32, size: f32, color: u32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let pos: Vec<(char, f32)> = s.chars().scan(x, |pen, ch| {
        let p = *pen;
        *pen += fonts::advance(font, ch, size);
        Some((ch, p))
    }).collect();
    fill(ops, glyph_path(&pos, font, size, base, 1.0), color);
}

/// Text in wählbarem Schnitt; liefert die Breite.
fn text_at_style(ops: &mut Vec<VOp>, s: &str, x: f32, base: f32, size: f32, color: u32, bold: bool, italic: bool) -> f32 {
    let font = FontKey { fam: Family::Sans, bold, italic };
    let mut pen = x;
    let pos: Vec<(char, f32)> = s.chars().map(|ch| {
        let p = pen;
        pen += fonts::advance(font, ch, size);
        (ch, p)
    }).collect();
    fill(ops, glyph_path(&pos, font, size, base, 1.0), color);
    pen - x
}

fn text_width(s: &str, size: f32) -> f32 {
    fonts::width(FontKey { fam: Family::Sans, bold: false, italic: false }, s, size)
}

fn on(v: &str) -> bool {
    let v = v.trim();
    v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("ja")
}

/// Anzeigeschrift eines Steuerelements: Größe (0 = aus der Höhe) und Farbe (0 = Tinte).
fn control_look(c: &Control, r: &Rect) -> (f32, u32) {
    let size = if c.size.is_finite() && c.size >= 4.0 { c.size.min(r.h.max(6.0)) } else { (r.h * 0.7).clamp(6.0, 12.0) };
    (size, col(c.color, INK))
}

/// Zeichnet ein Formular-Steuerelement in `r`. Nicht druckbare Steuerelemente (`noprint`) fehlen.
fn control_ops(doc: &Doc, ops: &mut Vec<VOp>, c: &Control, r: &Rect, imgs: &Images) {
    const BORDER: u32 = 0xFF6B7280;
    const HINT: u32 = 0xFF9CA3AF;
    if c.noprint {
        return;
    }
    if r.w <= 0.0 || r.h <= 0.0 || !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() {
        return;
    }
    let (size, ink) = control_look(c, r);
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let (asc, desc) = fonts::metrics(font, size);
    let base = r.y + r.h / 2.0 + (asc - desc) / 2.0;
    let line1 = r.h <= size * 2.6;
    let shown = super::forms::shown(c);
    let caption = if !c.label.is_empty() { c.label.clone() } else if !c.value.is_empty() { shown.clone() } else { c.name.clone() };
    let miss = c.required && super::forms::has_value(c.kind) && super::forms::is_empty(c);
    let bg = if c.readonly { 0xFFF3F4F6 } else { 0xFFFFFFFF };
    let edge = if miss { 0xFFDC2626 } else { BORDER };
    let boxed = |ops: &mut Vec<VOp>| {
        let p = crate::canvas::round_rect_path(r.x, r.y, r.right(), r.bottom(), 1.5);
        fill(ops, p.clone(), bg);
        stroke(ops, p, edge, if miss { 1.2 } else { 0.8 });
    };
    let clipped = |ops: &mut Vec<VOp>, x0: f32, x1: f32, f: &dyn Fn(&mut Vec<VOp>)| {
        ops.push(VOp::Save);
        if let Some(rc) = SkRect::from_ltrb(x0, r.y, x1.max(x0 + 0.1), r.bottom()) {
            ops.push(VOp::Clip(PathBuilder::from_rect(rc)));
        }
        f(ops);
        ops.push(VOp::Restore);
    };
    // Text eines Eingabefelds; mehrzeilig (Rich-Text) mit Umbruch an Zeilenenden
    let field_text = |ops: &mut Vec<VOp>, right: bool, rw: f32| {
        let v = shown.clone();
        clipped(ops, r.x + 1.0, r.x + rw - 1.0, &|ops| {
            if v.is_empty() {
                text_at(ops, &c.label, r.x + 3.0, base, size, HINT);
            } else if c.kind == ControlKind::Rich && !c.rich.is_empty() {
                // formatierter Inhalt: Fett, Kursiv, Unterstrichen
                let lh = size * 1.25;
                for (k, ln) in super::forms::rich_lines(c).iter().enumerate() {
                    let y = r.y + 2.0 + asc.min(size) + k as f32 * lh;
                    if y > r.bottom() {
                        break;
                    }
                    let mut x = r.x + 3.0;
                    for sp in ln {
                        let wd = text_at_style(ops, &sp.text, x, y, size, ink, sp.bold, sp.italic);
                        if sp.underline {
                            rect_op(ops, x, y + 1.2, x + wd, y + 1.2 + (size / 16.0).max(0.5), ink);
                        }
                        x += wd;
                    }
                }
            } else if c.kind == ControlKind::Rich || !line1 {
                let lh = size * 1.25;
                for (k, ln) in v.lines().enumerate() {
                    let y = r.y + 2.0 + asc.min(size) + k as f32 * lh;
                    if y > r.bottom() {
                        break;
                    }
                    text_at(ops, ln, r.x + 3.0, y, size, ink);
                }
            } else {
                let x = if right { r.x + rw - 3.0 - text_width(&v, size) } else { r.x + 3.0 };
                text_at(ops, &v, x.max(r.x + 1.0), base, size, ink);
            }
        });
    };
    let arrow = |ops: &mut Vec<VOp>, cx: f32, cy: f32, a: f32, up: bool| {
        let mut pb = PathBuilder::new();
        if up {
            pb.move_to(cx - a, cy + a * 0.5);
            pb.line_to(cx + a, cy + a * 0.5);
            pb.line_to(cx, cy - a * 0.7);
        } else {
            pb.move_to(cx - a, cy - a * 0.5);
            pb.line_to(cx + a, cy - a * 0.5);
            pb.line_to(cx, cy + a * 0.7);
        }
        pb.close();
        fill(ops, pb.finish(), ink);
    };
    match c.kind {
        ControlKind::Check | ControlKind::Radio => {
            let s = r.w.min(r.h).min(16.0);
            let (x, y) = (r.x, r.y + (r.h - s) / 2.0);
            if c.kind == ControlKind::Check {
                let p = crate::canvas::round_rect_path(x, y, x + s, y + s, 1.5);
                fill(ops, p.clone(), bg);
                stroke(ops, p, edge, 0.8);
                if on(&c.value) {
                    let mut pb = PathBuilder::new();
                    pb.move_to(x + s * 0.2, y + s * 0.55);
                    pb.line_to(x + s * 0.42, y + s * 0.77);
                    pb.line_to(x + s * 0.8, y + s * 0.25);
                    stroke(ops, pb.finish(), ink, (s * 0.14).max(1.0));
                }
            } else {
                let mut pb = PathBuilder::new();
                if let Some(rc) = SkRect::from_xywh(x, y, s, s) {
                    pb.push_oval(rc);
                }
                let p = pb.finish();
                fill(ops, p.clone(), bg);
                stroke(ops, p, edge, 0.8);
                if on(&c.value) {
                    let mut pb = PathBuilder::new();
                    if let Some(rc) = SkRect::from_xywh(x + s * 0.28, y + s * 0.28, s * 0.44, s * 0.44) {
                        pb.push_oval(rc);
                    }
                    fill(ops, pb.finish(), ink);
                }
            }
            if !c.label.is_empty() && r.w > s + 3.0 {
                text_at(ops, &c.label, x + s + 3.0, base, size, ink);
            }
        }
        ControlKind::Text | ControlKind::Number | ControlKind::Time | ControlKind::Currency | ControlKind::Formatted | ControlKind::Pattern | ControlKind::File | ControlKind::Rich => {
            boxed(ops);
            field_text(ops, matches!(c.kind, ControlKind::Number | ControlKind::Currency | ControlKind::Formatted), r.w);
        }
        ControlKind::List | ControlKind::Combo | ControlKind::Date => {
            boxed(ops);
            let bw = r.h.min(14.0).min(r.w / 2.0);
            field_text(ops, false, r.w - bw);
            rect_op(ops, r.right() - bw, r.y + 0.5, r.right() - 0.5, r.bottom() - 0.5, 0xFFE5E7EB);
            let (cx, cy) = (r.right() - bw / 2.0, r.y + r.h / 2.0);
            if c.kind == ControlKind::Date {
                let s = (bw * 0.6).min(r.h * 0.6);
                rect_op(ops, cx - s / 2.0, cy - s / 2.0, cx + s / 2.0, cy - s / 2.0 + s * 0.3, ink);
                let mut pb = PathBuilder::new();
                if let Some(rc) = SkRect::from_xywh(cx - s / 2.0, cy - s / 2.0, s, s) {
                    pb.push_rect(rc);
                }
                stroke(ops, pb.finish(), ink, 0.7);
            } else {
                arrow(ops, cx, cy, bw * 0.22, false);
            }
        }
        ControlKind::Spin => {
            boxed(ops);
            let bw = r.h.min(14.0).min(r.w / 2.0);
            field_text(ops, true, r.w - bw);
            rect_op(ops, r.right() - bw, r.y + 0.5, r.right() - 0.5, r.bottom() - 0.5, 0xFFE5E7EB);
            let a = (bw * 0.22).min(r.h * 0.12);
            arrow(ops, r.right() - bw / 2.0, r.y + r.h * 0.3, a, true);
            arrow(ops, r.right() - bw / 2.0, r.y + r.h * 0.7, a, false);
        }
        ControlKind::Scroll => {
            let (y, th) = (r.y + r.h / 2.0, (r.h * 0.18).clamp(2.0, 5.0));
            rect_op(ops, r.x + 2.0, y - th / 2.0, r.right() - 2.0, y + th / 2.0, 0xFFD1D5DB);
            let kx = r.x + 2.0 + (r.w - 4.0) * super::forms::fraction(c);
            rect_op(ops, r.x + 2.0, y - th / 2.0, kx, y + th / 2.0, 0xFF93C5FD);
            let kr = (r.h * 0.3).clamp(3.0, 7.0);
            let mut pb = PathBuilder::new();
            if let Some(rc) = SkRect::from_xywh(kx - kr, y - kr, kr * 2.0, kr * 2.0) {
                pb.push_oval(rc);
            }
            let p = pb.finish();
            fill(ops, p.clone(), 0xFFFFFFFF);
            stroke(ops, p, edge, 1.0);
        }
        ControlKind::Group => {
            let top = r.y + size * 0.6;
            let p = crate::canvas::round_rect_path(r.x, top, r.right(), r.bottom(), 3.0);
            stroke(ops, p, BORDER, 0.8);
            if !c.label.is_empty() {
                let tw = text_width(&c.label, size);
                rect_op(ops, r.x + 6.0, top - 1.0, (r.x + 12.0 + tw).min(r.right()), top + 1.0, 0xFFFFFFFF);
                text_at(ops, &c.label, r.x + 9.0, r.y + size * 0.9, size, ink);
            }
        }
        ControlKind::Button | ControlKind::ImageButton => {
            let p = crate::canvas::round_rect_path(r.x, r.y, r.right(), r.bottom(), 3.0);
            fill(ops, p.clone(), 0xFFE5E7EB);
            stroke(ops, p, BORDER, 0.8);
            if c.kind == ControlKind::ImageButton && !c.img.is_empty() {
                control_image(doc, ops, c, &Rect::new(r.x + 2.0, r.y + 2.0, (r.w - 4.0).max(1.0), (r.h - 4.0).max(1.0)), imgs);
            } else {
                let x = r.x + ((r.w - text_width(&caption, size)) / 2.0).max(1.0);
                clipped(ops, r.x + 1.0, r.right() - 1.0, &|ops| text_at(ops, &caption, x, base, size, ink));
            }
        }
        ControlKind::Image => {
            if c.img.is_empty() {
                boxed(ops);
                clipped(ops, r.x + 1.0, r.right() - 1.0, &|ops| text_at(ops, if c.label.is_empty() { "Bild" } else { &c.label }, r.x + 4.0, base, size, HINT));
            } else {
                control_image(doc, ops, c, r, imgs);
            }
        }
        ControlKind::Label => {
            clipped(ops, r.x, r.right(), &|ops| text_at(ops, &caption, r.x, base, size, ink));
        }
        ControlKind::NavBar => {
            boxed(ops);
            let bw = (r.h * 1.4).min(r.w / 5.0).max(6.0);
            let n = doc.merge.as_ref().map_or(0, |m| m.rows.len());
            for (i, t) in ["|<", "<"].iter().enumerate() {
                let x0 = r.x + bw * i as f32;
                rect_op(ops, x0 + bw - 0.3, r.y + 1.0, x0 + bw + 0.3, r.bottom() - 1.0, 0xFFD1D5DB);
                text_at(ops, t, x0 + (bw - text_width(t, size)) / 2.0, base, size, ink);
            }
            for (i, t) in ["<", ">|"].iter().enumerate() {
                let t = if i == 0 { ">" } else { *t };
                let x0 = r.right() - bw * (2 - i) as f32;
                rect_op(ops, x0 - 0.3, r.y + 1.0, x0 + 0.3, r.bottom() - 1.0, 0xFFD1D5DB);
                text_at(ops, t, x0 + (bw - text_width(t, size)) / 2.0, base, size, ink);
            }
            let label = if n == 0 { "Keine Datensätze".to_string() } else { format!("Datensatz 1 von {n}") };
            let (x0, x1) = (r.x + 2.0 * bw, r.right() - 2.0 * bw);
            clipped(ops, x0, x1, &|ops| text_at(ops, &label, x0 + ((x1 - x0 - text_width(&label, size)) / 2.0).max(1.0), base, size, ink));
        }
        ControlKind::Table => {
            boxed(ops);
            let cols = super::forms::table_cols(c);
            let rows = super::forms::table_rows(c);
            let rh = super::forms::TABLE_ROW_H;
            let cw = r.w / cols as f32;
            let ts = size.min(rh * 0.72);
            // Titelzeile
            rect_op(ops, r.x + 0.5, r.y + 0.5, r.right() - 0.5, (r.y + rh).min(r.bottom() - 0.5), 0xFFE5E7EB);
            for k in 0..cols {
                let x0 = r.x + cw * k as f32;
                if k > 0 {
                    rect_op(ops, x0 - 0.3, r.y + 0.5, x0 + 0.3, r.bottom() - 0.5, 0xFFD1D5DB);
                }
                let t = super::forms::table_col_title(c, k);
                clipped(ops, x0 + 1.0, x0 + cw - 1.0, &|ops| {
                    text_at_style(ops, &t, x0 + 3.0, r.y + rh * 0.5 + ts * 0.35, ts, ink, true, false);
                });
            }
            for (i, row) in rows.iter().enumerate() {
                let y0 = r.y + rh * (i as f32 + 1.0);
                if y0 + rh * 0.5 > r.bottom() {
                    break;
                }
                rect_op(ops, r.x + 0.5, y0 - 0.3, r.right() - 0.5, y0 + 0.3, 0xFFD1D5DB);
                for (k, cell) in row.iter().enumerate() {
                    let x0 = r.x + cw * k as f32;
                    clipped(ops, x0 + 1.0, x0 + cw - 1.0, &|ops| {
                        text_at_style(ops, cell, x0 + 3.0, y0 + rh * 0.5 + ts * 0.35, ts, ink, false, false);
                    });
                }
            }
        }
    }
}

/// Bild eines Bild-Steuerelements (über einen Hilfsrahmen).
fn control_image(doc: &Doc, ops: &mut Vec<VOp>, c: &Control, r: &Rect, imgs: &Images) {
    use super::model::{Frame, FrameKind, Image};
    let f = Frame { kind: FrameKind::Image(Image { file: c.img.clone(), ..Default::default() }), w: r.w, h: r.h, ..Default::default() };
    let inner = objects::frame_ops(doc, &f, r.w, r.h, imgs);
    ops.extend(transform_ops(inner, Transform::from_translate(r.x, r.y)));
}

// ---------------------------------------------------------------- Seiten

/// Wasserzeichen: Text mittig, um `angle` gedreht, mit Transparenz.
fn watermark_ops(ops: &mut Vec<VOp>, doc: &Doc, pg: &Page) {
    let wm = &doc.set.watermark;
    let text = wm.text.trim();
    if text.is_empty() {
        return;
    }
    let font = FontKey::new(&wm.font, true, false);
    let angle = if wm.angle.is_finite() { wm.angle } else { 0.0 };
    let tw100 = fonts::width(font, text, 100.0).max(1.0);
    let avail = if angle.abs() % 180.0 < 1.0 { pg.w * 0.8 } else { pg.w.hypot(pg.h) * 0.6 };
    let size = (100.0 * avail / tw100).clamp(8.0, 150.0);
    let tw = fonts::width(font, text, size);
    let mut pb = PathBuilder::new();
    let mut pen = -tw / 2.0;
    for ch in text.chars() {
        fonts::outline(&mut pb, font, ch, pen, size * 0.35, size);
        pen += fonts::advance(font, ch, size);
    }
    let base = col(wm.color, 0xFFC0C0C0);
    let a = ((base >> 24) as f32 * (100 - wm.transparency.min(100)) as f32 / 100.0).round() as u32;
    if a == 0 {
        return;
    }
    let m = Transform::from_translate(pg.w / 2.0, pg.h / 2.0).pre_concat(Transform::from_rotate(-angle));
    if let Some(p) = pb.finish().and_then(|p| p.transform(m)) {
        ops.push(VOp::Fill(p, (a << 24) | (base & 0x00FF_FFFF)));
    }
}

/// Bild als Aufzählungszeichen: quadratisch (Seitenlänge `m.size`), unten auf der Grundlinie.
pub fn bullet_img_ops(ops: &mut Vec<VOp>, l: &Line, m: &Seg, file: &str, imgs: &Images) {
    let Some(pm) = imgs.get(file).and_then(|b| objects::decode(b)) else { return };
    let side = if m.size.is_finite() && m.size > 0.0 { m.size } else { 10.0 };
    let (pw, ph) = (pm.width().max(1) as f32, pm.height().max(1) as f32);
    let k = (side / pw).min(side / ph);
    let (w, h) = (pw * k, ph * k);
    let t = Transform::from_row(k, 0.0, 0.0, k, m.x + (side - w) / 2.0, l.base + m.dy - h * 0.9 + (side - h) / 2.0);
    ops.push(VOp::Image(pm, t));
}

// ---------------------------------------------------------------- Aufzeichnung für den PDF-Export

/// Ein als Umriss gezeichnetes Textstück: Index des `VOp::Fill` und alles, um es als echten Text zu schreiben.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub op: usize,
    pub story: u32,
    pub b: usize,
    pub font: FontKey,
    pub size: f32,
    /// Horizontale Skalierung.
    pub sx: f32,
    pub color: u32,
    pub base: f32,
    /// Zeichen und ihre x-Position.
    pub chars: Vec<(char, f32)>,
}

/// Welche Befehle einer Seite zu welchem Absatz, Rahmen und Textstück gehören (Tagged PDF, eingebettete Schriften).
#[derive(Clone, Debug, Default)]
pub struct OpRec {
    pub runs: Vec<GlyphRun>,
    /// (Story, Absatz, erster Befehl, Ende) je gesetzter Zeile.
    pub lines: Vec<(u32, usize, usize, usize)>,
    /// (Rahmen, erster Befehl, Ende).
    pub frames: Vec<(u32, usize, usize)>,
}

thread_local! {
    static REC: std::cell::RefCell<Option<OpRec>> = const { std::cell::RefCell::new(None) };
    /// > 0 während Befehle in einen eigenen Puffer gehen (Rahmeninhalt): dann wird nichts aufgezeichnet.
    static REC_PAUSE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn rec_with(f: impl FnOnce(&mut OpRec)) {
    if REC_PAUSE.with(|p| p.get()) > 0 {
        return;
    }
    REC.with(|r| {
        if let Some(r) = r.borrow_mut().as_mut() {
            f(r);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn rec_run(op: usize, l: &Line, font: FontKey, size: f32, sx: f32, color: u32, base: f32, pos: &[(char, f32)]) {
    rec_with(|r| r.runs.push(GlyphRun { op, story: l.story, b: l.b, font, size, sx, color, base, chars: pos.to_vec() }));
}

/// Wie [`page_ops`], dazu die Aufzeichnung, welche Befehle zu welchem Text gehören.
pub fn page_ops_rec(doc: &Doc, lay: &Layout, page: usize, imgs: &Images) -> (Vec<VOp>, OpRec) {
    let outer = REC.with(|r| r.borrow_mut().replace(OpRec::default()));
    let ops = page_ops(doc, lay, page, imgs);
    let rec = REC.with(|r| std::mem::replace(&mut *r.borrow_mut(), outer)).unwrap_or_default();
    (ops, rec)
}

/// Vektor-Befehle einer Folge von Satzelementen (Seitenkoordinaten).
fn items_ops(doc: &Doc, items: &[Item], imgs: &Images) -> Vec<VOp> {
    let mut ops = Vec::new();
    let mut clips = 0usize;
    // gedrehte Gruppen (senkrechter Text): Startindex der Befehle und Drehung
    let mut rots: Vec<(usize, Transform)> = Vec::new();
    for it in items {
        match it {
            Item::RotStart { deg, cx, cy, .. } => {
                let t = if deg.is_finite() && cx.is_finite() && cy.is_finite() { Transform::from_rotate_at(*deg, *cx, *cy) } else { Transform::identity() };
                rots.push((ops.len(), t));
            }
            Item::RotEnd => {
                if let Some((at, t)) = rots.pop() {
                    let tail: Vec<VOp> = ops.drain(at.min(ops.len())..).collect();
                    ops.extend(transform_ops(tail, t));
                }
            }
            Item::Fill { r, color } => rect_op(&mut ops, r.x, r.y, r.right(), r.bottom(), col(*color, 0)),
            Item::Area { r, fill } => ops.extend(super::fill::fill_rect_ops(fill, r.x, r.y, r.w, r.h, imgs)),
            Item::Stroke { x0, y0, x1, y1, w, color, style } => line_ops(&mut ops, *x0, *y0, *x1, *y1, *w, col(*color, INK), *style),
            Item::ClipStart(r) => {
                ops.push(VOp::Save);
                if let Some(rc) = sk(r) {
                    ops.push(VOp::Clip(PathBuilder::from_rect(rc)));
                }
                clips += 1;
            }
            Item::ClipEnd => {
                if clips > 0 {
                    ops.push(VOp::Restore);
                    clips -= 1;
                }
            }
            Item::Line(l) => {
                let a = ops.len();
                for s in &l.segs {
                    seg_ops(&mut ops, l, s);
                }
                if let Some(m) = &l.label {
                    match &m.img {
                        Some(file) => bullet_img_ops(&mut ops, l, m, file, imgs),
                        None => seg_ops(&mut ops, l, m),
                    }
                }
                rec_with(|r| r.lines.push((l.story, l.b, a, ops.len())));
            }
            Item::Frame(fb) => {
                let Some(f) = doc.frames.get(&fb.id) else { continue };
                let a = ops.len();
                REC_PAUSE.with(|p| p.set(p.get() + 1));
                let inner = objects::frame_ops(doc, f, fb.r.w, fb.r.h, imgs);
                REC_PAUSE.with(|p| p.set(p.get().saturating_sub(1)));
                if inner.is_empty() {
                    continue;
                }
                let (cx, cy) = (fb.r.w / 2.0, fb.r.h / 2.0);
                let mut t = Transform::from_translate(fb.r.x, fb.r.y);
                if fb.rot.is_finite() && fb.rot.abs() > 1e-3 {
                    t = Transform::from_rotate_at(fb.rot, fb.r.x + cx, fb.r.y + cy).pre_concat(t);
                }
                let inner = transform_ops(inner, t);
                if f.opacity < 255 {
                    ops.push(VOp::Group(f.opacity));
                    ops.extend(inner);
                    ops.push(VOp::Restore);
                } else {
                    ops.extend(inner);
                }
                rec_with(|r| r.frames.push((fb.id, a, ops.len())));
            }
            Item::Inline(ib) => {
                if let Some(Inline::Control(c)) = doc.para(doc.clamp(ib.pos)).and_then(|p| p.inline_at(ib.pos.o)) {
                    control_ops(doc, &mut ops, c, &ib.r, imgs);
                }
            }
        }
    }
    while let Some((at, t)) = rots.pop() {
        let tail: Vec<VOp> = ops.drain(at.min(ops.len())..).collect();
        ops.extend(transform_ops(tail, t));
    }
    for _ in 0..clips {
        ops.push(VOp::Restore);
    }
    ops
}

/// Rastert eine gedrehte Gruppe (`Page::rots[zone]`) ungedreht mit `k` Pixel je pt auf transparentem Grund;
/// liefert das Bild und das ungedrehte Rechteck (Seitenkoordinaten), das es abdeckt.
pub fn raster_rot_zone(doc: &Doc, lay: &Layout, page: usize, zone: usize, k: f32, imgs: &Images) -> Option<(Pixmap, Rect)> {
    let pg = lay.pages.get(page)?;
    let z = pg.rots.get(zone)?;
    let inner = pg.items.get(z.first + 1..z.last.min(pg.items.len()))?;
    let back = crate::ownwrite::layout::RotZone { deg: -z.deg, ..z.clone() };
    let r = back.rect(&z.r);
    if !(r.w > 0.0 && r.h > 0.0 && r.x.is_finite() && r.y.is_finite()) {
        return None;
    }
    let k = if k.is_finite() && k > 0.0 { k.min(8.0) } else { 1.0 };
    let (w, h) = ((r.w * k).ceil().clamp(1.0, 4096.0), (r.h * k).ceil().clamp(1.0, 4096.0));
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    let ops = items_ops(doc, inner, imgs);
    raster_ops(&mut pm, &ops, Transform::from_scale(w / r.w, h / r.h).pre_translate(-r.x, -r.y));
    Some((pm, r))
}

/// Vektor-Befehle einer Seite in Seitenkoordinaten (pt). Der weiße Papiergrund gehört nicht dazu.
pub fn page_ops(doc: &Doc, lay: &Layout, page: usize, imgs: &Images) -> Vec<VOp> {
    let mut ops = Vec::new();
    let Some(pg) = lay.pages.get(page) else { return ops };
    if pg.bg_fill.is_set() {
        ops.extend(super::fill::fill_rect_ops(&pg.bg_fill, 0.0, 0.0, pg.w, pg.h, imgs));
    } else if pg.bg != 0 {
        rect_op(&mut ops, 0.0, 0.0, pg.w, pg.h, col(pg.bg, 0));
    }
    watermark_ops(&mut ops, doc, pg);
    ops.extend(items_ops(doc, &pg.items, imgs));
    // Zeilennummern und mitgedruckte Gitterlinien
    for l in &pg.numbers {
        for s in &l.segs {
            seg_ops(&mut ops, l, s);
        }
    }
    if let Some(g) = pg.text_grid.as_ref().filter(|g| g.print) {
        for (x0, y0, x1, y1) in g.strokes() {
            line_ops(&mut ops, x0, y0, x1, y1, 0.25, col(g.color, 0xFFB0B0B0), BorderStyle::Solid);
        }
    }
    ops
}

/// Seite mit weißem Papier als Befehlsliste.
pub(crate) fn paper_ops(doc: &Doc, lay: &Layout, i: usize, imgs: &Images) -> Option<(Vec<VOp>, f32, f32)> {
    let pg = lay.pages.get(i)?;
    let mut ops = Vec::new();
    rect_op(&mut ops, 0.0, 0.0, pg.w, pg.h, 0xFFFF_FFFF);
    ops.extend(page_ops(doc, lay, i, imgs));
    Some((ops, pg.w, pg.h))
}

/// PDF aller Seiten, jede in ihrer eigenen Größe.
pub fn pdf(doc: &Doc, lay: &Layout, title: &str, imgs: &Images) -> Vec<u8> {
    let all: Vec<usize> = (0..lay.pages.len()).collect();
    pdf_pages(doc, lay, title, imgs, &all)
}

/// PDF einer Auswahl von Seiten (Nummern ab 0; ungültige werden übergangen).
pub fn pdf_pages(doc: &Doc, lay: &Layout, title: &str, imgs: &Images, pages: &[usize]) -> Vec<u8> {
    let v: Vec<(Vec<VOp>, f32, f32)> = pages.iter().filter_map(|&i| paper_ops(doc, lay, i, imgs).map(|p| feed_page(doc, lay, i, p))).collect();
    crate::export::pdfv::pdf(&v, false, title)
}

/// Einzug in den Drucker (Seitenvorlage: Drehung und Versatz, z. B. Briefumschlag): Die Seite wird im PDF gedreht und
/// verschoben, damit sie so im Drucker liegt. Ohne diese Angaben unverändert.
fn feed_page(doc: &Doc, lay: &Layout, i: usize, page: (Vec<VOp>, f32, f32)) -> (Vec<VOp>, f32, f32) {
    let (ops, w, h) = page;
    let Some(ps) = lay.pages.get(i).and_then(|p| doc.styles.page_style(&p.style)) else { return (ops, w, h) };
    let (rot, dx, dy) = (ps.p.feed_rot % 360, if ps.p.feed_dx.is_finite() { ps.p.feed_dx } else { 0.0 }, if ps.p.feed_dy.is_finite() { ps.p.feed_dy } else { 0.0 });
    if rot == 0 && dx == 0.0 && dy == 0.0 {
        return (ops, w, h);
    }
    let shift = Transform::from_translate(dx, dy);
    let (turn, nw, nh) = match rot {
        90 => (Transform::from_row(0.0, 1.0, -1.0, 0.0, h, 0.0), h, w),
        180 => (Transform::from_row(-1.0, 0.0, 0.0, -1.0, w, h), w, h),
        270 => (Transform::from_row(0.0, -1.0, 1.0, 0.0, 0.0, w), h, w),
        _ => (Transform::identity(), w, h),
    };
    (objects::transform_ops(ops, shift.post_concat(turn)), nw, nh)
}

/// SVG einer Seite (mit weißem Papier).
pub fn svg_page(doc: &Doc, lay: &Layout, page: usize, imgs: &Images) -> String {
    let (ops, w, h) = paper_ops(doc, lay, page, imgs).unwrap_or((Vec::new(), 595.28, 841.89));
    crate::export::vector::svg(&ops, w, h)
}

/// Spielt Vektor-Befehle in ein Pixmap ab (`t` bildet den Befehlsraum auf Pixel ab); unterstützt Zuschnitt und Gruppen.
pub fn raster_ops(pm: &mut Pixmap, ops: &[VOp], t: Transform) {
    enum St {
        Save(Option<Mask>),
        Group(Option<Mask>, u8),
    }
    let (w, h) = (pm.width(), pm.height());
    let mut layers: Vec<Pixmap> = Vec::new();
    let mut stack: Vec<St> = Vec::new();
    let mut mask: Option<Mask> = None;
    for op in ops {
        match op {
            VOp::Fill(p, c) => {
                let mut paint = Paint::default();
                paint.set_color(crate::canvas::sk_color(*c));
                paint.anti_alias = true;
                let tgt = layers.last_mut().unwrap_or(&mut *pm);
                tgt.fill_path(p, &paint, FillRule::Winding, t, mask.as_ref());
            }
            VOp::Stroke { path, color, width, round_cap, dash } => {
                let mut paint = Paint::default();
                paint.set_color(crate::canvas::sk_color(*color));
                paint.anti_alias = true;
                let mut st = tiny_skia::Stroke { width: width.max(0.0), line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                if *round_cap {
                    st.line_cap = tiny_skia::LineCap::Round;
                }
                if let Some((a, b)) = dash {
                    st.dash = tiny_skia::StrokeDash::new(vec![*a, *b], 0.0);
                }
                let tgt = layers.last_mut().unwrap_or(&mut *pm);
                tgt.stroke_path(path, &paint, &st, t, mask.as_ref());
            }
            VOp::Image(img, m) => {
                let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() };
                let tgt = layers.last_mut().unwrap_or(&mut *pm);
                tgt.draw_pixmap(0, 0, img.as_ref(), &pp, t.pre_concat(*m), mask.as_ref());
            }
            VOp::Save => stack.push(St::Save(mask.clone())),
            VOp::Group(a) => match Pixmap::new(w, h) {
                Some(l) => {
                    layers.push(l);
                    stack.push(St::Group(mask.clone(), *a));
                }
                None => stack.push(St::Save(mask.clone())),
            },
            VOp::Restore => match stack.pop() {
                Some(St::Save(m)) => mask = m,
                Some(St::Group(m, a)) => {
                    mask = m;
                    if let Some(top) = layers.pop() {
                        let pp = PixmapPaint { opacity: a as f32 / 255.0, ..PixmapPaint::default() };
                        let tgt = layers.last_mut().unwrap_or(&mut *pm);
                        tgt.draw_pixmap(0, 0, top.as_ref(), &pp, Transform::identity(), None);
                    }
                }
                None => {}
            },
            VOp::Clip(p) => {
                mask = match mask.take() {
                    Some(mut m) => {
                        m.intersect_path(p, FillRule::Winding, true, t);
                        Some(m)
                    }
                    None => Mask::new(w, h).map(|mut m| {
                        m.fill_path(p, FillRule::Winding, true, t);
                        m
                    }),
                };
            }
        }
    }
    // Offene Gruppen am Ende einblenden
    while let Some(s) = stack.pop() {
        if let St::Group(_, a) = s {
            if let Some(top) = layers.pop() {
                let pp = PixmapPaint { opacity: a as f32 / 255.0, ..PixmapPaint::default() };
                let tgt = layers.last_mut().unwrap_or(&mut *pm);
                tgt.draw_pixmap(0, 0, top.as_ref(), &pp, Transform::identity(), None);
            }
        }
    }
}

/// Zeichnet eine Seite auf weißem Grund mit `k` Pixel je pt.
pub fn raster_page(doc: &Doc, lay: &Layout, page: usize, k: f32, imgs: &Images) -> Option<Pixmap> {
    let pg = lay.pages.get(page)?;
    let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
    let (w, h) = ((pg.w * k).ceil().clamp(1.0, 16384.0), (pg.h * k).ceil().clamp(1.0, 16384.0));
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    pm.fill(tiny_skia::Color::WHITE);
    raster_ops(&mut pm, &page_ops(doc, lay, page, imgs), Transform::from_scale(w / pg.w.max(0.1), h / pg.h.max(0.1)));
    Some(pm)
}

/// Seite als PNG mit `k` Pixel je pt.
pub fn page_png(doc: &Doc, lay: &Layout, page: usize, k: f32, imgs: &Images) -> Option<Vec<u8>> {
    raster_page(doc, lay, page, k, imgs)?.encode_png().ok()
}

/// Seite als JPEG (Qualität 1–100) mit `k` Pixel je pt.
pub fn page_jpg(doc: &Doc, lay: &Layout, page: usize, k: f32, imgs: &Images, quality: u8) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let pm = raster_page(doc, lay, page, k, imgs)?;
    let rgb: Vec<u8> = pm.data().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(&rgb, pm.width(), pm.height(), image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

/// Vorschaubild (PNG) der ersten Seite, höchstens 512 px hoch bzw. breit.
pub fn thumb(doc: &Doc, lay: &Layout, imgs: &Images) -> Option<Vec<u8>> {
    let pg = lay.pages.first()?;
    let k = (512.0 / pg.h.max(pg.w).max(1.0)).min(1.0);
    page_png(doc, lay, 0, k, imgs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::layout::{FrameBox, InlineBox};
    use crate::ownwrite::props::BorderStyle;
    use crate::ownwrite::model::{Attr, Frame, FrameKind, Pos, ShapeKind};

    fn seg(text: &str, x: f32, font: FontKey, size: f32) -> Seg {
        let w = fonts::width(font, text, size);
        Seg { x, w, text: text.into(), start: 0, len: text.chars().count(), font, size, color: 0xFF000000, bg: 0, dy: 0.0, under: LineKind::None, line_color: 0, over: LineKind::None, strike: Strike::None, scale_x: 1.0, spacing: 0.0, shadow: false, outline: false, link: false, ins: 0, del: 0, cmt: 0, field: false, kern: false, fx: Default::default(), img: None }
    }
    fn line(y: f32, segs: Vec<Seg>) -> Item {
        Item::Line(Line { story: 0, b: 0, root: 0, start: 0, end: 0, x: 40.0, y, w: 400.0, h: 20.0, base: y + 15.0, xs: vec![40.0], segs, label: None, first: true, last: true })
    }
    fn page(items: Vec<Item>) -> Page {
        Page { w: 300.0, h: 400.0, items, ..Page::default() }
    }
    fn lay(pages: Vec<Page>) -> Layout {
        Layout { pages, index: Default::default() }
    }
    fn px(pm: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
        let p = pm.pixel(x, y).unwrap();
        (p.red(), p.green(), p.blue())
    }
    fn dunkel(pm: &Pixmap, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let (r, g, b) = px(pm, x, y);
                if r < 100 && g < 100 && b < 100 {
                    n += 1;
                }
            }
        }
        n
    }
    fn serif() -> FontKey {
        FontKey { fam: Family::Serif, bold: false, italic: false }
    }

    fn doc_mit_objekten() -> Doc {
        let mut d = Doc::new();
        d.frames.insert(7, Frame { kind: FrameKind::Shape { shape: ShapeKind::Rect, fill: 0xFFCC0000, stroke: 0, sw: 0.0, story: 0 }, w: 60.0, h: 40.0, ..Frame::default() });
        let c = Control { kind: ControlKind::Check, value: "1".into(), label: "Ja".into(), ..Control::default() };
        d.story_mut(0).para_mut(0).unwrap().insert_inline(0, Inline::Control(c), &Attr::default());
        d
    }

    #[test]
    fn seite_mit_allem_wird_gerastert() {
        let d = doc_mit_objekten();
        let mut s1 = seg("Hallo Welt", 40.0, serif(), 14.0);
        s1.under = LineKind::Single;
        let mut s2 = seg("Markiert", 150.0, FontKey { fam: Family::Mono, bold: true, italic: false }, 14.0);
        s2.bg = 0xFFFFFF00;
        s2.color = 0xFF0000FF;
        let items = vec![
            Item::Fill { r: Rect::new(20.0, 100.0, 100.0, 30.0), color: 0xFF00AA00 },
            Item::Stroke { x0: 20.0, y0: 140.0, x1: 220.0, y1: 140.0, w: 4.0, color: 0xFF000000, style: BorderStyle::Solid },
            line(20.0, vec![s1, s2]),
            Item::ClipStart(Rect::new(150.0, 150.0, 20.0, 20.0)),
            Item::Fill { r: Rect::new(100.0, 100.0, 150.0, 150.0), color: 0xFF0000FF },
            Item::ClipEnd,
            Item::Frame(FrameBox { id: 7, r: Rect::new(20.0, 200.0, 60.0, 40.0), rot: 0.0, anchor: Pos::default(), inline: false }),
            Item::Frame(FrameBox { id: 99, r: Rect::new(0.0, 0.0, 5.0, 5.0), rot: 0.0, anchor: Pos::default(), inline: false }),
            Item::Inline(InlineBox { r: Rect::new(150.0, 300.0, 40.0, 16.0), pos: Pos::new(0, 0, 0) }),
            Item::Inline(InlineBox { r: Rect::new(0.0, 0.0, 10.0, 10.0), pos: Pos::new(9, 9, 9) }),
        ];
        let l = lay(vec![page(items)]);
        let pm = raster_page(&d, &l, 0, 2.0, &Images::new()).unwrap();
        assert_eq!((pm.width(), pm.height()), (600, 800));
        assert_eq!(px(&pm, 599, 799), (255, 255, 255), "Papier weiß");
        assert!(dunkel(&pm, 80, 36, 300, 60) > 100, "Serif-Text dunkel");
        let unter = dunkel(&pm, 80, 59, 260, 66);
        assert!(unter > 100, "Unterstreichung {unter}");
        let gelb = (300..560).flat_map(|x| (30..60).map(move |y| (x, y))).filter(|&(x, y)| px(&pm, x, y) == (255, 255, 0)).count();
        assert!(gelb > 500, "Hervorhebung gelb {gelb}");
        let blau = (300..560).flat_map(|x| (30..60).map(move |y| (x, y))).filter(|&(x, y)| { let p = px(&pm, x, y); p.2 > 200 && p.0 < 60 }).count();
        assert!(blau > 30, "blauer Text {blau}");
        assert_eq!(px(&pm, 60, 230), (0, 170, 0));
        assert_eq!(px(&pm, 100, 280), (0, 0, 0));
        assert_eq!(px(&pm, 320, 320), (0, 0, 255), "innerhalb des Zuschnitts");
        assert_eq!(px(&pm, 400, 400), (255, 255, 255), "außerhalb des Zuschnitts weiß");
        assert_eq!(px(&pm, 480, 480), (255, 255, 255));
        assert_eq!(px(&pm, 80, 440), (204, 0, 0), "Rahmen mit Form");
        assert!(dunkel(&pm, 300, 600, 340, 640) > 20, "Kästchen mit Haken");
    }

    #[test]
    fn gedrehte_gruppe_fuer_senkrechten_text() {
        let d = Doc::new();
        // waagerechter Balken 100×20 um (150,110) – um 90 Grad gedreht wird er senkrecht
        let items = vec![
            Item::RotStart { deg: 90.0, cx: 150.0, cy: 110.0, story: 0 },
            Item::Fill { r: Rect::new(100.0, 100.0, 100.0, 20.0), color: 0xFF000000 },
            Item::RotEnd,
            Item::RotStart { deg: f32::NAN, cx: 0.0, cy: 0.0, story: 0 },
        ];
        let l = lay(vec![page(items)]);
        let pm = raster_page(&d, &l, 0, 1.0, &Images::new()).unwrap();
        assert_eq!(px(&pm, 150, 70), (0, 0, 0), "oben im senkrechten Balken");
        assert_eq!(px(&pm, 110, 110), (255, 255, 255), "links daneben frei");
        let leer = page_ops(&d, &lay(vec![page(vec![Item::RotEnd, Item::RotEnd])]), 0, &Images::new());
        assert!(leer.is_empty());
    }

    #[test]
    fn gedrehte_gruppe_einzeln_gerastert() {
        let d = Doc::new();
        let mut pg = page(vec![
            Item::RotStart { deg: 90.0, cx: 150.0, cy: 110.0, story: 0 },
            Item::Fill { r: Rect::new(100.0, 100.0, 100.0, 20.0), color: 0xFF000000 },
            Item::RotEnd,
        ]);
        pg.rots.push(crate::ownwrite::layout::RotZone { deg: 90.0, cx: 150.0, cy: 110.0, story: 0, first: 0, last: 2, r: Rect::new(140.0, 60.0, 20.0, 100.0) });
        let l = lay(vec![pg]);
        let (pm, r) = raster_rot_zone(&d, &l, 0, 0, 1.0, &Images::new()).unwrap();
        assert!((r.x - 100.0).abs() < 0.5 && (r.w - 100.0).abs() < 0.5 && (r.h - 20.0).abs() < 0.5, "{r:?}");
        assert_eq!((pm.width(), pm.height()), (100, 20));
        assert!(pm.pixel(50, 10).unwrap().alpha() > 200);
        assert!(raster_rot_zone(&d, &l, 0, 5, 1.0, &Images::new()).is_none());
        assert!(raster_rot_zone(&d, &l, 3, 0, f32::NAN, &Images::new()).is_none());
    }

    #[test]
    fn rahmen_drehung_und_deckkraft() {
        let mut d = Doc::new();
        d.frames.insert(1, Frame { kind: FrameKind::Shape { shape: ShapeKind::Rect, fill: 0xFF000000, stroke: 0, sw: 0.0, story: 0 }, w: 100.0, h: 20.0, rot: 90.0, opacity: 128, ..Frame::default() });
        let fb = |rot: f32| Item::Frame(FrameBox { id: 1, r: Rect::new(100.0, 100.0, 100.0, 20.0), rot, anchor: Pos::default(), inline: false });
        let l = lay(vec![page(vec![fb(90.0)])]);
        let ops = page_ops(&d, &l, 0, &Images::new());
        assert!(matches!(ops.first(), Some(VOp::Group(128))) && matches!(ops.last(), Some(VOp::Restore)));
        let pm = raster_page(&d, &l, 0, 1.0, &Images::new()).unwrap();
        // um 90 Grad gedreht: senkrechter Balken um (150,110)
        let p = px(&pm, 150, 70);
        assert!(p.0 > 100 && p.0 < 160, "halbtransparent {p:?}");
        assert_eq!(px(&pm, 110, 110), (255, 255, 255), "ursprüngliche Lage leer");
    }

    #[test]
    fn alle_linienarten_und_durchstreichungen() {
        for u in [LineKind::Single, LineKind::Double, LineKind::Bold, LineKind::Dotted, LineKind::Dash, LineKind::Wave] {
            let mut s = seg("Text mit Linie", 10.0, serif(), 12.0);
            s.under = u;
            s.over = u;
            s.line_color = 0xFFFF0000;
            let mut ops = Vec::new();
            let Item::Line(l) = line(10.0, vec![]) else { unreachable!() };
            seg_ops(&mut ops, &l, &s);
            assert!(ops.len() >= 3, "{u:?}");
            let p = page(vec![line(10.0, vec![s])]);
            let pm = raster_page(&Doc::new(), &lay(vec![p]), 0, 2.0, &Images::new()).unwrap();
            let rot = pm.pixels().iter().filter(|p| p.red() > 200 && p.green() < 80).count();
            assert!(rot > 30, "{u:?} rot {rot}");
        }
        let mut grund = 0;
        for st in [Strike::None, Strike::Single, Strike::Double, Strike::Bold, Strike::Slash, Strike::Cross] {
            let mut s = seg("abc def", 10.0, serif(), 12.0);
            s.strike = st;
            let Item::Line(l) = line(10.0, vec![]) else { unreachable!() };
            let mut ops = Vec::new();
            seg_ops(&mut ops, &l, &s);
            if st == Strike::None {
                grund = ops.len();
            } else {
                assert!(ops.len() > grund, "{st:?}");
            }
        }
        // Leerzeichen bekommen Unterstreichung
        let mut s = seg("   ", 10.0, serif(), 12.0);
        s.under = LineKind::Single;
        let Item::Line(l) = line(10.0, vec![]) else { unreachable!() };
        let mut ops = Vec::new();
        seg_ops(&mut ops, &l, &s);
        assert_eq!(ops.len(), 1);
    }

    #[test]
    fn schatten_kontur_breite_abstand() {
        let Item::Line(l) = line(10.0, vec![]) else { unreachable!() };
        let mut s = seg("Wm", 10.0, serif(), 20.0);
        let mut plain = Vec::new();
        seg_ops(&mut plain, &l, &s);
        s.shadow = true;
        let mut sh = Vec::new();
        seg_ops(&mut sh, &l, &s);
        assert_eq!(sh.len(), plain.len() + 1);
        s.shadow = false;
        s.outline = true;
        let mut ou = Vec::new();
        seg_ops(&mut ou, &l, &s);
        assert!(matches!(ou[0], VOp::Stroke { .. }));
        // Zeichenabstand und Skalierung verändern die Ausdehnung
        let width = |s: &Seg| match &{ let mut o = Vec::new(); seg_ops(&mut o, &l, s); o }[0] {
            VOp::Fill(p, _) => p.bounds().right(),
            _ => 0.0,
        };
        let a = seg("Wm", 10.0, serif(), 20.0);
        let mut b = a.clone();
        b.spacing = 5.0;
        let mut c = a.clone();
        c.scale_x = 2.0;
        assert!(width(&b) > width(&a) + 4.0);
        assert!(width(&c) > width(&a) + 10.0);
    }

    #[test]
    fn wasserzeichen_und_seitenhintergrund() {
        let mut d = Doc::new();
        d.set.watermark.text = "ENTWURF".into();
        d.set.watermark.transparency = 0;
        d.set.watermark.color = 0xFF000000;
        let mut p = page(vec![]);
        p.bg = 0xFFFFEEDD;
        let l = lay(vec![p]);
        let ops = page_ops(&d, &l, 0, &Images::new());
        assert_eq!(ops.len(), 2);
        let pm = raster_page(&d, &l, 0, 1.0, &Images::new()).unwrap();
        assert!(dunkel(&pm, 100, 150, 200, 250) > 100, "Wasserzeichen in der Mitte");
        assert_eq!(px(&pm, 2, 2), (255, 238, 221));
        d.set.watermark.transparency = 100;
        assert_eq!(page_ops(&d, &l, 0, &Images::new()).len(), 1);
        d.set.watermark.text.clear();
        let p0 = lay(vec![page(vec![])]);
        assert!(page_ops(&d, &p0, 0, &Images::new()).is_empty(), "weißer Grund wird nicht gezeichnet");
    }

    #[test]
    fn pdf_svg_und_vorschau() {
        let d = doc_mit_objekten();
        let mut p2 = page(vec![line(20.0, vec![seg("Seite zwei", 40.0, serif(), 14.0)])]);
        p2.w = 200.0;
        p2.h = 100.0;
        let l = lay(vec![page(vec![line(20.0, vec![seg("Seite eins", 40.0, serif(), 14.0)])]), p2.clone(), p2]);
        let pdf_all = pdf(&d, &l, "Test", &Images::new());
        assert!(pdf_all.starts_with(b"%PDF"));
        let count = |b: &[u8], n: &[u8]| b.windows(n.len()).filter(|w| *w == n).count();
        assert_eq!(count(&pdf_all, b"/Type /Page /Parent"), 3);
        assert!(count(&pdf_all, b"/MediaBox [0 0 200 100]") >= 2, "eigene Seitengröße");
        let sel = pdf_pages(&d, &l, "Test", &Images::new(), &[0, 2, 17]);
        assert_eq!(count(&sel, b"/Type /Page /Parent"), 2);
        let none = pdf_pages(&d, &l, "Test", &Images::new(), &[]);
        assert!(none.starts_with(b"%PDF"));
        let png = thumb(&d, &l, &Images::new()).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        let im = image::load_from_memory(&png).unwrap();
        assert!(im.height() <= 512 && im.width() <= 512 && im.width() > 100);
        let svg = svg_page(&d, &l, 0, &Images::new());
        assert!(svg.contains("<svg") && svg.contains("<path"));
        assert!(page_png(&d, &l, 1, 0.5, &Images::new()).is_some());
        assert!(page_png(&d, &l, 5, 1.0, &Images::new()).is_none());
    }

    #[test]
    fn leeres_und_kaputtes_ueberlebt() {
        let d = Doc::new();
        let l = Layout::default();
        assert!(page_ops(&d, &l, 0, &Images::new()).is_empty());
        assert!(raster_page(&d, &l, 0, 1.0, &Images::new()).is_none());
        assert!(thumb(&d, &l, &Images::new()).is_none());
        assert!(pdf(&d, &l, "", &Images::new()).starts_with(b"%PDF"));
        assert!(svg_page(&d, &l, 0, &Images::new()).contains("<svg"));
        // unausgeglichene Zuschnitte, kaputte Zahlen
        let mut s = seg("x", f32::NAN, serif(), f32::NAN);
        s.scale_x = f32::NAN;
        s.spacing = f32::INFINITY;
        let items = vec![Item::ClipEnd, Item::ClipStart(Rect::new(0.0, 0.0, 10.0, 10.0)), line(f32::NAN, vec![s]), Item::Fill { r: Rect::new(f32::NAN, 0.0, 1.0, 1.0), color: 1 }];
        let l = lay(vec![page(items), Page::default()]);
        let ops = page_ops(&d, &l, 0, &Images::new());
        assert!(matches!(ops.last(), Some(VOp::Restore)));
        let _ = raster_page(&d, &l, 0, 1.0, &Images::new());
        let _ = raster_page(&d, &l, 1, 1.0, &Images::new());
        let _ = raster_page(&d, &l, 0, f32::NAN, &Images::new());
        let _ = pdf(&d, &l, "x", &Images::new());
    }

    #[test]
    fn alle_steuerelemente() {
        let mut d = Doc::new();
        for k in ControlKind::ALLE.iter().map(|(k, _)| *k) {
            for value in ["", "1", "Wert"] {
                let c = Control { kind: k, value: value.into(), label: "Name".into(), name: "n".into(), ..Control::default() };
                let mut ops = Vec::new();
                control_ops(&d, &mut ops, &c, &Rect::new(10.0, 10.0, 80.0, 16.0), &Images::new());
                assert!(!ops.is_empty(), "{k:?} {value}");
                let mut ops = Vec::new();
                control_ops(&d, &mut ops, &c, &Rect::new(10.0, 10.0, 0.0, 0.0), &Images::new());
                assert!(ops.is_empty());
            }
        }
        // Optionsfeld: Punkt nur bei „1“
        let ops = |v: &str| {
            let c = Control { kind: ControlKind::Radio, value: v.into(), ..Control::default() };
            let mut o = Vec::new();
            control_ops(&Doc::new(), &mut o, &c, &Rect::new(0.0, 0.0, 16.0, 16.0), &Images::new());
            o.len()
        };
        assert!(ops("1") > ops("0"));
        // nicht druckbar: nichts zeichnen
        let c = Control { kind: ControlKind::Text, noprint: true, ..Control::default() };
        let mut o = Vec::new();
        control_ops(&d, &mut o, &c, &Rect::new(0.0, 0.0, 50.0, 16.0), &Images::new());
        assert!(o.is_empty());
        d.set.watermark.text.clear();
    }
}

#[cfg(test)]
mod tests_jpg {
    use super::*;

    #[test]
    fn seite_als_jpeg_hat_jpeg_kennung() {
        let d = crate::ownwrite::io::text::import_text("Hallo Welt");
        let lay = crate::ownwrite::layout::layout(&d, &crate::ownwrite::layout::Cx::default());
        let j = page_jpg(&d, &lay, 0, 1.0, &Images::new(), 80).expect("JPEG");
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
        assert!(page_jpg(&d, &lay, 9, 1.0, &Images::new(), 80).is_none());
    }
}
