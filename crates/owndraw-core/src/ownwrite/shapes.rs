//! Weitere Formen: Grundformen, Symbole, Blockpfeile, Sterne und Banner, Legenden, Flussdiagramm.
//!
//! Jede Form ist ein Eintrag in [`DEFS`] (Kennung, Beschriftung, Kategorie, OOXML-Name, Pfadbauer). Gespeichert wird
//! die Kennung ([`StdShape`] als Text), damit neue Formen die Reihenfolge nicht stören. Die Pfade werden in
//! Anteilen der Rahmengröße (0..1) gebaut. Manche Formen haben einen Ziehpunkt (`Frame::adj`, 0..1).
//!
//! Die OOXML-Namen sind die `prstGeom`-Namen von DOCX bzw. `draw:type="ooxml-…"` von ODT.

use crate::canvas::arc_to;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::f32::consts::{PI, TAU};
use tiny_skia::{Path, PathBuilder};

/// Kategorie einer Form (Untermenü und Galerie).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cat {
    Basic,
    Symbol,
    Arrow,
    Star,
    Callout,
    Flow,
}

impl Cat {
    pub const ALL: [Cat; 6] = [Cat::Basic, Cat::Symbol, Cat::Arrow, Cat::Star, Cat::Callout, Cat::Flow];
    pub fn label(self) -> &'static str {
        match self {
            Cat::Basic => "Grundformen",
            Cat::Symbol => "Symbolformen",
            Cat::Arrow => "Blockpfeile",
            Cat::Star => "Sterne und Banner",
            Cat::Callout => "Legenden",
            Cat::Flow => "Flussdiagramm",
        }
    }
}

/// Wo der Ziehpunkt einer Form sitzt (`a` = 0..1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    None,
    /// Oberkante, x = a / 2 (von links).
    TopX,
    /// Oberkante, x = 1 − a / 2 (von rechts).
    TopRight,
    /// Unterkante, x = a.
    BottomX,
}

/// Pfadbauer in Anteilen der Rahmengröße.
pub struct B {
    pb: PathBuilder,
    w: f32,
    h: f32,
}

impl B {
    fn m(&mut self, x: f32, y: f32) {
        self.pb.move_to(x * self.w, y * self.h);
    }
    fn l(&mut self, x: f32, y: f32) {
        self.pb.line_to(x * self.w, y * self.h);
    }
    fn q(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.pb.quad_to(cx * self.w, cy * self.h, x * self.w, y * self.h);
    }
    fn c(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(x1 * self.w, y1 * self.h, x2 * self.w, y2 * self.h, x * self.w, y * self.h);
    }
    fn z(&mut self) {
        self.pb.close();
    }
    /// Geschlossenes Vieleck.
    fn pg(&mut self, pts: &[(f32, f32)]) {
        if let Some((x, y)) = pts.first() {
            self.m(*x, *y);
            for (x, y) in &pts[1..] {
                self.l(*x, *y);
            }
            self.z();
        }
    }
    /// Offener Linienzug.
    fn pl(&mut self, pts: &[(f32, f32)]) {
        if let Some((x, y)) = pts.first() {
            self.m(*x, *y);
            for (x, y) in &pts[1..] {
                self.l(*x, *y);
            }
        }
    }
    /// Bogen im Kasten (l, t, r, b); setzt den Pfad fort (Linie zum Anfang).
    fn arc(&mut self, l: f32, t: f32, r: f32, b: f32, start: f32, sweep: f32) {
        arc_to(&mut self.pb, l * self.w, t * self.h, r * self.w, b * self.h, start, sweep);
    }
    /// Geschlossene Ellipse im Kasten; `rev` = gegen den Uhrzeigersinn (Loch).
    fn oval(&mut self, l: f32, t: f32, r: f32, b: f32, rev: bool) {
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        self.m(cx + rx, cy);
        self.arc(l, t, r, b, 0.0, if rev { -360.0 } else { 360.0 });
        self.z();
        let _ = ry;
    }
    /// Geschlossenes Rechteck (`rev` = Loch).
    fn rect(&mut self, l: f32, t: f32, r: f32, b: f32, rev: bool) {
        if rev {
            self.pg(&[(l, t), (l, b), (r, b), (r, t)]);
        } else {
            self.pg(&[(l, t), (r, t), (r, b), (l, b)]);
        }
    }
    /// Maß `f` (Anteil der kleineren Seite) als (Anteil an w, Anteil an h).
    fn s(&self, f: f32) -> (f32, f32) {
        let m = self.w.min(self.h);
        (f * m / self.w, f * m / self.h)
    }
    /// Abgerundetes Rechteck mit Eckenmaß (rx, ry); `corners` = oben links, oben rechts, unten rechts, unten links.
    fn rrect(&mut self, l: f32, t: f32, r: f32, b: f32, rx: f32, ry: f32, corners: [bool; 4]) {
        let (a, bb, c, d) = (corners[0], corners[1], corners[2], corners[3]);
        self.m(l + if a { rx } else { 0.0 }, t);
        self.l(r - if bb { rx } else { 0.0 }, t);
        if bb {
            self.q(r, t, r, t + ry);
        }
        self.l(r, b - if c { ry } else { 0.0 });
        if c {
            self.q(r, b, r - rx, b);
        }
        self.l(l + if d { rx } else { 0.0 }, b);
        if d {
            self.q(l, b, l, b - ry);
        }
        self.l(l, t + if a { ry } else { 0.0 });
        if a {
            self.q(l, t, l + rx, t);
        }
        self.z();
    }
}

fn rot(p: (f32, f32), turns: i32) -> (f32, f32) {
    let (mut x, mut y) = (p.0 - 0.5, p.1 - 0.5);
    for _ in 0..turns.rem_euclid(4) {
        let t = x;
        x = -y;
        y = t;
    }
    (x + 0.5, y + 0.5)
}

/// Regelmäßiges Vieleck, in den Kasten eingepasst.
fn ngon(b: &mut B, n: usize) {
    let pts: Vec<(f32, f32)> = (0..n).map(|i| {
        let a = TAU * i as f32 / n as f32 - PI / 2.0;
        (a.cos(), a.sin())
    }).collect();
    b.pg(&fit(&pts));
}

