//! Icons von OwnWrite, direkt mit dem egui-Zeichner als Vektorzeichnung gemalt.
//!
//! Raster 24×24 Einheiten (2 Einheiten Rand), Linienstil wie bei modernen Outline-Icons: runde Enden,
//! Strichstärke 1,6 Einheiten. Gemalt wird nur in der übergebenen Farbe (und abgeschwächten Varianten davon).
#![allow(dead_code)]

use super::cmd::Icon;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};

type P = (f32, f32);

/// Zeichenhilfe: rechnet 24×24-Einheiten auf den Bildschirm um.
#[derive(Clone, Copy)]
struct G<'a> {
    p: &'a Painter,
    o: Pos2,
    s: f32,
    col: Color32,
    w: f32,
    /// Spiegelt waagerecht (für Wiederholen, Drehen rechts).
    flip: bool,
}

fn dirv(deg: f32) -> (f32, f32) {
    let r = deg.to_radians();
    (r.cos(), r.sin())
}

/// Punkte eines Kreisbogens (Winkel in Grad, 0 = rechts, wächst im Uhrzeigersinn; `a1 < a0` läuft zurück).
fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<P> {
    let n = (((a1 - a0).abs() / 9.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let (c, s) = dirv(a0 + (a1 - a0) * i as f32 / n as f32);
            (cx + r * c, cy + r * s)
        })
        .collect()
}

/// Umriss eines abgerundeten Rechtecks.
fn rpath(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<P> {
    let r = r.min(w / 2.0).min(h / 2.0);
    if r <= 0.01 {
        return vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    }
    let mut v = arc_pts(x + r, y + r, r, 180.0, 270.0);
    v.extend(arc_pts(x + w - r, y + r, r, 270.0, 360.0));
    v.extend(arc_pts(x + w - r, y + h - r, r, 0.0, 90.0));
    v.extend(arc_pts(x + r, y + h - r, r, 90.0, 180.0));
    v
}

fn ellipse_pts(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<P> {
    (0..32)
        .map(|i| {
            let (c, s) = dirv(i as f32 * 360.0 / 32.0);
            (cx + rx * c, cy + ry * s)
        })
        .collect()
}

impl<'a> G<'a> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        let x = if self.flip { 24.0 - x } else { x };
        Pos2::new(self.o.x + x * self.s, self.o.y + y * self.s)
    }
    fn st(&self) -> Stroke {
        Stroke::new(self.w, self.col)
    }
    /// Gleiche Zeichenhilfe in anderer Farbe.
    fn with(&self, col: Color32) -> G<'a> {
        G { col, ..*self }
    }
    /// Abgeschwächte Farbe (für Nebensächliches wie Textzeilen).
    fn dim(&self, a: f32) -> G<'a> {
        self.with(self.col.gamma_multiply(a))
    }
    /// Dickere (`k` > 1) oder dünnere Striche.
    fn thick(&self, k: f32) -> G<'a> {
        G { w: self.w * k, ..*self }
    }
    fn cap(&self, x: f32, y: f32) {
        if self.col.a() == 255 {
            self.p.circle_filled(self.pt(x, y), self.w / 2.0, self.col);
        }
    }
    fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.p.line_segment([self.pt(x1, y1), self.pt(x2, y2)], self.st());
        self.cap(x1, y1);
        self.cap(x2, y2);
    }
    /// Waagerechte Linie von x1 nach x2 bei y.
    fn hl(&self, x1: f32, x2: f32, y: f32) {
        self.line(x1, y, x2, y);
    }
    fn poly(&self, pts: &[P], closed: bool) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        if closed {
            self.p.add(Shape::closed_line(v, self.st()));
        } else {
            self.p.add(Shape::line(v, self.st()));
            if pts.len() <= 8 {
                for &(x, y) in pts {
                    self.cap(x, y);
                }
            } else {
                self.cap(pts[0].0, pts[0].1);
                let l = pts[pts.len() - 1];
                self.cap(l.0, l.1);
            }
        }
    }
    /// Gefülltes konvexes Vieleck (ohne Umriss).
    fn fillp(&self, pts: &[P], col: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(Shape::convex_polygon(v, col, Stroke::NONE));
    }
    /// Gefülltes Vieleck, das vom Punkt `c` aus „sternförmig“ ist (auch nicht konvex).
    fn fill_star(&self, c: P, pts: &[P], col: Color32) {
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            self.fillp(&[c, a, b], col);
        }
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.poly(&rpath(x, y, w, h, r), true);
    }
    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, col: Color32) {
        self.fillp(&rpath(x, y, w, h, r), col);
    }
    /// Rechteck mit Umriss und halbtransparenter Füllung.
    fn rect_f(&self, x: f32, y: f32, w: f32, h: f32, r: f32, a: f32) {
        self.fill_rect(x, y, w, h, r, self.col.gamma_multiply(a));
        self.rect(x, y, w, h, r);
    }
    fn circle(&self, cx: f32, cy: f32, r: f32) {
        self.p.circle_stroke(self.pt(cx, cy), r * self.s, self.st());
    }
    fn fill_circle(&self, cx: f32, cy: f32, r: f32) {
        self.p.circle_filled(self.pt(cx, cy), r * self.s, self.col);
    }
    fn ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32) {
        self.poly(&ellipse_pts(cx, cy, rx, ry), true);
    }
    fn arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        self.poly(&arc_pts(cx, cy, r, a0, a1), false);
    }
    /// Pfeilspitze (offenes „>“) mit der Spitze bei (x,y), zeigt in Richtung `ang` (Grad).
    fn chev(&self, x: f32, y: f32, ang: f32, sz: f32) {
        let (a, b) = (dirv(ang + 135.0), dirv(ang - 135.0));
        self.poly(&[(x + sz * a.0, y + sz * a.1), (x, y), (x + sz * b.0, y + sz * b.1)], false);
    }
    fn arrow(&self, x1: f32, y1: f32, x2: f32, y2: f32, sz: f32) {
        self.line(x1, y1, x2, y2);
        self.chev(x2, y2, (y2 - y1).atan2(x2 - x1).to_degrees(), sz);
    }
    /// Bogen mit Pfeilspitze am Ende.
    fn arrow_arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, sz: f32) {
        let v = arc_pts(cx, cy, r, a0, a1);
        self.poly(&v, false);
        let (p, q) = (v[v.len() - 2], v[v.len() - 1]);
        self.chev(q.0, q.1, (q.1 - p.1).atan2(q.0 - p.0).to_degrees(), sz);
    }
    fn dash(&self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let l = (dx * dx + dy * dy).sqrt();
        let n = ((l / 3.2).round() as i32).max(1);
        for i in 0..n {
            let (a, b) = (i as f32 / n as f32, (i as f32 + 0.6) / n as f32);
            self.line(x1 + dx * a, y1 + dy * a, x1 + dx * b, y1 + dy * b);
        }
    }
    fn dash_rect(&self, x: f32, y: f32, w: f32, h: f32) {
        self.dash(x, y, x + w, y);
        self.dash(x + w, y, x + w, y + h);
        self.dash(x + w, y + h, x, y + h);
        self.dash(x, y + h, x, y);
    }
    fn plus(&self, x: f32, y: f32, r: f32) {
        self.line(x - r, y, x + r, y);
        self.line(x, y - r, x, y + r);
    }
    fn cross(&self, x: f32, y: f32, r: f32) {
        self.line(x - r, y - r, x + r, y + r);
        self.line(x - r, y + r, x + r, y - r);
    }
    fn check(&self, x: f32, y: f32, r: f32) {
        self.poly(&[(x - r, y), (x - r * 0.35, y + r * 0.7), (x + r, y - r * 0.75)], false);
    }
    /// Buchstabe oder Ziffer aus der Schrift (mittig bei (x,y)).
    fn text(&self, x: f32, y: f32, size: f32, t: &str) {
        self.p.text(self.pt(x, y), Align2::CENTER_CENTER, t, FontId::proportional(size * self.s), self.col);
    }
    /// Gefüllter Punkt.
    fn dot(&self, x: f32, y: f32) {
        self.fill_circle(x, y, 1.15);
    }
}

// ---------------------------------------------------------------- Bausteine

