//! Flächen: einfarbig, Farbverlauf, Bild, Muster, Schraffur – mit Transparenz.
//!
//! [`Fill`] ist der gemeinsame Typ für Absatz-, Seiten-, Bereichs-, Rahmen-, Formen- und Zellenflächen. Die alten
//! Farbfelder (`bg: u32`) bleiben bestehen: ist `Fill::kind == None`, gilt die alte Farbe; sonst überschreibt die
//! Fläche sie ([`Fill::eff`]). Gezeichnet wird als Vektor-Befehle ([`fill_path_ops`], [`fill_rect_ops`]) – damit
//! funktionieren Bildschirm, PDF, SVG und Raster gleich.

use super::io::Images;
use crate::canvas::VOp;
use serde::{Deserialize, Serialize};
use tiny_skia::{Path, PathBuilder, Pixmap, Rect as SkRect, Transform};

/// Art der Fläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FillKind {
    /// Keine erweiterte Fläche (es gilt das alte Farbfeld).
    #[default]
    None,
    Solid,
    Gradient,
    Image,
    Pattern,
    Hatch,
}

/// Form des Farbverlaufs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GradKind {
    #[default]
    Linear,
    Radial,
    Axial,
    Ellipse,
    Square,
}

impl GradKind {
    pub const ALL: [GradKind; 5] = [GradKind::Linear, GradKind::Radial, GradKind::Axial, GradKind::Ellipse, GradKind::Square];
    pub fn label(self) -> &'static str {
        match self {
            GradKind::Linear => "Linear",
            GradKind::Radial => "Radial",
            GradKind::Axial => "Axial",
            GradKind::Ellipse => "Elliptisch",
            GradKind::Square => "Quadratisch",
        }
    }
    /// ODT-Name (`draw:style`).
    pub fn odt(self) -> &'static str {
        match self {
            GradKind::Linear => "linear",
            GradKind::Radial => "radial",
            GradKind::Axial => "axial",
            GradKind::Ellipse => "ellipsoid",
            GradKind::Square => "square",
        }
    }
    pub fn from_odt(s: &str) -> GradKind {
        match s {
            "radial" => GradKind::Radial,
            "axial" => GradKind::Axial,
            "ellipsoid" => GradKind::Ellipse,
            "square" | "rectangular" => GradKind::Square,
            _ => GradKind::Linear,
        }
    }
}

/// Bildfläche: wie das Bild den Bereich füllt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FillImageMode {
    #[default]
    Tile,
    Stretch,
    Center,
}

impl FillImageMode {
    pub const ALL: [FillImageMode; 3] = [FillImageMode::Tile, FillImageMode::Stretch, FillImageMode::Center];
    pub fn label(self) -> &'static str {
        match self {
            FillImageMode::Tile => "Gekachelt",
            FillImageMode::Stretch => "Gestreckt",
            FillImageMode::Center => "Zentriert",
        }
    }
}

/// Schraffur: wie viele Linienscharen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HatchKind {
    #[default]
    Single,
    Double,
    Triple,
}

impl HatchKind {
    pub const ALL: [HatchKind; 3] = [HatchKind::Single, HatchKind::Double, HatchKind::Triple];
    pub fn label(self) -> &'static str {
        match self {
            HatchKind::Single => "Einfach",
            HatchKind::Double => "Doppelt",
            HatchKind::Triple => "Dreifach",
        }
    }
}

/// Eine Fläche.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fill {
    pub kind: FillKind,
    /// Hauptfarbe (einfarbig; Verlauf „von“; Musterpunkte; Schraffurlinien), 0xAARRGGBB.
    pub color: u32,
    /// Zweite Farbe (Verlauf „nach“; Musterhintergrund; Schraffurhintergrund). 0 = durchsichtig.
    pub color2: u32,
    pub grad: GradKind,
    /// Winkel in Grad. Verlauf: 0 = von oben nach unten, 90 = von links nach rechts. Schraffur: Richtung der Linien.
    pub angle: f32,
    /// Rand des Verlaufs in Prozent (Anteil mit reiner Startfarbe).
    pub border: f32,
    /// Mittelpunkt von radialen/elliptischen/quadratischen Verläufen in Prozent der Breite/Höhe.
    pub cx: f32,
    pub cy: f32,
    /// Bilddatei im Bildordner des Dokuments.
    pub image: String,
    pub image_mode: FillImageMode,
    /// 8×8-Pixelmuster, Bit `y * 8 + x` (Bit gesetzt = Vordergrundfarbe).
    pub pattern: u64,
    pub hatch: HatchKind,
    /// Linienabstand der Schraffur in pt.
    pub hatch_gap: f32,
    /// Transparenz in Prozent (0 = deckend). Bei Verlauf der Anfangswert.
    pub transp: u8,
    /// Endwert der Transparenz: gesetzt = Transparenzverlauf mit derselben Geometrie wie der Farbverlauf.
    pub transp_end: Option<u8>,
}