/// Stern mit `n` Zacken; `ratio` = Innenradius / Außenradius.
fn star(b: &mut B, n: usize, ratio: f32) {
    let ratio = ratio.clamp(0.05, 0.98);
    let pts: Vec<(f32, f32)> = (0..n * 2).map(|i| {
        let a = PI * i as f32 / n as f32 - PI / 2.0;
        let r = if i % 2 == 0 { 1.0 } else { ratio };
        (a.cos() * r, a.sin() * r)
    }).collect();
    b.pg(&fit(&pts));
}

/// Skaliert Punkte auf den Kasten 0..1.
fn fit(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in pts {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let (sx, sy) = (1.0 / (x1 - x0).max(1e-6), 1.0 / (y1 - y0).max(1e-6));
    pts.iter().map(|(x, y)| ((x - x0) * sx, (y - y0) * sy)).collect()
}

/// Zahnrad mit `n` Zähnen.
fn gear(b: &mut B, n: usize) {
    let mut pts = Vec::new();
    for i in 0..n {
        let a0 = TAU * i as f32 / n as f32 - PI / 2.0;
        let step = TAU / n as f32;
        for (da, r) in [(-0.30, 0.37), (-0.18, 0.5), (0.18, 0.5), (0.30, 0.37)] {
            let a = a0 + da * step * 1.6;
            pts.push((0.5 + a.cos() * r, 0.5 + a.sin() * r));
        }
    }
    b.pg(&pts);
    b.oval(0.34, 0.34, 0.66, 0.66, true);
}

/// Pfeilarm nach oben (Mitte 0.5/0.5), `turns` Vierteldrehungen im Uhrzeigersinn.
fn arm(sw: f32, hw: f32, hl: f32, turns: i32) -> Vec<(f32, f32)> {
    [(0.5 - sw, 0.5 - sw), (0.5 - sw, hl), (0.5 - hw, hl), (0.5, 0.0), (0.5 + hw, hl), (0.5 + sw, hl), (0.5 + sw, 0.5 - sw)].iter().map(|p| rot(*p, turns)).collect()
}

/// Wellenband (Dokument, Lochstreifen, Welle).
fn wavy(b: &mut B, top: f32, bottom: f32, amp: f32, waves: usize) {
    b.m(0.0, top);
    let n = waves.max(1);
    for i in 0..n {
        let (x0, x1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let dx = x1 - x0;
        b.c(x0 + dx * 0.25, top - amp, x0 + dx * 0.75, top + amp, x1, top);
    }
    b.l(1.0, bottom);
    for i in (0..n).rev() {
        let (x0, x1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let dx = x1 - x0;
        b.c(x1 - dx * 0.25, bottom + amp, x1 - dx * 0.75, bottom - amp, x0, bottom);
    }
    b.z();
}

fn callout_base(b: &mut B, a: f32, round: bool) {
    let tip = a.clamp(0.0, 1.0);
    let b0 = (tip * 0.5 + 0.1).clamp(0.1, 0.7);
    let b1 = b0 + 0.2;
    let (rx, ry) = if round { b.s(0.16) } else { (0.0, 0.0) };
    let (l, t, r, bt) = (0.0, 0.0, 1.0, 0.75);
    b.m(l + rx, t);
    b.l(r - rx, t);
    if round {
        b.q(r, t, r, t + ry);
    }
    b.l(r, bt - ry);
    if round {
        b.q(r, bt, r - rx, bt);
    }
    b.l(b1, bt);
    b.l(tip, 1.0);
    b.l(b0, bt);
    b.l(l + rx, bt);
    if round {
        b.q(l, bt, l, bt - ry);
    }
    b.l(l, t + ry);
    if round {
        b.q(l, t, l + rx, t);
    }
    b.z();
}

/// Eine Form.
pub struct Def {
    /// Kennung (gespeichert).
    pub id: &'static str,
    pub label: &'static str,
    pub cat: Cat,
    /// OOXML-`prstGeom`-Name; leer = ohne Entsprechung.
    pub ooxml: &'static str,
    /// Standardwert des Ziehpunkts (0..1).
    pub a0: f32,
    pub handle: Handle,
    /// Offener Pfad (nur Linie, keine Füllung).
    pub open: bool,
    pub build: fn(&mut B, f32),
}

macro_rules! defs {
    ($( $id:literal, $label:literal, $cat:ident, $ooxml:literal, $a0:expr, $h:ident, $open:expr, $f:expr; )*) => {
        /// Alle weiteren Formen.
        pub const DEFS: &[Def] = &[ $( Def { id: $id, label: $label, cat: Cat::$cat, ooxml: $ooxml, a0: $a0, handle: Handle::$h, open: $open, build: $f }, )* ];
    };
}

defs! {
    // ---- Grundformen
    "parallelogram", "Parallelogramm", Basic, "parallelogram", 0.5, TopX, false, |b: &mut B, a: f32| { let k = a * 0.5; b.pg(&[(k, 0.0), (1.0, 0.0), (1.0 - k, 1.0), (0.0, 1.0)]) };
    "trapez", "Trapez", Basic, "trapezoid", 0.5, TopX, false, |b: &mut B, a: f32| { let k = a * 0.5; b.pg(&[(k, 0.0), (1.0 - k, 0.0), (1.0, 1.0), (0.0, 1.0)]) };
    "achteck", "Achteck", Basic, "octagon", 0.58, TopX, false, |b: &mut B, a: f32| { let k = a * 0.5; b.pg(&[(k, 0.0), (1.0 - k, 0.0), (1.0, k), (1.0, 1.0 - k), (1.0 - k, 1.0), (k, 1.0), (0.0, 1.0 - k), (0.0, k)]) };
    "kreisbogen", "Kreisbogen", Basic, "arc", 0.75, None, true, |b: &mut B, a: f32| { b.arc(0.0, 0.0, 1.0, 1.0, -90.0, a.clamp(0.02, 1.0) * 360.0) };
    "ring", "Ring", Basic, "donut", 0.5, TopX, false, |b: &mut B, a: f32| { let k = (a * 0.5).clamp(0.02, 0.48); b.oval(0.0, 0.0, 1.0, 1.0, false); b.oval(k, k, 1.0 - k, 1.0 - k, true) };
    "wuerfel", "Würfel", Basic, "cube", 0.5, None, false, |b: &mut B, a: f32| { let k = (a * 0.5).clamp(0.05, 0.6); b.pg(&[(0.0, k), (1.0 - k, k), (1.0 - k, 1.0), (0.0, 1.0)]); b.pg(&[(0.0, k), (k, 0.0), (1.0, 0.0), (1.0 - k, k)]); b.pg(&[(1.0 - k, k), (1.0, 0.0), (1.0, 1.0 - k), (1.0 - k, 1.0)]) };
    "zylinder", "Zylinder", Basic, "can", 0.5, None, false, |b: &mut B, a: f32| { let e = (a * 0.5).clamp(0.05, 0.6); b.m(0.0, e / 2.0); b.l(0.0, 1.0 - e / 2.0); b.arc(0.0, 1.0 - e, 1.0, 1.0, 180.0, -180.0); b.l(1.0, e / 2.0); b.arc(0.0, 0.0, 1.0, e, 0.0, -180.0); b.z(); b.oval(0.0, 0.0, 1.0, e, false) };
    "rahmen", "Rahmen", Basic, "frame", 0.5, TopX, false, |b: &mut B, a: f32| { let (sx, sy) = b.s((a * 0.5).clamp(0.02, 0.45)); b.rect(0.0, 0.0, 1.0, 1.0, false); b.rect(sx, sy, 1.0 - sx, 1.0 - sy, true) };
    "blockbogen", "Blockbogen", Basic, "blockArc", 0.4, TopX, false, |b: &mut B, a: f32| { let (sx, sy) = (a * 0.5, a); let (sx, sy) = (sx.clamp(0.02, 0.48), sy.clamp(0.04, 0.9)); b.arc(0.0, 0.0, 1.0, 2.0, 180.0, 180.0); b.arc(sx, sy, 1.0 - sx, 2.0 - sy, 0.0, -180.0); b.z() };
    "rechtwinkliges-dreieck", "Rechtwinkliges Dreieck", Basic, "rtTriangle", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    "siebeneck", "Siebeneck", Basic, "heptagon", 0.0, None, false, |b: &mut B, _a: f32| ngon(b, 7);
    "zehneck", "Zehneck", Basic, "decagon", 0.0, None, false, |b: &mut B, _a: f32| ngon(b, 10);
    "zwoelfeck", "Zwölfeck", Basic, "dodecagon", 0.0, None, false, |b: &mut B, _a: f32| ngon(b, 12);
    "kreissektor", "Kreissektor", Basic, "pie", 0.75, None, false, |b: &mut B, a: f32| { b.m(0.5, 0.5); b.l(1.0, 0.5); b.arc(0.0, 0.0, 1.0, 1.0, 0.0, a.clamp(0.02, 0.99) * 360.0); b.z() };
    "kreissegment", "Kreissegment", Basic, "chord", 0.75, None, false, |b: &mut B, a: f32| { let sw = a.clamp(0.1, 0.95) * std::f32::consts::TAU; let a0 = std::f32::consts::FRAC_PI_2 - sw / 2.0; let pts: Vec<(f32, f32)> = (0..=48).map(|i| { let t = a0 + sw * i as f32 / 48.0; (0.5 + 0.5 * t.cos(), 0.5 + 0.5 * t.sin()) }).collect(); b.pg(&pts) };
    "ecke-abgeschnitten", "Rechteck mit abgeschnittener Ecke", Basic, "snip1Rect", 0.5, TopRight, false, |b: &mut B, a: f32| { let (sx, sy) = b.s(a * 0.5); b.pg(&[(0.0, 0.0), (1.0 - sx, 0.0), (1.0, sy), (1.0, 1.0), (0.0, 1.0)]) };
    "ecken-abgeschnitten", "Rechteck mit zwei abgeschnittenen Ecken", Basic, "snip2SameRect", 0.5, TopX, false, |b: &mut B, a: f32| { let (sx, sy) = b.s(a * 0.5); b.pg(&[(sx, 0.0), (1.0 - sx, 0.0), (1.0, sy), (1.0, 1.0), (0.0, 1.0), (0.0, sy)]) };
    "ecke-rund", "Rechteck mit einer runden Ecke", Basic, "round1Rect", 0.5, TopRight, false, |b: &mut B, a: f32| { let (rx, ry) = b.s(a * 0.5); b.rrect(0.0, 0.0, 1.0, 1.0, rx, ry, [false, true, false, false]) };
    "ecken-rund", "Rechteck mit zwei runden Ecken", Basic, "round2SameRect", 0.5, TopX, false, |b: &mut B, a: f32| { let (rx, ry) = b.s(a * 0.5); b.rrect(0.0, 0.0, 1.0, 1.0, rx, ry, [true, true, false, false]) };
    "abgeschraegt", "Abgeschrägtes Rechteck", Basic, "bevel", 0.5, TopX, false, |b: &mut B, a: f32| { let (sx, sy) = b.s((a * 0.5).clamp(0.03, 0.45)); b.rect(0.0, 0.0, 1.0, 1.0, false); b.rect(sx, sy, 1.0 - sx, 1.0 - sy, true); b.pl(&[(0.0, 0.0), (sx, sy)]); b.pl(&[(1.0, 0.0), (1.0 - sx, sy)]); b.pl(&[(1.0, 1.0), (1.0 - sx, 1.0 - sy)]); b.pl(&[(0.0, 1.0), (sx, 1.0 - sy)]) };
    "tropfen", "Tropfen", Basic, "teardrop", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.5, 0.0); b.l(1.0, 0.0); b.l(1.0, 0.5); b.arc(0.0, 0.0, 1.0, 1.0, 0.0, 270.0); b.z() };
    "plakette", "Plakette", Basic, "plaque", 0.4, TopX, false, |b: &mut B, a: f32| { let (kx, ky) = b.s(a * 0.5); b.m(kx, 0.0); b.l(1.0 - kx, 0.0); b.q(1.0 - kx, ky, 1.0, ky); b.l(1.0, 1.0 - ky); b.q(1.0 - kx, 1.0 - ky, 1.0 - kx, 1.0); b.l(kx, 1.0); b.q(kx, 1.0 - ky, 0.0, 1.0 - ky); b.l(0.0, ky); b.q(kx, ky, kx, 0.0); b.z() };
    "winkel", "Winkel", Basic, "corner", 0.5, TopX, false, |b: &mut B, a: f32| { let k = (a * 0.5).clamp(0.05, 0.9); b.pg(&[(0.0, 0.0), (k, 0.0), (k, 1.0 - k), (1.0, 1.0 - k), (1.0, 1.0), (0.0, 1.0)]) };
    // ---- Symbolformen
    "smiley", "Smiley", Symbol, "smileyFace", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.0, 0.0, 1.0, 1.0, false); b.oval(0.27, 0.3, 0.4, 0.46, true); b.oval(0.6, 0.3, 0.73, 0.46, true); b.m(0.22, 0.62); b.arc(0.22, 0.3, 0.78, 0.82, 160.0, -140.0); b.arc(0.22, 0.24, 0.78, 0.76, 20.0, 140.0); b.z() };
    "sonne", "Sonne", Symbol, "sun", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.25, 0.25, 0.75, 0.75, false); for i in 0..8 { let a = TAU * i as f32 / 8.0; let p = |r: f32, da: f32| (0.5 + (a + da).cos() * r, 0.5 + (a + da).sin() * r); b.pg(&[p(0.34, -0.2), p(0.5, 0.0), p(0.34, 0.2)]); } };
    "mond", "Mond", Symbol, "moon", 0.5, None, false, |b: &mut B, a: f32| { let rx = (1.0 - a).clamp(0.1, 1.0); b.arc(0.0, 0.0, 2.0, 1.0, 270.0, -180.0); b.arc(1.0 - rx, 0.0, 1.0 + rx, 1.0, 90.0, 180.0); b.z() };
    "blitz", "Blitz", Symbol, "lightningBolt", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.38, 0.0), (0.1, 0.55), (0.4, 0.5), (0.25, 1.0), (0.9, 0.4), (0.55, 0.45), (0.85, 0.0)]);
    "verbot", "Verbotszeichen", Symbol, "noSmoking", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.0, 0.0, 1.0, 1.0, false); b.oval(0.12, 0.12, 0.88, 0.88, true); let (d, w) = (0.46f32, 0.07f32); let p = |s: f32, o: f32| (0.5 + (s + o) * 0.7071, 0.5 + (s - o) * 0.7071); b.pg(&[p(-d, -w), p(d, -w), p(d, w), p(-d, w)]) };
    "puzzle", "Puzzleteil", Symbol, "", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.0, 0.2, 0.8, 1.0, false); b.oval(0.28, 0.0, 0.52, 0.26, false); b.oval(0.7, 0.45, 1.0, 0.75, false); b.oval(0.08, 0.5, 0.26, 0.72, true) };
    "achtelnote", "Achtelnote", Symbol, "", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.08, 0.68, 0.46, 1.0, false); b.pg(&[(0.4, 0.06), (0.47, 0.06), (0.47, 0.86), (0.4, 0.86)]); b.m(0.47, 0.06); b.c(0.7, 0.2, 0.9, 0.38, 0.8, 0.62); b.c(0.78, 0.42, 0.62, 0.34, 0.47, 0.32); b.z() };
    "eselsohr", "Eselsohr", Symbol, "foldedCorner", 0.3, None, false, |b: &mut B, a: f32| { let (kx, ky) = b.s((a * 0.7).clamp(0.05, 0.6)); b.pg(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0 - ky), (1.0 - kx, 1.0), (0.0, 1.0)]); b.pg(&[(1.0 - kx, 1.0), (1.0 - kx, 1.0 - ky), (1.0, 1.0 - ky)]) };
    "zahnrad6", "Zahnrad (6 Zähne)", Symbol, "gear6", 0.0, None, false, |b: &mut B, _a: f32| gear(b, 6);
    "zahnrad9", "Zahnrad (9 Zähne)", Symbol, "gear9", 0.0, None, false, |b: &mut B, _a: f32| gear(b, 9);
    "minus", "Minuszeichen", Symbol, "mathMinus", 0.0, None, false, |b: &mut B, _a: f32| b.rect(0.05, 0.37, 0.95, 0.63, false);
    "mal", "Malzeichen", Symbol, "mathMultiply", 0.0, None, false, |b: &mut B, _a: f32| { let t = 0.14; let pts = [(-t, -0.5), (t, -0.5), (t, -t), (0.5, -t), (0.5, t), (t, t), (t, 0.5), (-t, 0.5), (-t, t), (-0.5, t), (-0.5, -t), (-t, -t)]; let r: Vec<(f32, f32)> = pts.iter().map(|(x, y)| { let c = 0.7071f32; ((x * c - y * c), (x * c + y * c)) }).collect(); b.pg(&fit(&r)) };
    "gleich", "Gleichheitszeichen", Symbol, "mathEqual", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.05, 0.22, 0.95, 0.44, false); b.rect(0.05, 0.56, 0.95, 0.78, false) };
    "geteilt", "Divisionszeichen", Symbol, "mathDivide", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.05, 0.4, 0.95, 0.6, false); b.oval(0.38, 0.05, 0.62, 0.29, false); b.oval(0.38, 0.71, 0.62, 0.95, false) };
    "ungleich", "Ungleichheitszeichen", Symbol, "mathNotEqual", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.05, 0.25, 0.95, 0.43, false); b.rect(0.05, 0.57, 0.95, 0.75, false); b.pg(&[(0.62, 0.0), (0.76, 0.06), (0.38, 1.0), (0.24, 0.94)]) };
    // ---- Blockpfeile
    "knickpfeil", "Knickpfeil", Arrow, "bentArrow", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 1.0), (0.0, 0.2), (0.7, 0.2), (0.7, 0.0), (1.0, 0.32), (0.7, 0.64), (0.7, 0.44), (0.24, 0.44), (0.24, 1.0)]);
    "u-pfeil", "U-Pfeil", Arrow, "uturnArrow", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.0, 1.0); b.l(0.0, 0.3); b.q(0.0, 0.0, 0.3, 0.0); b.l(0.5, 0.0); b.q(0.8, 0.0, 0.8, 0.3); b.l(0.8, 0.6); b.l(0.95, 0.6); b.l(0.7, 1.0); b.l(0.45, 0.6); b.l(0.6, 0.6); b.l(0.6, 0.3); b.q(0.6, 0.2, 0.5, 0.2); b.l(0.3, 0.2); b.q(0.2, 0.2, 0.2, 0.3); b.l(0.2, 1.0); b.z() };
    "kreispfeil", "Kreispfeil", Arrow, "circularArrow", 0.0, None, false, |b: &mut B, _a: f32| { let e = 20.0f32.to_radians(); let at = |r: f32, a: f32| (0.5 + a.cos() * r, 0.5 + a.sin() * r); b.arc(0.08, 0.08, 0.92, 0.92, 180.0, 200.0); let (x, y) = at(0.5, e); b.l(x, y); let (x, y) = at(0.33, e + 0.75); b.l(x, y); let (x, y) = at(0.16, e); b.l(x, y); let (x, y) = at(0.26, e); b.l(x, y); b.arc(0.24, 0.24, 0.76, 0.76, 20.0, -200.0); b.z() };
    "vierwegepfeil", "Vierwegepfeil", Arrow, "quadArrow", 0.0, None, false, |b: &mut B, _a: f32| { let mut p = Vec::new(); for t in 0..4 { p.extend(arm(0.08, 0.17, 0.22, t)); } b.pg(&p) };
    "dreiwegepfeil", "Dreiwegepfeil", Arrow, "leftRightUpArrow", 0.0, None, false, |b: &mut B, _a: f32| { let mut p = Vec::new(); for t in [0, 1, 3] { p.extend(arm(0.08, 0.17, 0.22, t)); } b.pg(&p) };
    "winkelpfeil", "Winkelpfeil", Arrow, "leftUpArrow", 0.0, None, false, |b: &mut B, _a: f32| { let mut p = Vec::new(); for t in [3, 0] { p.extend(arm(0.08, 0.17, 0.22, t)); } p.push((0.58, 0.58)); b.pg(&p) };
    "chevron", "Chevron", Arrow, "chevron", 0.5, TopRight, false, |b: &mut B, a: f32| { let k = a * 0.5; b.pg(&[(0.0, 0.0), (1.0 - k, 0.0), (1.0, 0.5), (1.0 - k, 1.0), (0.0, 1.0), (k, 0.5)]) };
    "fuenfeckpfeil", "Fünfeckpfeil", Arrow, "homePlate", 0.5, TopRight, false, |b: &mut B, a: f32| { let k = a * 0.5; b.pg(&[(0.0, 0.0), (1.0 - k, 0.0), (1.0, 0.5), (1.0 - k, 1.0), (0.0, 1.0)]) };
    "pfeil-eingekerbt", "Pfeil mit Einkerbung", Arrow, "notchedRightArrow", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.2), (0.7, 0.2), (0.7, 0.0), (1.0, 0.5), (0.7, 1.0), (0.7, 0.8), (0.0, 0.8), (0.15, 0.5)]);
    "pfeil-gestreift", "Gestreifter Pfeil", Arrow, "stripedRightArrow", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.0, 0.2, 0.06, 0.8, false); b.rect(0.1, 0.2, 0.2, 0.8, false); b.pg(&[(0.26, 0.2), (0.7, 0.2), (0.7, 0.0), (1.0, 0.5), (0.7, 1.0), (0.7, 0.8), (0.26, 0.8)]) };
    "knickpfeil-hoch", "Nach oben geknickter Pfeil", Arrow, "bentUpArrow", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.58), (0.62, 0.58), (0.62, 0.3), (0.45, 0.3), (0.72, 0.0), (1.0, 0.3), (0.82, 0.3), (0.82, 0.84), (0.0, 0.84)]);
    "doppelpfeil-senkrecht", "Doppelpfeil senkrecht", Arrow, "upDownArrow", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.5, 0.0), (1.0, 0.3), (0.7, 0.3), (0.7, 0.7), (1.0, 0.7), (0.5, 1.0), (0.0, 0.7), (0.3, 0.7), (0.3, 0.3), (0.0, 0.3)]);
    // ---- Sterne und Banner
    "stern4", "4-Zackstern", Star, "star4", 0.35, None, false, |b: &mut B, a: f32| star(b, 4, a);
    "stern6", "6-Zackstern", Star, "star6", 0.55, None, false, |b: &mut B, a: f32| star(b, 6, a);
    "stern8", "8-Zackstern", Star, "star8", 0.7, None, false, |b: &mut B, a: f32| star(b, 8, a);
    "stern12", "12-Zackstern", Star, "star12", 0.78, None, false, |b: &mut B, a: f32| star(b, 12, a);
    "stern16", "16-Zackstern", Star, "star16", 0.85, None, false, |b: &mut B, a: f32| star(b, 16, a);
    "stern24", "24-Zackstern", Star, "star24", 0.9, None, false, |b: &mut B, a: f32| star(b, 24, a);
    "siegel", "Siegel", Star, "star32", 0.93, None, false, |b: &mut B, a: f32| { star(b, 32, a); b.oval(0.2, 0.2, 0.8, 0.8, true) };
    "explosion1", "Explosion 1", Star, "irregularSeal1", 0.0, None, false, |b: &mut B, _a: f32| { let r = [1.0, 0.55, 0.9, 0.45, 1.0, 0.6, 0.85, 0.5, 0.95, 0.55, 0.8, 0.45, 1.0, 0.6, 0.9, 0.5, 0.85, 0.55, 1.0, 0.45, 0.9, 0.6, 0.8, 0.5]; let n = r.len(); let pts: Vec<(f32, f32)> = (0..n).map(|i| { let a = TAU * i as f32 / n as f32 - PI / 2.0; (a.cos() * r[i], a.sin() * r[i]) }).collect(); b.pg(&fit(&pts)) };
    "explosion2", "Explosion 2", Star, "irregularSeal2", 0.0, None, false, |b: &mut B, _a: f32| { let r = [1.0, 0.4, 0.8, 0.5, 0.95, 0.35, 0.85, 0.45, 1.0, 0.5, 0.8, 0.4, 0.95, 0.5, 0.85, 0.35]; let n = r.len(); let pts: Vec<(f32, f32)> = (0..n).map(|i| { let a = TAU * i as f32 / n as f32 - PI / 2.0 + 0.2; (a.cos() * r[i], a.sin() * r[i]) }).collect(); b.pg(&fit(&pts)) };
    "band", "Band", Star, "ribbon2", 0.0, None, false, |b: &mut B, _a: f32| { b.pg(&[(0.14, 0.15), (0.86, 0.15), (0.86, 0.75), (0.14, 0.75)]); b.pg(&[(0.0, 0.3), (0.14, 0.3), (0.14, 0.95), (0.0, 0.95), (0.06, 0.62)]); b.pg(&[(1.0, 0.3), (0.86, 0.3), (0.86, 0.95), (1.0, 0.95), (0.94, 0.62)]) };
    "band-oben", "Band nach oben", Star, "ribbon", 0.0, None, false, |b: &mut B, _a: f32| { b.pg(&[(0.14, 0.25), (0.86, 0.25), (0.86, 0.85), (0.14, 0.85)]); b.pg(&[(0.0, 0.05), (0.14, 0.05), (0.14, 0.7), (0.0, 0.7), (0.06, 0.38)]); b.pg(&[(1.0, 0.05), (0.86, 0.05), (0.86, 0.7), (1.0, 0.7), (0.94, 0.38)]) };
    "schriftrolle-senkrecht", "Schriftrolle senkrecht", Star, "verticalScroll", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.1, 0.08, 0.9, 0.92, false); b.oval(0.0, 0.0, 1.0, 0.16, false); b.oval(0.0, 0.84, 1.0, 1.0, false) };
    "schriftrolle-waagerecht", "Schriftrolle waagerecht", Star, "horizontalScroll", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.08, 0.1, 0.92, 0.9, false); b.oval(0.0, 0.0, 0.16, 1.0, false); b.oval(0.84, 0.0, 1.0, 1.0, false) };
    "welle", "Welle", Star, "wave", 0.0, None, false, |b: &mut B, _a: f32| wavy(b, 0.2, 0.8, 0.2, 1);
    "doppelwelle", "Doppelwelle", Star, "doubleWave", 0.0, None, false, |b: &mut B, _a: f32| wavy(b, 0.2, 0.8, 0.2, 2);
    // ---- Legenden
    "legende-rechteck", "Rechteckige Legende", Callout, "wedgeRectCallout", 0.2, BottomX, false, |b: &mut B, a: f32| callout_base(b, a, false);
    "legende-rund", "Abgerundete rechteckige Legende", Callout, "wedgeRoundRectCallout", 0.2, BottomX, false, |b: &mut B, a: f32| callout_base(b, a, true);
    "legende-oval", "Ovale Legende", Callout, "wedgeEllipseCallout", 0.2, BottomX, false, |b: &mut B, a: f32| { let (cx, cy, rx, ry) = (0.5f32, 0.39f32, 0.5f32, 0.39f32); let pt = |d: f32| { let r = d.to_radians(); (cx + r.cos() * rx, cy + r.sin() * ry) }; let mut pts: Vec<(f32, f32)> = (0..=48).map(|i| pt(140.0 + 330.0 * i as f32 / 48.0)).collect(); pts.push((a.clamp(0.0, 1.0), 1.0)); b.pg(&pts) };
    "legende-wolke", "Wolkenlegende", Callout, "cloudCallout", 0.2, BottomX, false, |b: &mut B, a: f32| { let tip = a.clamp(0.05, 0.95); let n = 8usize; let (cx, cy, rx, ry) = (0.5f32, 0.36f32, 0.36f32, 0.24f32); let at = |i: usize, k: f32| { let t = TAU * i as f32 / n as f32; (cx + t.cos() * rx * k, cy + t.sin() * ry * k) }; let (x, y) = at(0, 1.0); b.m(x, y); for i in 0..n { let t = TAU * (i as f32 + 0.5) / n as f32; let (qx, qy) = (cx + t.cos() * rx * 1.35, cy + t.sin() * ry * 1.35); let (x, y) = at(i + 1, 1.0); b.q(qx, qy, x, y); } b.z(); b.oval(tip * 0.5 + 0.12, 0.76, tip * 0.5 + 0.24, 0.87, false); b.oval(tip - 0.04, 0.9, tip + 0.04, 1.0, false) };
    "legende-linie", "Linienlegende", Callout, "borderCallout1", 0.1, BottomX, false, |b: &mut B, a: f32| { b.rect(0.0, 0.0, 1.0, 0.7, false); b.pl(&[(0.2, 0.7), (a.clamp(0.0, 1.0), 1.0)]) };
    "legende-knicklinie", "Knicklinien-Legende", Callout, "borderCallout2", 0.1, BottomX, false, |b: &mut B, a: f32| { b.rect(0.0, 0.0, 1.0, 0.7, false); b.pl(&[(0.2, 0.7), (0.2, 0.85), (a.clamp(0.0, 1.0), 1.0)]) };
    // ---- Flussdiagramm
    "fluss-prozess", "Prozess", Flow, "flowChartProcess", 0.0, None, false, |b: &mut B, _a: f32| b.rect(0.0, 0.0, 1.0, 1.0, false);
    "fluss-alternativprozess", "Alternativprozess", Flow, "flowChartAlternateProcess", 0.0, None, false, |b: &mut B, _a: f32| { let (rx, ry) = b.s(0.17); b.rrect(0.0, 0.0, 1.0, 1.0, rx, ry, [true; 4]) };
    "fluss-entscheidung", "Entscheidung", Flow, "flowChartDecision", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]);
    "fluss-daten", "Daten", Flow, "flowChartInputOutput", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.2, 0.0), (1.0, 0.0), (0.8, 1.0), (0.0, 1.0)]);
    "fluss-vordefiniert", "Vordefinierter Prozess", Flow, "flowChartPredefinedProcess", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.0, 0.0, 1.0, 1.0, false); b.pl(&[(0.1, 0.0), (0.1, 1.0)]); b.pl(&[(0.9, 0.0), (0.9, 1.0)]) };
    "fluss-speicher-intern", "Interner Speicher", Flow, "flowChartInternalStorage", 0.0, None, false, |b: &mut B, _a: f32| { b.rect(0.0, 0.0, 1.0, 1.0, false); b.pl(&[(0.12, 0.0), (0.12, 1.0)]); b.pl(&[(0.0, 0.14), (1.0, 0.14)]) };
    "fluss-dokument", "Dokument", Flow, "flowChartDocument", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.0, 0.0); b.l(1.0, 0.0); b.l(1.0, 0.85); b.c(0.75, 0.65, 0.5, 1.0, 0.0, 0.85); b.z() };
    "fluss-mehrfachdokument", "Mehrfachdokument", Flow, "flowChartMultidocument", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.0, 0.2); b.l(0.8, 0.2); b.l(0.8, 0.88); b.c(0.6, 0.76, 0.4, 1.0, 0.0, 0.88); b.z(); b.pl(&[(0.1, 0.2), (0.1, 0.1), (0.9, 0.1), (0.9, 0.78), (0.8, 0.78)]); b.pl(&[(0.2, 0.1), (0.2, 0.0), (1.0, 0.0), (1.0, 0.68), (0.9, 0.68)]) };
    "fluss-grenzstelle", "Grenzstelle", Flow, "flowChartTerminator", 0.0, None, false, |b: &mut B, _a: f32| { let (rx, ry) = b.s(0.5); b.rrect(0.0, 0.0, 1.0, 1.0, rx, ry, [true; 4]) };
    "fluss-vorbereitung", "Vorbereitung", Flow, "flowChartPreparation", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.2, 0.0), (0.8, 0.0), (1.0, 0.5), (0.8, 1.0), (0.2, 1.0), (0.0, 0.5)]);
    "fluss-manuelle-eingabe", "Manuelle Eingabe", Flow, "flowChartManualInput", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.2), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    "fluss-manuelle-verarbeitung", "Manuelle Verarbeitung", Flow, "flowChartManualOperation", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.0), (1.0, 0.0), (0.8, 1.0), (0.2, 1.0)]);
    "fluss-verbindungsstelle", "Verbindungsstelle", Flow, "flowChartConnector", 0.0, None, false, |b: &mut B, _a: f32| b.oval(0.0, 0.0, 1.0, 1.0, false);
    "fluss-seitenverbinder", "Verbinder zu anderer Seite", Flow, "flowChartOffpageConnector", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.0), (1.0, 0.0), (1.0, 0.8), (0.5, 1.0), (0.0, 0.8)]);
    "fluss-karte", "Karte", Flow, "flowChartPunchedCard", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.2, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.2)]);
    "fluss-lochstreifen", "Lochstreifen", Flow, "flowChartPunchedTape", 0.0, None, false, |b: &mut B, _a: f32| wavy(b, 0.2, 0.8, 0.2, 1);
    "fluss-summierung", "Summierungsstelle", Flow, "flowChartSummingJunction", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.0, 0.0, 1.0, 1.0, false); b.pl(&[(0.146, 0.146), (0.854, 0.854)]); b.pl(&[(0.854, 0.146), (0.146, 0.854)]) };
    "fluss-oder", "Oder", Flow, "flowChartOr", 0.0, None, false, |b: &mut B, _a: f32| { b.oval(0.0, 0.0, 1.0, 1.0, false); b.pl(&[(0.5, 0.0), (0.5, 1.0)]); b.pl(&[(0.0, 0.5), (1.0, 0.5)]) };
    "fluss-zusammenfuehren", "Zusammenführen", Flow, "flowChartMerge", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)]);
    "fluss-sortieren", "Sortieren", Flow, "flowChartSort", 0.0, None, false, |b: &mut B, _a: f32| { b.pg(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]); b.pl(&[(0.0, 0.5), (1.0, 0.5)]) };
    "fluss-extrahieren", "Extrahieren", Flow, "flowChartExtract", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    "fluss-mischen", "Sortieren (Sanduhr)", Flow, "flowChartCollate", 0.0, None, false, |b: &mut B, _a: f32| b.pg(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
    "fluss-speicher", "Speicher", Flow, "flowChartOnlineStorage", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.17, 0.0); b.l(1.0, 0.0); b.c(0.85, 0.25, 0.85, 0.75, 1.0, 1.0); b.l(0.17, 1.0); b.c(0.02, 0.75, 0.02, 0.25, 0.17, 0.0); b.z() };
    "fluss-verzoegerung", "Verzögerung", Flow, "flowChartDelay", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.0, 0.0); b.l(0.5, 0.0); b.arc(0.0, 0.0, 1.0, 1.0, 270.0, 180.0); b.l(0.0, 1.0); b.z() };
    "fluss-magnetband", "Magnetband", Flow, "flowChartMagneticTape", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.5, 1.0); b.arc(0.0, 0.0, 1.0, 1.0, 90.0, 270.0); b.l(1.0, 1.0); b.z() };
    "fluss-magnetplatte", "Magnetplatte", Flow, "flowChartMagneticDisk", 0.5, None, false, |b: &mut B, a: f32| { let e = (a * 0.5).clamp(0.05, 0.6); b.m(0.0, e / 2.0); b.l(0.0, 1.0 - e / 2.0); b.arc(0.0, 1.0 - e, 1.0, 1.0, 180.0, -180.0); b.l(1.0, e / 2.0); b.arc(0.0, 0.0, 1.0, e, 0.0, -180.0); b.z(); b.oval(0.0, 0.0, 1.0, e, false) };
    "fluss-direktzugriff", "Direktzugriffsspeicher", Flow, "flowChartMagneticDrum", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.15, 0.0); b.l(0.85, 0.0); b.arc(0.7, 0.0, 1.0, 1.0, 270.0, 180.0); b.l(0.15, 1.0); b.arc(0.0, 0.0, 0.3, 1.0, 90.0, 180.0); b.z(); b.m(0.85, 0.0); b.arc(0.7, 0.0, 1.0, 1.0, 270.0, -180.0) };
    "fluss-bildschirm", "Bildschirm", Flow, "flowChartDisplay", 0.0, None, false, |b: &mut B, _a: f32| { b.m(0.0, 0.5); b.l(0.17, 0.0); b.l(0.8, 0.0); b.arc(0.6, 0.0, 1.0, 1.0, 270.0, 180.0); b.l(0.17, 1.0); b.z() };
}