/// Seite mit umgeknickter Ecke.
fn page(g: &G) {
    g.poly(&[(5.0, 3.0), (14.0, 3.0), (19.0, 8.0), (19.0, 21.0), (5.0, 21.0)], true);
    g.poly(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)], false);
}
/// Schmale Seite links (für Änderungsverfolgung); rechts bleibt Platz für ein Zeichen.
fn small_page(g: &G) {
    g.poly(&[(3.0, 3.0), (9.0, 3.0), (13.0, 7.0), (13.0, 21.0), (3.0, 21.0)], true);
    g.poly(&[(9.0, 3.0), (9.0, 7.0), (13.0, 7.0)], false);
    for y in [11.0, 14.5, 18.0] {
        g.dim(0.5).hl(6.0, 10.0, y);
    }
}
/// Textzeilen (abgeschwächt).
fn text_lines(g: &G, x1: f32, x2: f32, ys: &[f32]) {
    for &y in ys {
        g.dim(0.55).hl(x1, x2, y);
    }
}
/// Gitter mit 3×3 Zellen.
fn grid(g: &G, x: f32, y: f32, w: f32, h: f32) {
    g.rect(x, y, w, h, 2.0);
    for i in 1..3 {
        g.hl(x, x + w, y + h * i as f32 / 3.0);
        g.line(x + w * i as f32 / 3.0, y, x + w * i as f32 / 3.0, y + h);
    }
}
/// Gitter 3×3 mit betonter Zeile oder Spalte (0..2) und einem Zeichen darin (`plus`: Plus, sonst Kreuz).
fn grid_hi(g: &G, row: Option<usize>, col: Option<usize>, plus: bool) {
    let (x, y, w, h) = (3.0, 3.0, 18.0, 18.0);
    let (cx, cy) = match (row, col) {
        (Some(r), _) => (12.0, y + 6.0 * r as f32 + 3.0),
        (_, Some(c)) => (x + 6.0 * c as f32 + 3.0, 12.0),
        _ => (12.0, 12.0),
    };
    if let Some(r) = row {
        g.fill_rect(x, y + 6.0 * r as f32, w, 6.0, 0.0, g.col.gamma_multiply(0.4));
    }
    if let Some(c) = col {
        g.fill_rect(x + 6.0 * c as f32, y, 6.0, h, 0.0, g.col.gamma_multiply(0.4));
    }
    grid(g, x, y, w, h);
    if plus {
        g.plus(cx, cy, 2.0);
    } else {
        g.cross(cx, cy, 1.8);
    }
}
/// „A“ als Linienzug: Spitze oben bei (cx,top), Fuß bei y = `bot`.
fn letter_a(g: &G, cx: f32, top: f32, bot: f32, hw: f32) {
    g.poly(&[(cx - hw, bot), (cx, top), (cx + hw, bot)], false);
    let y = top + (bot - top) * 0.66;
    let k = hw * (y - top) / (bot - top);
    g.hl(cx - k, cx + k, y);
}
/// Sprechblase mit Schwanz unten links.
fn bubble(g: &G, x: f32, y: f32, w: f32, h: f32, r: f32, tail: f32) {
    let mut v = arc_pts(x + r, y + r, r, 180.0, 270.0);
    v.extend(arc_pts(x + w - r, y + r, r, 270.0, 360.0));
    v.extend(arc_pts(x + w - r, y + h - r, r, 0.0, 90.0));
    v.extend([(x + 9.0, y + h), (x + 4.0, y + h + tail), (x + 4.5, y + h)]);
    v.extend(arc_pts(x + r, y + h - r, r, 90.0, 180.0));
    g.poly(&v, true);
}
fn pencil(g: &G) {
    g.poly(&[(21.0, 6.5), (17.5, 3.0), (3.5, 17.0), (2.5, 21.5), (7.0, 20.5)], true);
    g.line(14.5, 6.0, 18.0, 9.5);
}
fn magnifier(g: &G, cx: f32, cy: f32, r: f32) {
    g.circle(cx, cy, r);
    let (c, s) = dirv(45.0);
    g.line(cx + (r + 0.8) * c, cy + (r + 0.8) * s, cx + (r + 5.2) * c, cy + (r + 5.2) * s);
}
fn gear(g: &G, cx: f32, cy: f32) {
    g.circle(cx, cy, 2.0);
    for i in 0..8 {
        let (c, s) = dirv(i as f32 * 45.0);
        g.line(cx + 3.0 * c, cy + 3.0 * s, cx + 4.1 * c, cy + 4.1 * s);
    }
}
fn envelope(g: &G, x: f32, y: f32, w: f32, h: f32) {
    g.rect(x, y, w, h, 2.0);
    g.poly(&[(x + 0.6, y + 2.0), (x + w / 2.0, y + h * 0.58), (x + w - 0.6, y + 2.0)], false);
}
fn star_pts(cx: f32, cy: f32, r: f32) -> Vec<P> {
    (0..10)
        .map(|i| {
            let (c, s) = dirv(-90.0 + i as f32 * 36.0);
            let rr = if i % 2 == 0 { r } else { r * 0.42 };
            (cx + rr * c, cy + rr * s)
        })
        .collect()
}
/// Zwei überlappende Quadrate; `top_b`: das untere rechte liegt oben. Das obere ist halbtransparent gefüllt.
fn stack(g: &G, top_b: bool) {
    if top_b {
        g.poly(&[(8.0, 11.0), (2.0, 11.0), (2.0, 2.0), (11.0, 2.0), (11.0, 8.0)], false);
        g.rect_f(8.0, 8.0, 9.0, 9.0, 1.5, 0.3);
    } else {
        g.poly(&[(8.0, 11.0), (8.0, 17.0), (17.0, 17.0), (17.0, 8.0), (11.0, 8.0)], false);
        g.rect_f(2.0, 2.0, 9.0, 9.0, 1.5, 0.3);
    }
}
/// Drei Textzeilen in Absatzform (für Zellen/Absätze).
fn rows(g: &G, x1: f32, x2: f32, ys: &[f32]) {
    for (i, &y) in ys.iter().enumerate() {
        g.hl(x1, if i + 1 == ys.len() { x1 + (x2 - x1) * 0.6 } else { x2 }, y);
    }
}

// ---------------------------------------------------------------- Öffentliche Funktionen

/// Malt das Icon mittig in `rect` (quadratisch, üblich 16–24 pt) in der Farbe `col`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, col: Color32) {
    run(p, rect, icon, col, col.gamma_multiply(0.45));
}

/// Wie `paint`, zusätzlich ein Farbbalken unten (für Schriftfarbe, Hervorhebung, Absatz-/Zellhintergrund: zeigt die zuletzt gewählte Farbe).
pub fn paint_bar(p: &Painter, rect: Rect, icon: Icon, col: Color32, bar: Color32) {
    run(p, rect, icon, col, bar);
}

fn run(p: &Painter, rect: Rect, icon: Icon, col: Color32, bar: Color32) {
    if icon == Icon::None {
        return;
    }
    let s = rect.width().min(rect.height()) / 24.0;
    if s <= 0.0 {
        return;
    }
    let o = rect.center() - egui::vec2(12.0, 12.0) * s;
    let g = G { p, o, s, col, w: (1.6 * s).max(1.2), flip: false };
    draw(&g, icon, bar);
}