impl Default for Fill {
    fn default() -> Self {
        Fill { kind: FillKind::None, color: 0xFFCCCCCC, color2: 0xFFFFFFFF, grad: GradKind::Linear, angle: 0.0, border: 0.0, cx: 50.0, cy: 50.0, image: String::new(), image_mode: FillImageMode::Tile, pattern: PATTERNS[0].1, hatch: HatchKind::Single, hatch_gap: 6.0, transp: 0, transp_end: None }
    }
}

/// Vorgegebene Muster (Name, 8×8-Bits, Zeile 0 = unterste Bits).
pub const PATTERNS: [(&str, u64); 12] = [
    ("5 %", 0x0000_0800_0000_0008 | 0x0000_0000_0008_0000),
    ("10 %", 0x0000_0044_0000_0011),
    ("25 %", 0x0022_0088_0022_0088),
    ("50 %", 0x55AA_55AA_55AA_55AA),
    ("Waagerecht", 0x0000_0000_FF00_FF00),
    ("Senkrecht", 0xAAAA_AAAA_AAAA_AAAA),
    ("Diagonal links", 0x8040_2010_0804_0201),
    ("Diagonal rechts", 0x0102_0408_1020_4080),
    ("Kreuz", 0xFF08_0808_FF08_0808),
    ("Karo", 0x8142_2418_1824_4281),
    ("Schachbrett", 0x0F0F_0F0F_F0F0_F0F0),
    ("Ziegel", 0x0808_08FF_8080_80FF),
];

impl Fill {
    /// Einfarbige Fläche.
    pub fn solid(color: u32) -> Fill {
        Fill { kind: FillKind::Solid, color, ..Fill::default() }
    }
    /// Keine erweiterte Fläche.
    pub fn is_none(&self) -> bool {
        self.kind == FillKind::None
    }
    /// Fläche gesetzt (erweitert)?
    pub fn is_set(&self) -> bool {
        self.kind != FillKind::None
    }
    /// Zusammen mit dem alten Farbfeld: die wirksame Fläche (`kind == None` = nichts zu zeichnen).
    pub fn eff(bg: u32, fill: &Fill) -> Fill {
        if fill.is_set() {
            fill.clone()
        } else if bg >> 24 != 0 {
            Fill::solid(bg)
        } else {
            Fill::default()
        }
    }
    /// Wie die Fläche gespeichert wird: einfarbig und deckend als altes Farbfeld (für ältere Dateien und Programme),
    /// alles andere als erweiterte Fläche mit angenäherter Farbe im alten Feld.
    pub fn store(self) -> (u32, Fill) {
        match self.kind {
            FillKind::None => (0, Fill::default()),
            FillKind::Solid if self.transp == 0 && self.transp_end.is_none() => (self.color, Fill::default()),
            _ => (self.approx(), self),
        }
    }
    /// Nichts zu zeichnen (keine Fläche, oder einfarbig ganz durchsichtig).
    pub fn is_empty(&self) -> bool {
        match self.kind {
            FillKind::None => true,
            FillKind::Solid => self.alpha_at(0.0) == 0,
            FillKind::Image => self.image.is_empty() && self.color2 >> 24 == 0,
            _ => false,
        }
    }
    /// Deckkraft 0..=255 an der Stelle `t` (0..1) des Verlaufs.
    pub fn alpha_at(&self, t: f32) -> u32 {
        let a = self.transp.min(100) as f32;
        let b = self.transp_end.map(|e| e.min(100) as f32).unwrap_or(a);
        let tr = a + (b - a) * t.clamp(0.0, 1.0);
        let base = if self.kind == FillKind::Solid { (self.color >> 24) as f32 } else { 255.0 };
        (base * (100.0 - tr) / 100.0).round().clamp(0.0, 255.0) as u32
    }
    /// Annähernde Einzelfarbe (für Kontrastentscheidungen, Dateiformate ohne diese Fläche und Vorschau).
    pub fn approx(&self) -> u32 {
        match self.kind {
            FillKind::None => 0,
            FillKind::Solid => with_alpha(self.color, self.alpha_at(0.0)),
            FillKind::Gradient => with_alpha(mix(self.color, self.color2, 0.5), self.alpha_at(0.5)),
            FillKind::Pattern => {
                let on = self.pattern.count_ones() as f32 / 64.0;
                let bg = if self.color2 >> 24 == 0 { 0xFFFFFFFF } else { self.color2 };
                with_alpha(mix(bg, self.color, on), self.alpha_at(0.0).max(1))
            }
            FillKind::Hatch => {
                let bg = if self.color2 >> 24 == 0 { 0xFFFFFFFF } else { self.color2 };
                with_alpha(mix(bg, self.color, 0.25), self.alpha_at(0.0))
            }
            FillKind::Image => with_alpha(0xFF909090, self.alpha_at(0.0)),
        }
    }
    /// Einfarbig und ohne Transparenzverlauf: genügt als gefülltes Rechteck.
    pub fn plain_color(&self) -> Option<u32> {
        match self.kind {
            FillKind::Solid => Some(with_alpha(self.color, self.alpha_at(0.0))),
            _ => None,
        }
    }
    /// Pixel (x, y) des Musters gesetzt?
    pub fn pattern_bit(&self, x: usize, y: usize) -> bool {
        self.pattern >> ((y % 8) * 8 + (x % 8)) & 1 == 1
    }
    /// Bit des Musters setzen oder löschen.
    pub fn set_pattern_bit(&mut self, x: usize, y: usize, on: bool) {
        let m = 1u64 << ((y % 8) * 8 + (x % 8));
        if on {
            self.pattern |= m;
        } else {
            self.pattern &= !m;
        }
    }
}