/// Eine der weiteren Formen (Index in [`DEFS`]); gespeichert als Kennung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StdShape(pub u8);

impl StdShape {
    pub fn def(self) -> &'static Def {
        &DEFS[(self.0 as usize).min(DEFS.len() - 1)]
    }
    pub fn by_id(id: &str) -> Option<StdShape> {
        DEFS.iter().position(|d| d.id == id).map(|i| StdShape(i as u8))
    }
    /// Form zu einem OOXML-Namen (`prstGeom`).
    pub fn by_ooxml(name: &str) -> Option<StdShape> {
        if name.is_empty() {
            return None;
        }
        DEFS.iter().position(|d| d.ooxml == name).map(|i| StdShape(i as u8))
    }
    pub fn all() -> impl Iterator<Item = StdShape> {
        (0..DEFS.len()).map(|i| StdShape(i as u8))
    }
    pub fn in_cat(cat: Cat) -> impl Iterator<Item = StdShape> {
        StdShape::all().filter(move |s| s.def().cat == cat)
    }
}

impl Serialize for StdShape {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.def().id)
    }
}

impl<'de> Deserialize<'de> for StdShape {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(StdShape::by_id(&s).unwrap_or_default())
    }
}

/// Umriss einer Form; `adj` = Ziehpunkt (None = Standard).
pub fn std_path(s: StdShape, w: f32, h: f32, adj: Option<f32>) -> Option<Path> {
    let d = s.def();
    let a = adj.filter(|v| v.is_finite()).unwrap_or(d.a0).clamp(0.0, 1.0);
    let mut b = B { pb: PathBuilder::new(), w, h };
    (d.build)(&mut b, a);
    b.pb.finish()
}