/// Die Zeichnung jedes Icons (24×24 Einheiten). Ohne `_`-Zweig: ein neues Icon erzwingt hier eine Zeichnung.
fn draw(g: &G, icon: Icon, bar: Color32) {
    let g = *g;
    let dim = g.dim(0.5);
    let fl = G { flip: true, ..g };
    match icon {
        Icon::None => {}
        // ---- Datei
        Icon::DocNew => {
            page(&g);
            g.plus(12.0, 15.0, 2.8);
        }
        Icon::Template => {
            g.rect(4.0, 3.0, 16.0, 18.0, 2.0);
            g.fill_rect(4.0, 3.0, 16.0, 6.0, 2.0, g.col.gamma_multiply(0.35));
            g.hl(4.0, 20.0, 9.0);
            g.line(10.0, 9.0, 10.0, 21.0);
            text_lines(&g, 13.0, 17.5, &[13.0, 17.0]);
        }
        Icon::Open => {
            g.poly(&[(3.0, 18.5), (3.0, 5.0), (9.0, 5.0), (11.0, 8.0), (18.0, 8.0), (18.0, 11.0)], false);
            g.poly(&[(3.0, 18.5), (6.0, 11.0), (22.0, 11.0), (19.0, 18.5)], true);
        }
        Icon::Close => {
            page(&g);
            g.cross(12.0, 14.5, 2.6);
        }
        Icon::History => {
            let mut v = arc_pts(12.0, 12.0, 9.0, 180.0, -130.0);
            v.push((3.0, 8.0));
            g.poly(&v, false);
            g.poly(&[(3.0, 3.0), (3.0, 8.0), (8.0, 8.0)], false);
            g.poly(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)], false);
        }
        Icon::Save => {
            g.poly(&rpath(4.0, 3.0, 16.0, 18.0, 2.0), true);
            g.poly(&[(8.0, 3.0), (8.0, 8.0), (15.0, 8.0), (15.0, 3.0)], false);
            g.poly(&[(7.0, 21.0), (7.0, 13.0), (17.0, 13.0), (17.0, 21.0)], false);
        }
        Icon::SaveAs => {
            g.poly(&rpath(3.0, 3.0, 14.0, 14.0, 2.0), true);
            g.poly(&[(6.0, 3.0), (6.0, 7.0), (12.0, 7.0), (12.0, 3.0)], false);
            g.poly(&[(6.0, 17.0), (6.0, 11.0), (14.0, 11.0), (14.0, 17.0)], false);
            g.plus(19.0, 19.0, 2.4);
        }
        Icon::Export => {
            g.poly(&[(4.0, 12.0), (4.0, 20.0), (20.0, 20.0), (20.0, 12.0)], false);
            g.arrow(12.0, 15.0, 12.0, 3.5, 3.5);
        }
        Icon::Pdf => {
            page(&g);
            g.text(12.0, 15.2, 9.5, "P");
        }
        Icon::Share => {
            g.circle(18.0, 5.0, 3.0);
            g.circle(6.0, 12.0, 3.0);
            g.circle(18.0, 19.0, 3.0);
            g.line(8.6, 10.6, 15.4, 6.4);
            g.line(8.6, 13.4, 15.4, 17.6);
        }
        Icon::Preview => {
            g.poly(&[(12.0, 20.0), (4.0, 20.0), (4.0, 3.0), (17.0, 3.0), (17.0, 8.0)], false);
            text_lines(&g, 7.5, 13.5, &[8.0, 12.0]);
            magnifier(&g, 14.5, 15.0, 4.2);
        }
        Icon::Print => {
            g.poly(&[(7.0, 9.0), (7.0, 3.0), (17.0, 3.0), (17.0, 9.0)], false);
            g.rect(3.0, 9.0, 18.0, 8.0, 2.0);
            g.poly(&[(7.0, 14.0), (7.0, 21.0), (17.0, 21.0), (17.0, 14.0)], true);
            g.dot(17.5, 12.2);
        }
        Icon::Info => {
            g.circle(12.0, 12.0, 9.0);
            g.line(12.0, 11.0, 12.0, 16.5);
            g.dot(12.0, 7.7);
        }
        // ---- Bearbeiten
        Icon::Undo | Icon::Redo => {
            let g = if icon == Icon::Redo { fl } else { g };
            g.poly(&[(9.0, 14.0), (4.0, 9.0), (9.0, 4.0)], false);
            let mut v = vec![(4.0, 9.0), (14.5, 9.0)];
            v.extend(arc_pts(14.5, 14.5, 5.5, -90.0, 90.0));
            v.push((11.0, 20.0));
            g.poly(&v, false);
        }
        Icon::Cut => {
            g.circle(6.0, 6.0, 3.0);
            g.circle(6.0, 18.0, 3.0);
            g.line(20.0, 4.0, 8.1, 15.9);
            g.line(14.5, 14.5, 20.0, 20.0);
            g.line(8.1, 8.1, 12.0, 12.0);
        }
        Icon::Copy => {
            g.poly(&[(4.0, 16.0), (4.0, 4.0), (16.0, 4.0), (16.0, 8.0)], false);
            g.rect(8.0, 8.0, 13.0, 13.0, 2.0);
        }
        Icon::Paste => {
            g.rect(5.0, 4.5, 14.0, 17.0, 2.0);
            g.rect(9.0, 2.5, 6.0, 4.0, 1.0);
            text_lines(&g, 8.5, 15.5, &[12.0, 16.0]);
        }
        Icon::SelectAll => {
            g.dash_rect(3.0, 3.0, 18.0, 18.0);
            g.fill_rect(7.0, 7.0, 10.0, 10.0, 1.0, g.col.gamma_multiply(0.35));
        }
        Icon::Find => magnifier(&g, 10.5, 10.5, 7.0),
        Icon::FindReplace => {
            magnifier(&g, 8.5, 8.5, 5.5);
            g.arrow(13.5, 17.5, 21.5, 17.5, 2.2);
            g.arrow(21.5, 21.5, 13.5, 21.5, 2.2);
        }
        Icon::FindNext => {
            magnifier(&g, 8.5, 9.0, 5.5);
            g.arrow(19.5, 9.0, 19.5, 20.0, 3.0);
        }
        Icon::FindPrev => {
            magnifier(&g, 8.5, 14.0, 5.5);
            g.arrow(19.5, 15.0, 19.5, 4.0, 3.0);
        }
        // ---- Änderungen verfolgen
        Icon::TrackRecord => {
            small_page(&g);
            g.circle(18.0, 16.5, 4.0);
            g.fill_circle(18.0, 16.5, 2.0);
        }
        Icon::TrackShow => {
            small_page(&g);
            g.poly(&[(14.0, 16.5), (16.0, 14.4), (18.5, 13.8), (21.0, 14.4), (23.0, 16.5), (21.0, 18.6), (18.5, 19.2), (16.0, 18.6), (14.0, 16.5)], false);
            g.fill_circle(18.5, 16.5, 1.4);
        }
        Icon::TrackNext => {
            small_page(&g);
            g.arrow(14.5, 17.0, 22.0, 17.0, 2.6);
        }
        Icon::TrackPrev => {
            small_page(&g);
            g.arrow(22.0, 17.0, 14.5, 17.0, 2.6);
        }
        Icon::TrackAccept => {
            small_page(&g);
            g.poly(&[(14.5, 17.0), (17.5, 20.0), (22.5, 13.0)], false);
        }
        Icon::TrackReject => {
            small_page(&g);
            g.cross(18.5, 16.5, 3.2);
        }
        Icon::TrackAcceptAll => {
            small_page(&g);
            g.poly(&[(14.5, 13.0), (16.5, 15.0), (21.5, 9.5)], false);
            g.poly(&[(14.5, 19.0), (16.5, 21.0), (21.5, 15.5)], false);
        }
        Icon::TrackRejectAll => {
            small_page(&g);
            g.cross(18.5, 12.0, 2.0);
            g.cross(18.5, 19.0, 2.0);
        }
        // ---- Ansicht
        Icon::EditMode => pencil(&g),
        Icon::ViewNormal => {
            g.rect(5.0, 3.0, 14.0, 18.0, 2.0);
            text_lines(&g, 8.5, 15.5, &[8.0, 12.0, 16.0]);
        }
        Icon::ViewWeb => {
            g.circle(12.0, 12.0, 9.0);
            g.hl(3.0, 21.0, 12.0);
            g.ellipse(12.0, 12.0, 4.2, 9.0);
        }
        Icon::Ruler => {
            g.rect(2.0, 7.0, 20.0, 10.0, 1.5);
            for (i, x) in [6.0, 10.0, 14.0, 18.0].iter().enumerate() {
                g.line(*x, 7.0, *x, if i % 2 == 0 { 11.5 } else { 10.0 });
            }
        }
        Icon::Comment => {
            bubble(&g, 3.0, 4.0, 18.0, 13.0, 3.0, 4.0);
            text_lines(&g, 7.0, 17.0, &[8.5, 12.5]);
        }
        Icon::Marks => {
            g.line(13.0, 4.0, 13.0, 20.0);
            g.line(17.0, 4.0, 17.0, 20.0);
            let mut v = vec![(19.0, 4.0), (9.5, 4.0)];
            v.extend(arc_pts(9.5, 8.5, 4.5, 270.0, 90.0));
            v.push((13.0, 13.0));
            g.poly(&v, false);
        }
        Icon::Sidebar => {
            g.rect(3.0, 4.0, 18.0, 16.0, 2.0);
            g.fill_rect(15.0, 4.0, 6.0, 16.0, 2.0, g.col.gamma_multiply(0.35));
            g.line(15.0, 4.0, 15.0, 20.0);
        }
        Icon::Props => {
            for (y, x) in [(6.0, 8.0), (12.0, 16.0), (18.0, 10.0)] {
                g.hl(3.0, x - 2.6, y);
                g.hl(x + 2.6, 21.0, y);
                g.circle(x, y, 2.3);
            }
        }
        Icon::Styles => {
            letter_a(&g, 8.0, 5.0, 19.0, 5.5);
            g.text(18.0, 15.0, 11.0, "a");
        }
        Icon::Gallery => {
            g.poly(&[(8.0, 8.0), (8.0, 5.0), (10.0, 3.0), (19.0, 3.0), (21.0, 5.0), (21.0, 14.0), (19.0, 16.0), (16.0, 16.0)], false);
            g.rect(3.0, 8.0, 13.0, 13.0, 2.0);
            g.poly(&[(3.5, 18.0), (7.5, 13.5), (11.0, 17.0), (13.0, 15.0), (15.5, 18.0)], false);
        }
        Icon::Navigator => {
            g.circle(12.0, 12.0, 9.0);
            g.fillp(&[(15.8, 8.2), (13.4, 13.4), (10.6, 10.6)], g.col.gamma_multiply(0.45));
            g.poly(&[(15.8, 8.2), (13.4, 13.4), (8.2, 15.8), (10.6, 10.6)], true);
        }
        Icon::PageDeck => {
            g.rect(5.0, 3.0, 14.0, 18.0, 2.0);
            g.dash_rect(8.0, 6.5, 8.0, 11.0);
        }
        Icon::FullScreen => {
            g.poly(&[(3.0, 9.0), (3.0, 3.0), (9.0, 3.0)], false);
            g.poly(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)], false);
            g.poly(&[(21.0, 15.0), (21.0, 21.0), (15.0, 21.0)], false);
            g.poly(&[(9.0, 21.0), (3.0, 21.0), (3.0, 15.0)], false);
        }
        Icon::ZoomIn => {
            magnifier(&g, 10.5, 10.5, 7.0);
            g.plus(10.5, 10.5, 3.0);
        }
        Icon::ZoomOut => {
            magnifier(&g, 10.5, 10.5, 7.0);
            g.hl(7.5, 13.5, 10.5);
        }
        Icon::ViewSingle => g.rect(7.0, 3.0, 10.0, 18.0, 1.5),
        Icon::ViewMulti => {
            for x in [2.0, 9.0, 16.0] {
                g.rect(x, 6.0, 6.0, 12.0, 1.2);
            }
        }
        Icon::ViewBook => {
            g.poly(&[(3.0, 4.5), (8.5, 4.5), (12.0, 7.0), (15.5, 4.5), (21.0, 4.5), (21.0, 18.5), (15.0, 18.5), (12.0, 20.5), (9.0, 18.5), (3.0, 18.5)], true);
            g.line(12.0, 7.0, 12.0, 20.5);
        }
        Icon::PageBreak => {
            g.poly(&[(6.0, 9.0), (6.0, 3.0), (18.0, 3.0), (18.0, 9.0)], false);
            g.dash(3.0, 12.0, 21.0, 12.0);
            g.poly(&[(6.0, 15.0), (6.0, 21.0), (18.0, 21.0), (18.0, 15.0)], false);
        }
        // ---- Einfügen
        Icon::Image => {
            g.rect(3.0, 3.0, 18.0, 18.0, 2.5);
            g.circle(8.5, 8.5, 1.8);
            g.poly(&[(3.5, 18.0), (9.0, 13.0), (13.0, 17.0), (16.0, 14.0), (20.5, 18.5)], false);
        }
        Icon::Chart => {
            g.poly(&[(3.0, 3.0), (3.0, 21.0), (21.0, 21.0)], false);
            g.rect_f(7.0, 12.0, 3.0, 6.0, 0.5, 0.35);
            g.rect_f(12.0, 6.0, 3.0, 12.0, 0.5, 0.35);
            g.rect_f(17.0, 9.5, 3.0, 8.5, 0.5, 0.35);
        }
        Icon::Formula => {
            g.poly(&[(3.0, 13.0), (6.0, 13.0), (9.5, 20.0), (13.5, 4.5), (21.0, 4.5)], false);
            g.line(15.0, 11.0, 20.0, 17.0);
            g.line(20.0, 11.0, 15.0, 17.0);
        }
        Icon::Draw => {
            g.rect_f(11.0, 11.0, 10.0, 10.0, 1.5, 0.3);
            g.circle(8.5, 8.5, 5.5);
            g.line(14.5, 4.0, 21.0, 4.0);
        }
        Icon::ShLine => {
            g.line(4.0, 20.0, 20.0, 4.0);
            g.circle(4.0, 20.0, 1.2);
            g.circle(20.0, 4.0, 1.2);
        }
        Icon::ShArrow => g.arrow(4.0, 20.0, 20.0, 4.0, 7.0),
        Icon::ShRect => g.rect_f(3.0, 5.0, 18.0, 14.0, 1.5, 0.25),
        Icon::ShEllipse => {
            g.fillp(&ellipse_pts(12.0, 12.0, 9.0, 6.5), g.col.gamma_multiply(0.25));
            g.ellipse(12.0, 12.0, 9.0, 6.5);
        }
        Icon::ShStar => {
            let v = star_pts(12.0, 12.8, 10.0);
            g.fill_star((12.0, 12.8), &v, g.col.gamma_multiply(0.25));
            g.poly(&v, true);
        }
        Icon::ShCallout => {
            let v = [(3.0, 4.0), (21.0, 4.0), (21.0, 16.0), (11.0, 16.0), (5.0, 21.5), (6.5, 16.0), (3.0, 16.0)];
            g.fill_star((12.0, 10.0), &v, g.col.gamma_multiply(0.25));
            g.poly(&v, true);
        }
        Icon::Section => {
            g.hl(4.0, 20.0, 4.0);
            g.rect_f(4.0, 8.0, 16.0, 8.0, 1.5, 0.3);
            g.hl(4.0, 14.0, 20.0);
        }
        Icon::TextBox => {
            g.rect(3.0, 4.0, 18.0, 16.0, 2.0);
            g.hl(8.0, 16.0, 9.0);
            g.line(12.0, 9.0, 12.0, 16.0);
        }
        Icon::CommentAdd => {
            bubble(&g, 3.0, 4.0, 18.0, 13.0, 3.0, 4.0);
            g.plus(12.0, 10.5, 3.0);
        }
        Icon::Fontwork => {
            letter_a(&g, 12.0, 3.5, 14.0, 5.5);
            g.poly(&[(3.0, 19.0), (7.0, 17.0), (12.0, 19.0), (17.0, 21.0), (21.0, 19.0)], false);
        }
        Icon::Frame => {
            g.rect(4.0, 4.0, 16.0, 16.0, 0.5);
            for (x, y) in [(4.0, 4.0), (20.0, 4.0), (4.0, 20.0), (20.0, 20.0)] {
                g.fill_rect(x - 1.8, y - 1.8, 3.6, 3.6, 0.5, g.col);
            }
        }
        Icon::Caption => {
            g.rect(3.0, 3.0, 18.0, 11.0, 2.0);
            g.poly(&[(3.5, 12.0), (8.0, 8.0), (11.0, 11.0), (14.0, 8.5), (20.5, 13.0)], false);
            g.hl(6.0, 18.0, 18.0);
            g.hl(9.0, 15.0, 21.0);
        }
        Icon::Link => {
            for (cx, cy) in [(8.3, 15.7), (15.7, 8.3)] {
                let h = 3.4;
                let (c, s) = dirv(-45.0);
                let (ax, ay, bx, by) = (cx - h * c, cy - h * s, cx + h * c, cy + h * s);
                let mut v = arc_pts(bx, by, 3.0, -135.0, -135.0 + 180.0);
                v.extend(arc_pts(ax, ay, 3.0, 45.0, 225.0));
                g.poly(&v, true);
            }
        }
        Icon::Bookmark => g.poly(&[(6.0, 3.0), (18.0, 3.0), (18.0, 21.0), (12.0, 16.5), (6.0, 21.0)], true),
        Icon::CrossRef => {
            g.rect(3.0, 3.0, 9.0, 6.0, 1.2);
            g.rect(12.0, 15.0, 9.0, 6.0, 1.2);
            g.poly(&[(7.5, 9.0), (7.5, 18.0)], false);
            g.arrow(7.5, 18.0, 11.2, 18.0, 2.4);
        }
        Icon::Special => {
            let mut v = vec![(4.5, 20.0), (8.7, 20.0)];
            v.extend(arc_pts(12.0, 10.5, 7.0, 125.0, 415.0));
            v.extend([(15.3, 20.0), (19.5, 20.0)]);
            g.poly(&v, false);
        }
        Icon::HRule => {
            text_lines(&g, 5.0, 19.0, &[6.0]);
            text_lines(&g, 5.0, 19.0, &[9.0]);
            g.thick(1.3).hl(3.0, 21.0, 13.0);
            text_lines(&g, 5.0, 14.0, &[17.0]);
        }
        Icon::Footnote => {
            text_lines(&g, 4.0, 20.0, &[4.5, 8.5]);
            g.hl(4.0, 9.0, 13.5);
            g.text(5.0, 18.5, 6.5, "1");
            g.hl(8.5, 20.0, 18.5);
        }
        Icon::Endnote => {
            g.poly(&[(5.0, 3.0), (14.0, 3.0), (19.0, 8.0), (19.0, 21.0), (5.0, 21.0)], true);
            text_lines(&g, 8.0, 14.0, &[8.0]);
            g.hl(8.0, 11.0, 13.0);
            g.text(9.0, 17.0, 6.0, "1");
            g.hl(12.0, 16.0, 17.0);
        }
        Icon::Toc => {
            for (y, x) in [(6.0, 3.0), (12.0, 6.0), (18.0, 6.0)] {
                g.hl(x, 15.0, y);
                g.dim(0.5).hl(17.0, 21.0, y);
            }
        }
        Icon::PageNum => {
            g.rect(5.0, 3.0, 14.0, 18.0, 2.0);
            text_lines(&g, 8.5, 15.5, &[7.0]);
            g.line(11.0, 12.0, 10.0, 18.0);
            g.line(14.5, 12.0, 13.5, 18.0);
            g.hl(8.5, 16.0, 14.0);
            g.hl(8.0, 15.5, 16.5);
        }
        Icon::Field => {
            g.poly(&[(8.0, 4.0), (4.0, 4.0), (4.0, 20.0), (8.0, 20.0)], false);
            g.poly(&[(16.0, 4.0), (20.0, 4.0), (20.0, 20.0), (16.0, 20.0)], false);
            g.fill_rect(8.0, 9.0, 8.0, 6.0, 1.0, g.col.gamma_multiply(0.35));
        }
        Icon::Header => {
            g.rect(5.0, 3.0, 14.0, 18.0, 2.0);
            g.fill_rect(5.0, 3.0, 14.0, 5.5, 2.0, g.col.gamma_multiply(0.4));
            g.hl(5.0, 19.0, 8.5);
            text_lines(&g, 8.5, 15.5, &[12.5, 16.0]);
        }
        Icon::Footer => {
            g.rect(5.0, 3.0, 14.0, 18.0, 2.0);
            g.fill_rect(5.0, 15.5, 14.0, 5.5, 2.0, g.col.gamma_multiply(0.4));
            g.hl(5.0, 19.0, 15.5);
            text_lines(&g, 8.5, 15.5, &[8.0, 11.5]);
        }
        Icon::Envelope => envelope(&g, 2.0, 5.0, 20.0, 14.0),
        // ---- Zeichen
        Icon::Bold => {
            let b = g.thick(1.7);
            b.line(9.0, 4.0, 9.0, 20.0);
            b.line(9.0, 4.0, 18.0, 4.0);
            b.line(9.0, 12.0, 16.0, 12.0);
        }
        Icon::Italic => {
            let k = |x: f32, y: f32| (x + (13.0 - y) * 0.22, y);
            let (a, b, c, d, e) = (k(9.0, 4.0), k(9.0, 20.0), k(17.0, 4.0), k(9.5, 12.5), k(17.0, 20.0));
            g.line(a.0, a.1, b.0, b.1);
            g.line(c.0, c.1, d.0, d.1);
            g.line(k(11.8, 10.5).0, 10.5, e.0, e.1);
        }
        Icon::Underline => {
            let mut v = vec![(7.0, 3.0), (7.0, 10.5)];
            v.extend(arc_pts(12.0, 10.5, 5.0, 180.0, 0.0));
            v.push((17.0, 3.0));
            g.poly(&v, false);
            g.hl(5.0, 19.0, 20.5);
        }
        Icon::Strike => {
            let mut v = arc_pts(12.0, 7.75, 3.75, -20.0, -270.0);
            v.extend(arc_pts(12.0, 16.25, 3.75, -90.0, 160.0));
            g.poly(&v, false);
            g.hl(3.0, 21.0, 12.0);
        }
        Icon::Sup => {
            g.cross(8.5, 16.0, 4.5);
            g.text(18.0, 6.5, 10.0, "2");
        }
        Icon::Sub => {
            g.cross(8.5, 8.5, 4.5);
            g.text(18.0, 17.5, 10.0, "2");
        }
        Icon::Shadow => {
            g.text(15.0, 15.5, 14.0, "S");
            g.text(11.5, 12.0, 14.0, "S");
        }
        Icon::FontUp => {
            letter_a(&g, 8.0, 4.5, 20.0, 6.0);
            g.arrow(19.0, 20.0, 19.0, 5.0, 3.0);
        }
        Icon::FontDown => {
            letter_a(&g, 8.0, 9.0, 20.0, 4.6);
            g.arrow(19.0, 5.0, 19.0, 20.0, 3.0);
        }
        // ---- Absatz
        Icon::ParaSpaceUp => {
            g.arrow(5.0, 12.0, 5.0, 3.5, 2.8);
            g.arrow(5.0, 12.0, 5.0, 20.5, 2.8);
            for y in [5.0, 12.0, 19.0] {
                g.hl(10.0, 21.0, y);
            }
        }
        Icon::ParaSpaceDown => {
            g.arrow(5.0, 3.0, 5.0, 10.0, 2.8);
            g.arrow(5.0, 21.0, 5.0, 14.0, 2.8);
            for y in [9.0, 12.0, 15.0] {
                g.hl(10.0, 21.0, y);
            }
        }
        Icon::Indent => {
            g.hl(3.0, 21.0, 4.5);
            g.hl(12.0, 21.0, 9.5);
            g.hl(12.0, 21.0, 14.5);
            g.hl(3.0, 21.0, 19.5);
            g.arrow(3.0, 12.0, 9.0, 12.0, 2.6);
        }
        Icon::Outdent => {
            g.hl(3.0, 21.0, 4.5);
            g.hl(12.0, 21.0, 9.5);
            g.hl(12.0, 21.0, 14.5);
            g.hl(3.0, 21.0, 19.5);
            g.arrow(9.0, 12.0, 3.0, 12.0, 2.6);
        }
        Icon::AlignLeft => {
            for (i, y) in [5.0, 9.7, 14.3, 19.0].iter().enumerate() {
                g.hl(3.0, if i % 2 == 0 { 21.0 } else { 14.0 }, *y);
            }
        }
        Icon::AlignCenter => {
            for (i, y) in [5.0, 9.7, 14.3, 19.0].iter().enumerate() {
                let w = if i % 2 == 0 { 9.0 } else { 6.0 };
                g.hl(12.0 - w, 12.0 + w, *y);
            }
        }
        Icon::AlignRight => {
            for (i, y) in [5.0, 9.7, 14.3, 19.0].iter().enumerate() {
                g.hl(if i % 2 == 0 { 3.0 } else { 10.0 }, 21.0, *y);
            }
        }
        Icon::AlignJustify => {
            for y in [5.0, 9.7, 14.3, 19.0] {
                g.hl(3.0, 21.0, y);
            }
        }
        Icon::Bullets => {
            for y in [6.0, 12.0, 18.0] {
                g.fill_circle(4.5, y, 1.5);
                g.hl(9.5, 21.0, y);
            }
        }
        Icon::Numbers => {
            for (y, n) in [(6.0, "1"), (12.0, "2"), (18.0, "3")] {
                g.text(4.5, y, 6.8, n);
                g.hl(10.0, 21.0, y);
            }
        }
        Icon::ListDemote | Icon::ListPromote => {
            let (y1, y2, y3) = (4.5, 12.0, 19.5);
            for y in [y1, y3] {
                g.fill_circle(4.0, y, 1.4);
                g.hl(8.5, 21.0, y);
            }
            g.hl(13.0, 21.0, y2);
            if icon == Icon::ListDemote {
                g.arrow(3.0, y2, 9.5, y2, 2.6);
            } else {
                g.arrow(9.5, y2, 3.0, y2, 2.6);
            }
        }
        Icon::MoveDown => {
            text_lines(&g, 3.0, 14.0, &[5.0, 19.0]);
            g.rect_f(3.0, 9.5, 12.0, 5.0, 1.2, 0.3);
            g.arrow(19.5, 4.0, 19.5, 20.0, 3.2);
        }
        Icon::MoveUp => {
            text_lines(&g, 3.0, 14.0, &[5.0, 19.0]);
            g.rect_f(3.0, 9.5, 12.0, 5.0, 1.2, 0.3);
            g.arrow(19.5, 20.0, 19.5, 4.0, 3.2);
        }
        Icon::Brush => {
            g.thick(1.5).line(21.0, 3.0, 12.5, 11.5);
            g.poly(&[(10.5, 9.5), (14.5, 13.5), (12.5, 17.0), (4.5, 20.5), (6.0, 12.5)], true);
        }
        Icon::ClearFormat => {
            letter_a(&g, 9.0, 4.0, 19.0, 6.0);
            g.cross(18.0, 17.0, 3.0);
        }
        Icon::CharDlg => {
            g.rect(2.5, 3.5, 19.0, 17.0, 2.0);
            g.hl(2.5, 21.5, 8.0);
            letter_a(&g, 12.0, 10.5, 18.0, 3.8);
        }
        Icon::ParaDlg => {
            g.rect(2.5, 3.5, 19.0, 17.0, 2.0);
            g.hl(2.5, 21.5, 8.0);
            rows(&g, 6.0, 18.0, &[11.5, 14.5, 17.5]);
        }
        Icon::PageDlg => {
            g.rect(2.5, 3.5, 19.0, 17.0, 2.0);
            g.hl(2.5, 21.5, 8.0);
            g.rect(8.5, 10.5, 7.0, 7.5, 0.8);
        }
        Icon::Columns => {
            g.rect(3.0, 4.0, 8.0, 16.0, 1.5);
            g.rect(13.0, 4.0, 8.0, 16.0, 1.5);
            text_lines(&g, 5.5, 8.5, &[9.0, 13.0]);
            text_lines(&g, 15.5, 18.5, &[9.0, 13.0]);
        }
        // ---- Objekte
        Icon::Crop => {
            g.poly(&[(6.0, 2.0), (6.0, 16.0), (8.0, 18.0), (22.0, 18.0)], false);
            g.poly(&[(18.0, 22.0), (18.0, 8.0), (16.0, 6.0), (2.0, 6.0)], false);
        }
        Icon::WrapNone => {
            text_lines(&g, 3.0, 21.0, &[4.0, 7.5, 16.5, 20.0]);
            g.rect_f(8.0, 10.0, 8.0, 4.5, 1.0, 0.35);
        }
        Icon::WrapParallel => {
            text_lines(&g, 3.0, 21.0, &[4.0, 20.0]);
            g.rect_f(9.0, 8.0, 6.0, 8.0, 1.0, 0.35);
            text_lines(&g, 3.0, 6.5, &[9.0, 12.0, 15.0]);
            text_lines(&g, 17.5, 21.0, &[9.0, 12.0, 15.0]);
        }
        Icon::WrapOptimal => {
            text_lines(&g, 3.0, 21.0, &[4.0, 20.0]);
            g.fillp(&ellipse_pts(12.0, 12.0, 4.5, 4.5), g.col.gamma_multiply(0.35));
            g.circle(12.0, 12.0, 4.5);
            text_lines(&g, 3.0, 7.0, &[9.0, 12.0, 15.0]);
            text_lines(&g, 17.0, 21.0, &[9.0, 12.0, 15.0]);
        }
        Icon::WrapLeft => {
            text_lines(&g, 3.0, 21.0, &[4.0, 20.0]);
            g.rect_f(13.0, 8.0, 8.0, 8.0, 1.0, 0.35);
            text_lines(&g, 3.0, 10.0, &[9.0, 12.0, 15.0]);
        }
        Icon::WrapRight => {
            text_lines(&g, 3.0, 21.0, &[4.0, 20.0]);
            g.rect_f(3.0, 8.0, 8.0, 8.0, 1.0, 0.35);
            text_lines(&g, 14.0, 21.0, &[9.0, 12.0, 15.0]);
        }
        Icon::WrapThrough => {
            text_lines(&g, 3.0, 21.0, &[4.0, 8.0, 12.0, 16.0, 20.0]);
            g.rect(8.0, 6.0, 8.0, 12.0, 1.0);
        }
        Icon::ZFront => {
            stack(&g, true);
            g.arrow(20.5, 19.0, 20.5, 6.0, 2.6);
            g.hl(18.5, 22.5, 3.0);
        }
        Icon::ZForward => {
            stack(&g, true);
            g.arrow(20.5, 19.0, 20.5, 5.0, 2.6);
        }
        Icon::ZBackward => {
            stack(&g, false);
            g.arrow(20.5, 5.0, 20.5, 19.0, 2.6);
        }
        Icon::ZBack => {
            stack(&g, false);
            g.arrow(20.5, 5.0, 20.5, 18.0, 2.6);
            g.hl(18.5, 22.5, 21.0);
        }
        Icon::RotLeft | Icon::RotRight => {
            let g = if icon == Icon::RotRight { fl } else { g };
            g.arrow_arc(12.0, 12.0, 8.5, 60.0, -230.0, 3.2);
            g.fill_rect(9.0, 9.0, 6.0, 6.0, 1.0, g.col.gamma_multiply(0.4));
            g.rect(9.0, 9.0, 6.0, 6.0, 1.0);
        }
        Icon::FlipH => {
            g.dash(12.0, 2.5, 12.0, 21.5);
            g.fillp(&[(9.0, 6.0), (9.0, 19.0), (3.0, 19.0)], g.col.gamma_multiply(0.4));
            g.poly(&[(9.0, 6.0), (9.0, 19.0), (3.0, 19.0)], true);
            g.poly(&[(15.0, 6.0), (15.0, 19.0), (21.0, 19.0)], true);
        }
        Icon::FlipV => {
            g.dash(2.5, 12.0, 21.5, 12.0);
            g.fillp(&[(5.0, 9.0), (18.0, 9.0), (18.0, 3.0)], g.col.gamma_multiply(0.4));
            g.poly(&[(5.0, 9.0), (18.0, 9.0), (18.0, 3.0)], true);
            g.poly(&[(5.0, 15.0), (18.0, 15.0), (18.0, 21.0)], true);
        }
        Icon::StyleUpdate => {
            letter_a(&g, 8.0, 4.5, 19.0, 5.5);
            g.arrow_arc(17.5, 15.5, 3.8, 200.0, 480.0, 2.0);
        }
        Icon::StyleNew => {
            letter_a(&g, 8.0, 4.5, 19.0, 5.5);
            g.plus(18.0, 16.0, 3.2);
        }
        // ---- Tabelle
        Icon::Table => {
            g.fill_rect(3.0, 3.0, 18.0, 6.0, 2.0, g.col.gamma_multiply(0.35));
            grid(&g, 3.0, 3.0, 18.0, 18.0);
        }
        Icon::RowAbove => grid_hi(&g, Some(0), None, true),
        Icon::RowBelow => grid_hi(&g, Some(2), None, true),
        Icon::ColBefore => grid_hi(&g, None, Some(0), true),
        Icon::ColAfter => grid_hi(&g, None, Some(2), true),
        Icon::DelRow => grid_hi(&g, Some(1), None, false),
        Icon::DelCol => grid_hi(&g, None, Some(1), false),
        Icon::DelTable => {
            grid(&g.dim(0.5), 3.0, 3.0, 18.0, 18.0);
            g.thick(1.15).cross(12.0, 12.0, 9.0);
        }
        Icon::MergeCells => {
            g.rect(3.0, 5.0, 18.0, 14.0, 2.0);
            g.arrow(5.5, 12.0, 10.5, 12.0, 2.6);
            g.arrow(18.5, 12.0, 13.5, 12.0, 2.6);
        }
        Icon::SplitCells => {
            g.rect(3.0, 5.0, 18.0, 14.0, 2.0);
            g.line(12.0, 5.0, 12.0, 8.5);
            g.line(12.0, 15.5, 12.0, 19.0);
            g.arrow(10.5, 12.0, 5.5, 12.0, 2.6);
            g.arrow(13.5, 12.0, 18.5, 12.0, 2.6);
        }
        Icon::TableStyle => {
            g.fill_rect(3.0, 3.0, 18.0, 6.0, 2.0, g.col.gamma_multiply(0.5));
            g.fill_rect(3.0, 15.0, 18.0, 6.0, 2.0, g.col.gamma_multiply(0.25));
            grid(&g, 3.0, 3.0, 18.0, 18.0);
        }
        Icon::Sum => g.poly(&[(18.0, 4.0), (6.0, 4.0), (12.5, 12.0), (6.0, 20.0), (18.0, 20.0)], false),
        Icon::Sort => {
            g.arrow(5.0, 4.0, 5.0, 20.0, 3.0);
            g.hl(11.0, 15.0, 6.0);
            g.hl(11.0, 18.0, 12.0);
            g.hl(11.0, 21.0, 18.0);
        }
        Icon::TableProps => {
            g.rect(3.0, 3.0, 12.0, 12.0, 1.5);
            g.hl(3.0, 15.0, 7.0);
            g.hl(3.0, 15.0, 11.0);
            g.line(9.0, 7.0, 9.0, 15.0);
            gear(&g, 18.0, 18.0);
        }
        // ---- Formular
        Icon::FormText => {
            g.rect(2.0, 7.0, 20.0, 10.0, 2.0);
            g.line(6.0, 10.0, 6.0, 14.0);
            g.dim(0.5).hl(10.0, 18.0, 12.0);
        }
        Icon::FormCheck => {
            g.rect(4.0, 4.0, 16.0, 16.0, 3.0);
            g.check(12.0, 12.0, 4.0);
        }
        Icon::FormRadio => {
            g.circle(12.0, 12.0, 9.0);
            g.fill_circle(12.0, 12.0, 4.2);
        }
        Icon::FormList => {
            g.rect(2.0, 6.0, 20.0, 12.0, 2.0);
            g.line(15.0, 6.0, 15.0, 18.0);
            g.chev(18.5, 13.0, 90.0, 2.0);
            g.dim(0.5).hl(5.5, 11.5, 12.0);
        }
        Icon::FormButton => {
            g.rect_f(2.0, 7.0, 20.0, 10.0, 5.0, 0.2);
            g.hl(7.5, 16.5, 12.0);
        }
        // ---- Prüfen und Sonstiges
        Icon::Spell => {
            letter_a(&g, 7.0, 3.0, 13.5, 4.8);
            g.poly(&[(11.5, 17.0), (15.0, 20.5), (22.0, 11.5)], false);
        }
        Icon::AutoSpell => {
            letter_a(&g, 12.0, 3.5, 15.0, 6.0);
            g.poly(&[(3.0, 19.0), (5.5, 21.0), (8.0, 19.0), (10.5, 21.0), (13.0, 19.0), (15.5, 21.0), (18.0, 19.0), (21.0, 21.0)], false);
        }
        Icon::WordCount => {
            for (y, segs) in [(6.0, [(3.0, 8.0), (10.0, 14.5), (16.5, 21.0)]), (12.0, [(3.0, 6.0), (8.0, 15.0), (17.0, 21.0)]), (18.0, [(3.0, 10.0), (12.0, 16.0), (18.0, 18.0)])] {
                for (a, b) in segs {
                    g.hl(a, b, y);
                }
            }
        }
        Icon::MailMerge => {
            g.poly(&[(6.0, 8.0), (6.0, 5.0), (21.0, 5.0), (21.0, 16.0), (18.0, 16.0)], false);
            envelope(&g, 3.0, 8.0, 15.0, 12.0);
        }
        Icon::Refresh => {
            g.arrow_arc(12.0, 12.0, 8.0, 200.0, 335.0, 3.0);
            g.arrow_arc(12.0, 12.0, 8.0, 20.0, 155.0, 3.0);
        }
        Icon::Lock => {
            g.rect(4.0, 11.0, 16.0, 10.0, 2.0);
            let mut v = vec![(8.0, 11.0), (8.0, 7.0)];
            v.extend(arc_pts(12.0, 7.0, 4.0, 180.0, 360.0));
            v.push((16.0, 11.0));
            g.poly(&v, false);
            g.fill_circle(12.0, 16.0, 1.4);
        }
        Icon::Keyboard => {
            g.rect(2.0, 6.0, 20.0, 12.0, 2.0);
            for x in [6.0, 10.0, 14.0, 18.0] {
                g.fill_circle(x, 9.5, 0.95);
            }
            for x in [8.0, 12.0, 16.0] {
                g.fill_circle(x, 12.5, 0.95);
            }
            g.hl(8.0, 16.0, 15.3);
        }
        Icon::Search => {
            magnifier(&g, 10.5, 10.5, 7.0);
            g.poly(&[(8.5, 7.5), (12.0, 10.5), (8.5, 13.5)], false);
        }
        Icon::Help => {
            g.circle(12.0, 12.0, 9.0);
            let mut v = arc_pts(12.0, 9.8, 2.8, 180.0, 400.0);
            v.extend([(12.0, 13.4), (12.0, 14.4)]);
            g.poly(&v, false);
            g.fill_circle(12.0, 17.2, 0.9);
        }
        Icon::Back => g.arrow(20.0, 12.0, 4.5, 12.0, 6.0),
        // ---- Farben (mit Balken unten)
        Icon::FontColor => {
            letter_a(&g, 12.0, 2.5, 16.0, 6.5);
            g.fill_rect(3.0, 18.5, 18.0, 3.5, 1.2, bar);
        }
        Icon::HighlightColor => {
            g.poly(&[(15.0, 2.5), (21.0, 8.5), (14.0, 15.0), (8.5, 9.5)], true);
            g.poly(&[(8.5, 9.5), (14.0, 15.0), (7.5, 16.0), (4.5, 16.0)], true);
            g.fill_rect(3.0, 18.5, 18.0, 3.5, 1.2, bar);
        }
        Icon::ParaBgColor => {
            rows(&g, 3.0, 21.0, &[4.5, 8.5, 12.5, 16.0]);
            g.fill_rect(3.0, 18.5, 18.0, 3.5, 1.2, bar);
        }
        Icon::CellBgColor => {
            g.fill_rect(3.0, 2.5, 9.0, 6.5, 0.0, g.col.gamma_multiply(0.5));
            g.rect(3.0, 2.5, 18.0, 13.0, 2.0);
            g.hl(3.0, 21.0, 9.0);
            g.line(12.0, 2.5, 12.0, 15.5);
            g.fill_rect(3.0, 18.5, 18.0, 3.5, 1.2, bar);
        }
        Icon::Borders => {
            g.dim(0.35).hl(3.0, 21.0, 12.0);
            g.dim(0.35).line(12.0, 3.0, 12.0, 21.0);
            g.thick(1.3).rect(3.0, 3.0, 18.0, 18.0, 2.0);
        }
        Icon::VTop => {
            g.hl(3.0, 21.0, 3.5);
            g.rect_f(6.0, 7.0, 12.0, 6.0, 1.0, 0.3);
            dim.hl(3.0, 21.0, 20.5);
        }
        Icon::VCenter => {
            dim.hl(3.0, 21.0, 3.5);
            g.rect_f(6.0, 9.0, 12.0, 6.0, 1.0, 0.3);
            dim.hl(3.0, 21.0, 20.5);
        }
        Icon::VBottom => {
            dim.hl(3.0, 21.0, 3.5);
            g.rect_f(6.0, 11.0, 12.0, 6.0, 1.0, 0.3);
            g.hl(3.0, 21.0, 20.5);
        }
    }
}