fn with_alpha(c: u32, a: u32) -> u32 {
    (a.min(255) << 24) | (c & 0x00FF_FFFF)
}

/// Mischt zwei Farben (0xAARRGGBB) linear.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

fn fin(v: f32, d: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        d
    }
}

/// Anzahl der Stufen eines Verlaufs.
const STEPS: usize = 64;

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

/// Verlauf als Stufen. `b` = Rechteck (x, y, w, h) des Verlaufs.
fn gradient_ops(f: &Fill, b: (f32, f32, f32, f32), out: &mut Vec<VOp>) {
    let (bx, by, bw, bh) = b;
    let (bw, bh) = (bw.max(0.01), bh.max(0.01));
    let border = (fin(f.border, 0.0) / 100.0).clamp(0.0, 0.99);
    let tmap = |t: f32| ((t - border) / (1.0 - border)).clamp(0.0, 1.0);
    let varying = f.transp_end.is_some();
    // Farbe der Stufe i (Mitte des Abschnitts), Parameter t 0..1 von „von“ nach „nach“
    let color_at = |t: f32| {
        let t = tmap(t);
        let c = mix(f.color, f.color2, t);
        let alpha_scale = f.alpha_at(t) as f32 / 255.0;
        let a = (((c >> 24) as f32) * alpha_scale).round() as u32;
        (a << 24) | (c & 0x00FF_FFFF)
    };
    let ang = fin(f.angle, 0.0).to_radians();
    let (cxp, cyp) = (fin(f.cx, 50.0).clamp(0.0, 100.0) / 100.0, fin(f.cy, 50.0).clamp(0.0, 100.0) / 100.0);
    let (cx, cy) = (bx + bw * cxp, by + bh * cyp);
    match f.grad {
        GradKind::Linear | GradKind::Axial => {
            // Richtung (sin a, cos a); 0° = nach unten
            let (dx, dy) = (ang.sin(), ang.cos());
            let corners = [(bx, by), (bx + bw, by), (bx, by + bh), (bx + bw, by + bh)];
            let pr: Vec<f32> = corners.iter().map(|(x, y)| x * dx + y * dy).collect();
            let (tmin, tmax) = (pr.iter().copied().fold(f32::MAX, f32::min), pr.iter().copied().fold(f32::MIN, f32::max));
            let span = (tmax - tmin).max(0.01);
            let (nx, ny) = (-dy, dx);
            let big = bw.hypot(bh) + 4.0;
            let (mx, my) = (bx + bw / 2.0, by + bh / 2.0);
            let ms = mx * dx + my * dy;
            let axial = f.grad == GradKind::Axial;
            // Streifen zwischen den Projektionswerten p0..p1 (Länge quer: ±big)
            let strip = |p0: f32, p1: f32| {
                let q = |p: f32, s: f32| (mx + dx * (p - ms) + nx * s, my + dy * (p - ms) + ny * s);
                poly(&[q(p0, -big), q(p1, -big), q(p1, big), q(p0, big)])
            };
            let n = STEPS;
            for i in 0..n {
                let (u0, u1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
                let um = (u0 + u1) / 2.0;
                // axial: „von“ = Rand, „nach“ = Mitte
                let t = if axial { 1.0 - (2.0 * um - 1.0).abs() } else { um };
                let c = color_at(t);
                let (p0, p1) = (tmin + span * u0, tmin + span * u1);
                // deckend: jeder Streifen bis zum Ende (kein Spalt); sonst nur der Abschnitt mit kleiner Überlappung
                let (a, b2) = if varying { (p0 - 0.3, p1 + 0.3) } else { (p0 - if i == 0 { big } else { 0.0 }, tmin + span + big) };
                if let Some(p) = strip(a, b2) {
                    out.push(VOp::Fill(p, c));
                }
            }
        }
        GradKind::Radial | GradKind::Ellipse | GradKind::Square => {
            let (ex, ey) = (bw * cxp.max(1.0 - cxp), bh * cyp.max(1.0 - cyp));
            let (rx, ry) = match f.grad {
                GradKind::Radial => {
                    let r = ex.hypot(ey);
                    (r, r)
                }
                GradKind::Ellipse => (ex * std::f32::consts::SQRT_2, ey * std::f32::consts::SQRT_2),
                _ => {
                    let rot = if ang.abs() > 1e-3 { std::f32::consts::SQRT_2 } else { 1.0 };
                    (ex * rot, ey * rot)
                }
            };
            let (mut rx, mut ry) = (rx.max(0.01), ry.max(0.01));
            let square = f.grad == GradKind::Square;
            let (sa, ca) = (ang.sin(), ang.cos());
            // Gedrehte Form muss alle vier Ecken der Fläche decken (sonst bleiben Lücken)
            if f.grad != GradKind::Radial {
                let mut need = 1.0f32;
                for (qx, qy) in [(bx, by), (bx + bw, by), (bx, by + bh), (bx + bw, by + bh)] {
                    let (dx, dy) = (qx - cx, qy - cy);
                    let (u, v) = (dx * ca + dy * sa, -dx * sa + dy * ca);
                    let n = if square { (u.abs() / rx).max(v.abs() / ry) } else { ((u / rx).powi(2) + (v / ry).powi(2)).sqrt() };
                    need = need.max(n);
                }
                // Polygonnäherung der Ellipse liegt leicht innen
                let need = if square { need } else { need * 1.004 };
                rx *= need;
                ry *= need;
            }
            let seg = 96usize;
            let ring = |k: f32| -> Vec<(f32, f32)> {
                let pts: Vec<(f32, f32)> = if square {
                    vec![(-rx * k, -ry * k), (rx * k, -ry * k), (rx * k, ry * k), (-rx * k, ry * k)]
                } else {
                    (0..seg).map(|i| {
                        let a = std::f32::consts::TAU * i as f32 / seg as f32;
                        (a.cos() * rx * k, a.sin() * ry * k)
                    }).collect()
                };
                // Drehung nur bei Quadrat/Ellipse sinnvoll
                pts.into_iter().map(|(x, y)| (cx + x * ca - y * sa, cy + x * sa + y * ca)).collect()
            };
            let n = STEPS;
            // von außen (Parameter 0 = „von“) nach innen (1 = „nach“)
            for i in 0..n {
                let (k0, k1) = (1.0 - i as f32 / n as f32, 1.0 - (i + 1) as f32 / n as f32);
                let t = (i as f32 + 0.5) / n as f32;
                let c = color_at(t);
                if varying {
                    // Ring zwischen k1 und k0 (äußere Umrandung rechtsherum, innere linksherum)
                    let o = ring(k0 + 0.004);
                    let mut inn = ring((k1 - 0.004).max(0.0));
                    inn.reverse();
                    if k1 <= 0.0 || inn.is_empty() {
                        if let Some(p) = poly(&o) {
                            out.push(VOp::Fill(p, c));
                        }
                    } else {
                        let mut pb = PathBuilder::new();
                        for (j, (x, y)) in o.iter().enumerate() {
                            if j == 0 {
                                pb.move_to(*x, *y);
                            } else {
                                pb.line_to(*x, *y);
                            }
                        }
                        pb.close();
                        for (j, (x, y)) in inn.iter().enumerate() {
                            if j == 0 {
                                pb.move_to(*x, *y);
                            } else {
                                pb.line_to(*x, *y);
                            }
                        }
                        pb.close();
                        if let Some(p) = pb.finish() {
                            out.push(VOp::Fill(p, c));
                        }
                    }
                } else if let Some(p) = poly(&ring(k0)) {
                    out.push(VOp::Fill(p, c));
                }
            }
        }
    }
}

/// Pixelmuster als Blöcke aus Bildern.
fn pattern_ops(f: &Fill, b: (f32, f32, f32, f32), out: &mut Vec<VOp>) {
    let (bx, by, bw, bh) = b;
    // Ein Pixel des Musters = 2 pt; Block = 8×8 Kacheln (128 pt)
    let cell = 2.0f32;
    let scale = 3u32; // Bildpunkte je pt
    let tiles = 8u32;
    let side = (8.0 * cell * tiles as f32) as f32; // 128 pt
    let px = (side as u32) * scale;
    let Some(mut pm) = Pixmap::new(px, px) else { return };
    let fg = tiny_skia::ColorU8::from_rgba((f.color >> 16) as u8, (f.color >> 8) as u8, f.color as u8, (f.color >> 24) as u8).premultiply();
    let bgc = tiny_skia::ColorU8::from_rgba((f.color2 >> 16) as u8, (f.color2 >> 8) as u8, f.color2 as u8, (f.color2 >> 24) as u8).premultiply();
    let cp = (cell * scale as f32) as u32; // Bildpunkte je Musterpixel
    for y in 0..px {
        for x in 0..px {
            let on = f.pattern_bit((x / cp) as usize, (y / cp) as usize);
            pm.pixels_mut()[(y * px + x) as usize] = if on { fg } else { bgc };
        }
    }
    let (nx, ny) = (((bw / side).ceil() as i32).clamp(1, 40), ((bh / side).ceil() as i32).clamp(1, 40));
    for j in 0..ny {
        for i in 0..nx {
            let t = Transform::from_row(1.0 / scale as f32, 0.0, 0.0, 1.0 / scale as f32, bx + i as f32 * side, by + j as f32 * side);
            out.push(VOp::Image(pm.clone(), t));
        }
    }
}

/// Bildfläche.
fn image_fill_ops(f: &Fill, b: (f32, f32, f32, f32), imgs: &Images, out: &mut Vec<VOp>) {
    let (bx, by, bw, bh) = b;
    if f.color2 >> 24 != 0 {
        if let Some(r) = SkRect::from_xywh(bx, by, bw.max(0.01), bh.max(0.01)) {
            out.push(VOp::Fill(PathBuilder::from_rect(r), f.color2));
        }
    }
    let Some(pm) = imgs.get(&f.image).and_then(|d| super::objects::decode(d)) else { return };
    let (pw, ph) = (pm.width() as f32 * 0.75, pm.height() as f32 * 0.75);
    if !(pw > 0.0 && ph > 0.0) {
        return;
    }
    let k = |sx: f32, sy: f32, x: f32, y: f32| Transform::from_row(sx / pm.width() as f32, 0.0, 0.0, sy / pm.height() as f32, x, y);
    match f.image_mode {
        FillImageMode::Stretch => out.push(VOp::Image(pm.clone(), k(bw, bh, bx, by))),
        FillImageMode::Center => out.push(VOp::Image(pm.clone(), k(pw, ph, bx + (bw - pw) / 2.0, by + (bh - ph) / 2.0))),
        FillImageMode::Tile => {
            // höchstens etwa 400 Kacheln: größere Kachel statt zu vieler Bilder
            let mut s = 1.0f32;
            while (bw / (pw * s)).ceil() * (bh / (ph * s)).ceil() > 400.0 {
                s *= 1.5;
            }
            let (tw, th) = (pw * s, ph * s);
            let (nx, ny) = ((bw / tw).ceil() as i32, (bh / th).ceil() as i32);
            for j in 0..ny.max(1) {
                for i in 0..nx.max(1) {
                    out.push(VOp::Image(pm.clone(), k(tw, th, bx + i as f32 * tw, by + j as f32 * th)));
                }
            }
        }
    }
}

/// Schraffur.
fn hatch_ops(f: &Fill, b: (f32, f32, f32, f32), out: &mut Vec<VOp>) {
    let (bx, by, bw, bh) = b;
    if f.color2 >> 24 != 0 {
        if let Some(r) = SkRect::from_xywh(bx, by, bw.max(0.01), bh.max(0.01)) {
            out.push(VOp::Fill(PathBuilder::from_rect(r), f.color2));
        }
    }
    let diag = bw.hypot(bh);
    let mut gap = fin(f.hatch_gap, 6.0).clamp(0.5, 500.0);
    while diag / gap > 500.0 {
        gap *= 1.5;
    }
    let base = fin(f.angle, 45.0);
    let angles: Vec<f32> = match f.hatch {
        HatchKind::Single => vec![base],
        HatchKind::Double => vec![base, base + 90.0],
        HatchKind::Triple => vec![base, base + 90.0, base + 45.0],
    };
    let (cx, cy) = (bx + bw / 2.0, by + bh / 2.0);
    let n = (diag / gap / 2.0).ceil() as i32 + 1;
    let mut pb = PathBuilder::new();
    for a in angles {
        let r = a.to_radians();
        let (dx, dy) = (r.cos(), r.sin());
        let (nx, ny) = (-dy, dx);
        for k in -n..=n {
            let o = k as f32 * gap;
            pb.move_to(cx + nx * o - dx * diag / 2.0, cy + ny * o - dy * diag / 2.0);
            pb.line_to(cx + nx * o + dx * diag / 2.0, cy + ny * o + dy * diag / 2.0);
        }
    }
    if let Some(path) = pb.finish() {
        out.push(VOp::Stroke { path, color: if f.color >> 24 == 0 { 0xFF000000 } else { f.color }, width: 0.6, round_cap: false, dash: None });
    }
}

/// Befehle, die `path` mit der Fläche füllen. Die Verlaufsgeometrie richtet sich nach dem Umrandungsrechteck des Pfads.
pub fn fill_path_ops(f: &Fill, path: &Path, imgs: &Images) -> Vec<VOp> {
    let mut out = Vec::new();
    if f.is_empty() {
        return out;
    }
    let pb = path.bounds();
    let b = (pb.left(), pb.top(), pb.width(), pb.height());
    if !(b.2.is_finite() && b.3.is_finite() && b.0.is_finite() && b.1.is_finite()) {
        return out;
    }
    if let Some(c) = f.plain_color() {
        out.push(VOp::Fill(path.clone(), c));
        return out;
    }
    let uniform = f.transp > 0 && f.transp_end.is_none() || f.kind != FillKind::Gradient && f.transp > 0;
    if uniform && f.kind != FillKind::Solid {
        out.push(VOp::Group((255.0 * (100 - f.transp.min(100)) as f32 / 100.0).round() as u8));
    } else {
        out.push(VOp::Save);
    }
    out.push(VOp::Clip(path.clone()));
    // Verlauf: Transparenz bereits in den Stufen, wenn sie verläuft; bei einheitlicher Transparenz übernimmt die Gruppe
    match f.kind {
        FillKind::Gradient => {
            if uniform && f.transp_end.is_none() {
                let mut g = f.clone();
                g.transp = 0;
                gradient_ops(&g, b, &mut out);
            } else {
                gradient_ops(f, b, &mut out);
            }
        }
        FillKind::Pattern => pattern_ops(f, b, &mut out),
        FillKind::Image => image_fill_ops(f, b, imgs, &mut out),
        FillKind::Hatch => hatch_ops(f, b, &mut out),
        _ => {}
    }
    out.push(VOp::Restore);
    out
}

/// Befehle, die das Rechteck mit der Fläche füllen.
pub fn fill_rect_ops(f: &Fill, x: f32, y: f32, w: f32, h: f32, imgs: &Images) -> Vec<VOp> {
    let (x, y) = (fin(x, 0.0), fin(y, 0.0));
    let (w, h) = (fin(w, 0.0).max(0.01), fin(h, 0.0).max(0.01));
    match SkRect::from_xywh(x, y, w, h) {
        Some(r) => fill_path_ops(f, &PathBuilder::from_rect(r), imgs),
        None => Vec::new(),
    }
}

/// Fläche als Bild (für Vorschauen): Rechteck `w` × `h` pt mit `k` Bildpunkten je pt.
pub fn render_pixmap(f: &Fill, w: f32, h: f32, k: f32, imgs: &Images) -> Option<Pixmap> {
    let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
    let (w, h) = (fin(w, 1.0).clamp(1.0, 8000.0), fin(h, 1.0).clamp(1.0, 8000.0));
    let (pw, ph) = ((w * k).ceil().clamp(1.0, 2048.0), (h * k).ceil().clamp(1.0, 2048.0));
    let mut pm = Pixmap::new(pw as u32, ph as u32)?;
    let ops = fill_rect_ops(f, 0.0, 0.0, w, h, imgs);
    super::render::raster_ops(&mut pm, &ops, Transform::from_scale(pw / w, ph / h));
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(pm: &Pixmap, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let p = pm.pixel(x, y).unwrap();
        let d = p.demultiply();
        (d.red(), d.green(), d.blue(), d.alpha())
    }

    #[test]
    fn einfarbig_und_wirksame_flaeche() {
        assert!(Fill::default().is_none());
        assert!(Fill::default().is_empty());
        let e = Fill::eff(0xFF112233, &Fill::default());
        assert_eq!(e.plain_color(), Some(0xFF112233));
        assert!(Fill::eff(0, &Fill::default()).is_none());
        let g = Fill { kind: FillKind::Gradient, ..Fill::default() };
        assert_eq!(Fill::eff(0xFF000000, &g).kind, FillKind::Gradient);
        let mut s = Fill::solid(0xFF204060);
        s.transp = 50;
        assert_eq!(s.plain_color().unwrap() >> 24, 128);
        s.transp = 100;
        assert!(s.is_empty());
    }

    #[test]
    fn linearer_verlauf_laeuft_von_oben_nach_unten() {
        let f = Fill { kind: FillKind::Gradient, color: 0xFFFF0000, color2: 0xFF0000FF, ..Fill::default() };
        let pm = render_pixmap(&f, 40.0, 100.0, 1.0, &Images::new()).unwrap();
        let (top, bot) = (px(&pm, 20, 2), px(&pm, 20, 97));
        assert!(top.0 > 230 && top.2 < 30, "oben rot {top:?}");
        assert!(bot.2 > 230 && bot.0 < 30, "unten blau {bot:?}");
        let mid = px(&pm, 20, 50);
        assert!(mid.0 > 90 && mid.0 < 170 && mid.2 > 90 && mid.2 < 170, "Mitte gemischt {mid:?}");
        // 90 Grad: von links nach rechts
        let f90 = Fill { angle: 90.0, ..f.clone() };
        let pm = render_pixmap(&f90, 100.0, 40.0, 1.0, &Images::new()).unwrap();
        assert!(px(&pm, 2, 20).0 > 230 && px(&pm, 97, 20).2 > 230);
    }

    #[test]
    fn verlaufsarten_und_rand() {
        for g in GradKind::ALL {
            for angle in [0.0, 45.0, 90.0, f32::NAN] {
                let f = Fill { kind: FillKind::Gradient, grad: g, angle, color: 0xFF000000, color2: 0xFFFFFFFF, border: 20.0, cx: 30.0, cy: 70.0, ..Fill::default() };
                let pm = render_pixmap(&f, 80.0, 60.0, 1.0, &Images::new()).unwrap();
                assert!(pm.pixels().iter().all(|p| p.alpha() == 255), "{g:?} deckt alles");
            }
        }
        // radial: außen = „von“, Mitte = „nach“
        let f = Fill { kind: FillKind::Gradient, grad: GradKind::Radial, color: 0xFF000000, color2: 0xFFFFFFFF, ..Fill::default() };
        let pm = render_pixmap(&f, 100.0, 100.0, 1.0, &Images::new()).unwrap();
        assert!(px(&pm, 50, 50).0 > 230 && px(&pm, 1, 1).0 < 40);
        // Rand 50 %: obere Hälfte rein „von“
        let f = Fill { kind: FillKind::Gradient, color: 0xFFFF0000, color2: 0xFF0000FF, border: 50.0, ..Fill::default() };
        let pm = render_pixmap(&f, 20.0, 100.0, 1.0, &Images::new()).unwrap();
        let p = px(&pm, 10, 40);
        assert!(p.0 > 240 && p.2 < 15, "{p:?}");
        // axial: Mitte und Rand unterscheiden sich, beide Ränder gleich
        let f = Fill { kind: FillKind::Gradient, grad: GradKind::Axial, color: 0xFF000000, color2: 0xFFFFFFFF, ..Fill::default() };
        let pm = render_pixmap(&f, 20.0, 100.0, 1.0, &Images::new()).unwrap();
        assert!(px(&pm, 10, 50).0 > 230 && px(&pm, 10, 1).0 < 40 && px(&pm, 10, 98).0 < 40);
    }

    #[test]
    fn transparenz_einheitlich_und_verlauf() {
        // einheitlich 50 % auf Verlauf: überall halb durchsichtig
        let f = Fill { kind: FillKind::Gradient, color: 0xFF000000, color2: 0xFF000000, transp: 50, ..Fill::default() };
        let pm = render_pixmap(&f, 20.0, 20.0, 1.0, &Images::new()).unwrap();
        let a = px(&pm, 10, 10).3;
        assert!(a > 110 && a < 145, "{a}");
        // Transparenzverlauf 0 -> 100: oben deckend, unten leer
        let f = Fill { kind: FillKind::Gradient, color: 0xFF000000, color2: 0xFF000000, transp: 0, transp_end: Some(100), ..Fill::default() };
        let pm = render_pixmap(&f, 20.0, 100.0, 1.0, &Images::new()).unwrap();
        assert!(px(&pm, 10, 2).3 > 240 && px(&pm, 10, 97).3 < 15);
        // auch radial
        let f = Fill { grad: GradKind::Radial, ..f };
        let pm = render_pixmap(&f, 100.0, 100.0, 1.0, &Images::new()).unwrap();
        assert!(px(&pm, 1, 1).3 > 240 && px(&pm, 50, 50).3 < 20);
        // Muster mit Transparenz
        let p = Fill { kind: FillKind::Pattern, pattern: u64::MAX, color: 0xFF000000, transp: 50, ..Fill::default() };
        let pm = render_pixmap(&p, 20.0, 20.0, 1.0, &Images::new()).unwrap();
        let a = px(&pm, 10, 10).3;
        assert!(a > 110 && a < 145, "{a}");
    }

    #[test]
    fn muster_hat_pixel() {
        let mut f = Fill { kind: FillKind::Pattern, pattern: 0, color: 0xFF000000, color2: 0xFFFFFFFF, ..Fill::default() };
        f.set_pattern_bit(0, 0, true);
        assert!(f.pattern_bit(0, 0) && !f.pattern_bit(1, 0) && f.pattern_bit(8, 8));
        let pm = render_pixmap(&f, 64.0, 64.0, 2.0, &Images::new()).unwrap();
        assert_eq!(px(&pm, 1, 1).0, 0, "gesetztes Pixel schwarz");
        assert_eq!(px(&pm, 5, 1).0, 255, "ungesetzt weiß");
        for (_, bits) in PATTERNS {
            let f = Fill { kind: FillKind::Pattern, pattern: bits, ..Fill::default() };
            assert!(bits.count_ones() > 0 && bits.count_ones() < 64);
            assert!(render_pixmap(&f, 30.0, 30.0, 1.0, &Images::new()).is_some());
        }
        // durchsichtiger Hintergrund
        let f = Fill { kind: FillKind::Pattern, pattern: 1, color: 0xFF000000, color2: 0, ..Fill::default() };
        let pm = render_pixmap(&f, 32.0, 32.0, 2.0, &Images::new()).unwrap();
        assert_eq!(px(&pm, 20, 20).3, 0);
    }

    #[test]
    fn schraffur_zeichnet_linien() {
        for h in HatchKind::ALL {
            let f = Fill { kind: FillKind::Hatch, hatch: h, hatch_gap: 5.0, angle: 45.0, color: 0xFF000000, color2: 0xFFFFFFFF, ..Fill::default() };
            let pm = render_pixmap(&f, 60.0, 60.0, 2.0, &Images::new()).unwrap();
            let dark = pm.pixels().iter().filter(|p| p.red() < 100).count();
            let total = pm.pixels().len();
            assert!(dark > total / 40 && dark < total / 2, "{h:?}: {dark}/{total}");
        }
        let einfach = Fill { kind: FillKind::Hatch, hatch: HatchKind::Single, hatch_gap: 5.0, color2: 0xFFFFFFFF, color: 0xFF000000, ..Fill::default() };
        let dreifach = Fill { hatch: HatchKind::Triple, ..einfach.clone() };
        let n = |f: &Fill| render_pixmap(f, 60.0, 60.0, 1.0, &Images::new()).unwrap().pixels().iter().filter(|p| p.red() < 128).count();
        assert!(n(&dreifach) > n(&einfach));
        // Mini-Abstand wird begrenzt
        let f = Fill { hatch_gap: 0.0, ..einfach };
        assert!(!fill_rect_ops(&f, 0.0, 0.0, 5000.0, 5000.0, &Images::new()).is_empty());
    }

    #[test]
    fn bild_flaeche_kachel_streck_zentriert() {
        let mut src = Pixmap::new(4, 4).unwrap();
        src.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let mut imgs = Images::new();
        imgs.insert("r.png".into(), src.encode_png().unwrap());
        for mode in FillImageMode::ALL {
            let f = Fill { kind: FillKind::Image, image: "r.png".into(), image_mode: mode, color2: 0xFFFFFFFF, ..Fill::default() };
            let pm = render_pixmap(&f, 60.0, 40.0, 1.0, &imgs).unwrap();
            let mid = px(&pm, 30, 20);
            assert!(mid.0 > 200 && mid.1 < 60, "{mode:?} {mid:?}");
        }
        let f = Fill { kind: FillKind::Image, image: "r.png".into(), image_mode: FillImageMode::Center, color2: 0xFFFFFFFF, ..Fill::default() };
        let pm = render_pixmap(&f, 60.0, 40.0, 1.0, &imgs).unwrap();
        assert!(px(&pm, 1, 1).1 > 200, "Rand = Hintergrund");
        // fehlendes Bild stürzt nicht ab
        let f = Fill { kind: FillKind::Image, image: "fehlt.png".into(), ..Fill::default() };
        let _ = fill_rect_ops(&f, 0.0, 0.0, 10.0, 10.0, &imgs);
    }

    #[test]
    fn fuellt_beliebigen_pfad_und_beliebige_zahlen() {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(50.0, 0.0);
        pb.line_to(0.0, 50.0);
        pb.close();
        let tri = pb.finish().unwrap();
        let f = Fill { kind: FillKind::Gradient, color: 0xFF000000, color2: 0xFF000000, ..Fill::default() };
        let ops = fill_path_ops(&f, &tri, &Images::new());
        assert!(matches!(ops.first(), Some(VOp::Save)) && matches!(ops.last(), Some(VOp::Restore)));
        for kind in [FillKind::Gradient, FillKind::Pattern, FillKind::Hatch, FillKind::Image, FillKind::Solid] {
            let f = Fill { kind, angle: f32::INFINITY, border: f32::NAN, cx: f32::NAN, cy: -1e9, hatch_gap: f32::NAN, ..Fill::default() };
            for (w, h) in [(0.0, 0.0), (f32::NAN, 10.0), (1e6, 1e6), (0.001, 100.0)] {
                let _ = fill_rect_ops(&f, 0.0, 0.0, w, h, &Images::new());
            }
        }
    }

    #[test]
    fn serde_rundreise_und_alte_dateien() {
        let f = Fill { kind: FillKind::Gradient, grad: GradKind::Ellipse, transp_end: Some(80), ..Fill::default() };
        let j = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Fill>(&j).unwrap(), f);
        assert!(serde_json::from_str::<Fill>("{}").unwrap().is_none());
        assert_eq!(mix(0xFF000000, 0xFFFFFFFF, 0.5) & 0xFFFFFF, 0x808080);
        assert_eq!(mix(0, 0xFFFFFFFF, f32::NAN), 0);
        assert!(Fill { kind: FillKind::Hatch, ..Fill::default() }.approx() >> 24 == 255);
    }
}