/// Lage des Ziehpunkts im Kasten 0..1 (None = kein Ziehpunkt).
pub fn handle_pos(s: StdShape, adj: Option<f32>) -> Option<(f32, f32)> {
    let d = s.def();
    let a = adj.filter(|v| v.is_finite()).unwrap_or(d.a0).clamp(0.0, 1.0);
    match d.handle {
        Handle::None => None,
        Handle::TopX => Some((a * 0.5, 0.0)),
        Handle::TopRight => Some((1.0 - a * 0.5, 0.0)),
        Handle::BottomX => Some((a, 1.0)),
    }
}

/// Neuer Wert des Ziehpunkts, wenn er an Stelle (x, y) (Anteile des Kastens) gezogen wird.
pub fn handle_value(s: StdShape, x: f32, _y: f32) -> Option<f32> {
    let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    match s.def().handle {
        Handle::None => None,
        Handle::TopX => Some((x * 2.0).clamp(0.0, 1.0)),
        Handle::TopRight => Some(((1.0 - x) * 2.0).clamp(0.0, 1.0)),
        Handle::BottomX => Some(x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mindestens_sechzig_formen_mit_eindeutigen_kennungen() {
        assert!(DEFS.len() >= 60, "{}", DEFS.len());
        assert!(DEFS.len() < 256);
        let mut ids: Vec<&str> = DEFS.iter().map(|d| d.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), DEFS.len(), "Kennungen eindeutig");
        for c in Cat::ALL {
            assert!(StdShape::in_cat(c).count() >= 6, "{c:?}");
        }
    }

    #[test]
    fn jede_form_liefert_einen_pfad_im_kasten() {
        for s in StdShape::all() {
            for (w, h) in [(100.0, 60.0), (10.0, 200.0), (60.0, 60.0), (0.5, 0.5)] {
                for adj in [None, Some(0.0), Some(1.0), Some(f32::NAN)] {
                    let p = std_path(s, w, h, adj).unwrap_or_else(|| panic!("{} {w}x{h} {adj:?}", s.def().id));
                    let b = p.bounds();
                    assert!(b.left() >= -0.02 * w.max(1.0) - 0.05 && b.top() >= -0.02 * h.max(1.0) - 0.05, "{} links/oben {b:?}", s.def().id);
                    assert!(b.right() <= w * 1.02 + 0.05 && b.bottom() <= h * 1.02 + 0.05, "{} rechts/unten {b:?} in {w}x{h}", s.def().id);
                }
            }
        }
    }

    #[test]
    fn formen_fuellen_ihren_kasten_weitgehend() {
        for id in ["parallelogram", "trapez", "achteck", "rahmen", "fluss-prozess", "fluss-entscheidung", "stern8", "ring", "legende-rechteck"] {
            let s = StdShape::by_id(id).unwrap();
            let b = std_path(s, 100.0, 80.0, None).unwrap().bounds();
            assert!(b.width() > 90.0 && b.height() > 55.0, "{id} {b:?}");
        }
    }

    #[test]
    fn kennungen_und_ooxml_rundreise() {
        for s in StdShape::all() {
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<StdShape>(&j).unwrap(), s);
            if !s.def().ooxml.is_empty() {
                assert_eq!(StdShape::by_ooxml(s.def().ooxml).map(|x| x.def().ooxml), Some(s.def().ooxml));
            }
        }
        assert_eq!(StdShape::by_ooxml("flowChartDecision").unwrap().def().label, "Entscheidung");
        assert!(StdShape::by_ooxml("gibtesnicht").is_none() && StdShape::by_ooxml("").is_none());
        // unbekannte Kennung aus neuerer Datei: kein Absturz
        assert!(serde_json::from_str::<StdShape>("\"zukunft\"").is_ok());
    }

    #[test]
    fn ziehpunkt_aendert_die_form() {
        let s = StdShape::by_id("parallelogram").unwrap();
        let a = std_path(s, 100.0, 50.0, Some(0.2)).unwrap().bounds();
        let (x, y) = handle_pos(s, Some(0.5)).unwrap();
        assert!((x - 0.25).abs() < 1e-4 && y == 0.0);
        assert!((handle_value(s, x, y).unwrap() - 0.5).abs() < 1e-4);
        let p1 = std_path(s, 100.0, 50.0, Some(0.2)).unwrap();
        let p2 = std_path(s, 100.0, 50.0, Some(0.9)).unwrap();
        assert_ne!(p1.points(), p2.points());
        assert!(a.width() > 99.0);
        assert!(handle_pos(StdShape::by_id("siebeneck").unwrap(), None).is_none());
        let t = StdShape::by_id("legende-rechteck").unwrap();
        assert!(handle_pos(t, None).unwrap().1 == 1.0);
    }

    #[test]
    fn offene_formen_und_kategorien() {
        assert!(StdShape::by_id("kreisbogen").unwrap().def().open);
        assert_eq!(StdShape::in_cat(Cat::Flow).count(), DEFS.iter().filter(|d| d.cat == Cat::Flow).count());
        assert!(Cat::ALL.iter().all(|c| !c.label().is_empty()));
    }
}