/// Alle Icons (für Tests und die Übersicht), ohne `Icon::None`.
pub const ALL: &[Icon] = &[
        Icon::DocNew,
        Icon::Template,
        Icon::Open,
        Icon::Close,
        Icon::History,
        Icon::Save,
        Icon::SaveAs,
        Icon::Export,
        Icon::Pdf,
        Icon::Share,
        Icon::Preview,
        Icon::Print,
        Icon::Info,
        Icon::Undo,
        Icon::Redo,
        Icon::Cut,
        Icon::Copy,
        Icon::Paste,
        Icon::SelectAll,
        Icon::Find,
        Icon::FindReplace,
        Icon::TrackRecord,
        Icon::TrackShow,
        Icon::TrackNext,
        Icon::TrackPrev,
        Icon::TrackAccept,
        Icon::TrackReject,
        Icon::TrackAcceptAll,
        Icon::TrackRejectAll,
        Icon::EditMode,
        Icon::ViewNormal,
        Icon::ViewWeb,
        Icon::Ruler,
        Icon::Comment,
        Icon::Marks,
        Icon::Sidebar,
        Icon::Props,
        Icon::Styles,
        Icon::Gallery,
        Icon::Navigator,
        Icon::PageDeck,
        Icon::FullScreen,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::ViewSingle,
        Icon::ViewMulti,
        Icon::ViewBook,
        Icon::PageBreak,
        Icon::Image,
        Icon::Chart,
        Icon::Formula,
        Icon::Draw,
        Icon::ShLine,
        Icon::ShArrow,
        Icon::ShRect,
        Icon::ShEllipse,
        Icon::ShStar,
        Icon::ShCallout,
        Icon::Section,
        Icon::TextBox,
        Icon::CommentAdd,
        Icon::Fontwork,
        Icon::Frame,
        Icon::Caption,
        Icon::Link,
        Icon::Bookmark,
        Icon::CrossRef,
        Icon::Special,
        Icon::HRule,
        Icon::Footnote,
        Icon::Endnote,
        Icon::Toc,
        Icon::PageNum,
        Icon::Field,
        Icon::Header,
        Icon::Footer,
        Icon::Envelope,
        Icon::Bold,
        Icon::Italic,
        Icon::Underline,
        Icon::Strike,
        Icon::Sup,
        Icon::Sub,
        Icon::Shadow,
        Icon::FontUp,
        Icon::FontDown,
        Icon::ParaSpaceUp,
        Icon::ParaSpaceDown,
        Icon::Indent,
        Icon::Outdent,
        Icon::AlignLeft,
        Icon::AlignCenter,
        Icon::AlignRight,
        Icon::AlignJustify,
        Icon::Bullets,
        Icon::Numbers,
        Icon::ListDemote,
        Icon::ListPromote,
        Icon::MoveDown,
        Icon::MoveUp,
        Icon::Brush,
        Icon::ClearFormat,
        Icon::CharDlg,
        Icon::ParaDlg,
        Icon::PageDlg,
        Icon::Columns,
        Icon::Crop,
        Icon::WrapNone,
        Icon::WrapParallel,
        Icon::WrapOptimal,
        Icon::WrapLeft,
        Icon::WrapRight,
        Icon::WrapThrough,
        Icon::ZFront,
        Icon::ZForward,
        Icon::ZBackward,
        Icon::ZBack,
        Icon::RotLeft,
        Icon::RotRight,
        Icon::FlipH,
        Icon::FlipV,
        Icon::StyleUpdate,
        Icon::StyleNew,
        Icon::Table,
        Icon::RowAbove,
        Icon::RowBelow,
        Icon::ColBefore,
        Icon::ColAfter,
        Icon::DelRow,
        Icon::DelCol,
        Icon::DelTable,
        Icon::MergeCells,
        Icon::SplitCells,
        Icon::TableStyle,
        Icon::Sum,
        Icon::Sort,
        Icon::TableProps,
        Icon::FormText,
        Icon::FormCheck,
        Icon::FormRadio,
        Icon::FormList,
        Icon::FormButton,
        Icon::Spell,
        Icon::AutoSpell,
        Icon::WordCount,
        Icon::MailMerge,
        Icon::Refresh,
        Icon::Lock,
        Icon::Keyboard,
        Icon::Search,
        Icon::Help,
        Icon::Back,
        Icon::FontColor,
        Icon::HighlightColor,
        Icon::ParaBgColor,
        Icon::CellBgColor,
        Icon::Borders,
        Icon::VTop,
        Icon::VCenter,
        Icon::VBottom,
        Icon::FindNext,
        Icon::FindPrev,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::softraster::SoftPainter;

    fn lauf(ctx: &egui::Context, raw: egui::RawInput, f: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
        ctx.run_ui(raw, f)
    }

    #[test]
    fn alle_icons_malbar() {
        let mut seen = std::collections::HashSet::new();
        for &i in ALL {
            assert!(i != Icon::None, "None gehört nicht in ALL");
            assert!(seen.insert(i), "Icon doppelt in ALL: {i:?}");
        }
        for c in super::super::cmd::CMDS {
            if c.icon != Icon::None {
                assert!(ALL.contains(&c.icon), "Icon fehlt in ALL: {:?}", c.icon);
            }
        }
        let ctx = egui::Context::default();
        let mut out = lauf(&ctx, egui::RawInput::default(), |ui| {
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            for &i in ALL.iter().chain([Icon::None].iter()) {
                for size in [14.0, 18.0, 24.0, 40.0] {
                    let r = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(size, size));
                    paint(&p, r, i, Color32::BLACK);
                    paint_bar(&p, r, i, Color32::BLACK, Color32::RED);
                }
            }
            paint(&p, Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(0.0, 0.0)), Icon::Bold, Color32::BLACK);
        });
        out.textures_delta.clear();
    }

    /// Rendert alle Icons in eine PNG-Datei (Sichtprüfung): `cargo test -p owndraw --lib ui::ownwrite::icons -- --ignored`.
    fn blatt(pfad: &str, icon: f32, zelle: egui::Vec2, ppp: f32, namen: bool, dunkel: bool) {
        let cols = 12usize;
        let rows = ALL.len().div_ceil(cols);
        let (w, h) = ((cols as f32 * zelle.x) as usize, (rows as f32 * zelle.y + 8.0) as usize);
        let (pw, ph) = ((w as f32 * ppp) as usize, (h as f32 * ppp) as usize);
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32))), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let (bg, fg) = if dunkel { (Color32::from_rgb(32, 34, 38), Color32::from_rgb(230, 232, 236)) } else { (Color32::from_rgb(248, 248, 250), Color32::from_rgb(40, 44, 52)) };
        let out = lauf(&ctx, raw, |ui| {
            let p = ui.painter().clone();
            for (n, &i) in ALL.iter().enumerate() {
                let (cx, cy) = ((n % cols) as f32 * zelle.x, (n / cols) as f32 * zelle.y + 4.0);
                let r = Rect::from_center_size(egui::pos2(cx + zelle.x / 2.0, cy + icon / 2.0 + 3.0), egui::vec2(icon, icon));
                if icon > 30.0 {
                    p.rect_stroke(r, 0.0, Stroke::new(0.5, fg.gamma_multiply(0.12)), egui::StrokeKind::Inside);
                }
                paint_bar(&p, r, i, fg, Color32::from_rgb(220, 60, 60));
                if namen {
                    p.text(egui::pos2(cx + zelle.x / 2.0, cy + icon + 11.0), Align2::CENTER_CENTER, format!("{i:?}"), FontId::proportional(7.5), fg.gamma_multiply(0.7));
                }
            }
        });
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        let mut d = out.textures_delta;
        let mut sp = SoftPainter::new();
        sp.paint(pw, ph, bg, &prims, ppp, &mut d);
        let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        let img = image::RgbaImage::from_raw(pw as u32, ph as u32, flat).unwrap();
        img.save(pfad).unwrap();
    }

    #[test]
    #[ignore]
    fn icon_blatt() {
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        blatt(&format!("{dir}/icons.png"), 48.0, egui::vec2(64.0, 68.0), 1.0, true, false);
        blatt(&format!("{dir}/icons_klein.png"), 18.0, egui::vec2(36.0, 30.0), 3.0, false, false);
        blatt(&format!("{dir}/icons_dunkel.png"), 24.0, egui::vec2(40.0, 34.0), 2.0, false, true);
    }
}
