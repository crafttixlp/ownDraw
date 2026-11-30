//! Diagramme zeichnen: Säulen, Balken, Linien, Flächen (auch gestapelt), Kreis, Ring, Punkte (XY), Blasen, Netz,
//! Kurs (Hoch-Tief-Schluss) und Säule+Linie – mit Achsentiteln, Achsenskalierung (auch logarithmisch), Gitternetz,
//! Datenbeschriftung, Legendenposition und eigenen Reihenfarben.
//!
//! Die Optionen stehen in [`ChartOpts`] (`Frame::chart`); die Daten bleiben wie bisher in `FrameKind::Chart`.

use super::fonts::{Family, FontKey};
use super::model::ChartKind;
use super::objects::{chart_series, nice_ticks, put, text_w, SERIES};
use crate::canvas::{Cap, Canvas, Paint};
use serde::{Deserialize, Serialize};
use tiny_skia::{PathBuilder, Rect as SkRect, Transform};

/// Stapelung der Reihen (Säulen, Balken, Flächen, Linien).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stack {
    #[default]
    None,
    Stacked,
    /// 100 % gestapelt.
    Percent,
}

impl Stack {
    pub const ALL: [Stack; 3] = [Stack::None, Stack::Stacked, Stack::Percent];
    pub fn label(self) -> &'static str {
        match self {
            Stack::None => "Nebeneinander",
            Stack::Stacked => "Gestapelt",
            Stack::Percent => "100 % gestapelt",
        }
    }
}

/// Datenbeschriftung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataLabel {
    /// Standard: Kreis/Ring zeigen Prozentwerte größerer Stücke, sonst nichts.
    #[default]
    Auto,
    None,
    Value,
    Percent,
    Category,
}

impl DataLabel {
    pub const ALL: [DataLabel; 5] = [DataLabel::Auto, DataLabel::None, DataLabel::Value, DataLabel::Percent, DataLabel::Category];
    pub fn label(self) -> &'static str {
        match self {
            DataLabel::Auto => "Standard",
            DataLabel::None => "Keine",
            DataLabel::Value => "Wert",
            DataLabel::Percent => "Prozent",
            DataLabel::Category => "Rubrik",
        }
    }
}

/// Lage der Legende.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LegendPos {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

impl LegendPos {
    pub const ALL: [LegendPos; 4] = [LegendPos::Top, LegendPos::Bottom, LegendPos::Left, LegendPos::Right];
    pub fn label(self) -> &'static str {
        match self {
            LegendPos::Top => "Oben",
            LegendPos::Bottom => "Unten",
            LegendPos::Left => "Links",
            LegendPos::Right => "Rechts",
        }
    }
}

/// Weitere Diagrammoptionen (alles optional; Standard = wie vor den Optionen).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartOpts {
    pub stack: Stack,
    pub x_title: String,
    pub y_title: String,
    /// Wertachse: feste Grenzen und Schritt (None = automatisch), logarithmisch.
    pub y_min: Option<f32>,
    pub y_max: Option<f32>,
    pub y_step: Option<f32>,
    pub y_log: bool,
    /// Gitternetz: Hauptlinien (Standard an), Hilfslinien, senkrechte Linien.
    pub grid_major: bool,
    pub grid_minor: bool,
    pub grid_x: bool,
    pub labels: DataLabel,
    pub legend_pos: LegendPos,
    /// Farben je Reihe (0 = Standardfarbe der Reihe; bei Kreis/Ring je Stück).
    pub colors: Vec<u32>,
}

impl Default for ChartOpts {
    fn default() -> Self {
        ChartOpts { stack: Stack::None, x_title: String::new(), y_title: String::new(), y_min: None, y_max: None, y_step: None, y_log: false, grid_major: true, grid_minor: false, grid_x: false, labels: DataLabel::Auto, legend_pos: LegendPos::Bottom, colors: Vec::new() }
    }
}

impl ChartOpts {
    pub fn is_default(&self) -> bool {
        *self == ChartOpts::default()
    }
    /// Farbe der Reihe `i`.
    pub fn color(&self, i: usize) -> u32 {
        match self.colors.get(i) {
            Some(c) if *c >> 24 != 0 => *c,
            _ => SERIES[i % SERIES.len()],
        }
    }
}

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

/// Zahl für Beschriftungen: ganze Zahlen ohne Nachkommastellen, sonst bis zu zwei, mit Komma.
pub fn fmt_num(v: f32) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if (v - v.round()).abs() < 1e-4 {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

/// Wertachse.
pub struct Axis {
    pub lo: f32,
    pub hi: f32,
    pub log: bool,
    pub major: Vec<f32>,
    pub minor: Vec<f32>,
}

impl Axis {
    /// Lage von `v` als Anteil 0..1.
    pub fn frac(&self, v: f32) -> f32 {
        if self.log {
            let (a, b) = (self.lo.max(1e-9).log10(), self.hi.max(1e-8).log10());
            ((v.max(self.lo.max(1e-9)).log10() - a) / (b - a).max(1e-6)).clamp(-0.5, 1.5)
        } else {
            ((v - self.lo) / (self.hi - self.lo).max(1e-9)).clamp(-0.5, 1.5)
        }
    }
}

/// Achse zu den Datengrenzen und den Optionen.
pub fn make_axis(dmin: f32, dmax: f32, o: &ChartOpts, include_zero: bool) -> Axis {
    let (dmin, dmax) = if dmin.is_finite() && dmax.is_finite() { (dmin.min(dmax), dmax.max(dmin)) } else { (0.0, 1.0) };
    if o.y_log {
        let pos_min = if dmin > 0.0 { dmin } else { 1.0 };
        let mut lo = o.y_min.filter(|v| *v > 0.0).unwrap_or_else(|| 10f32.powf(pos_min.max(1e-9).log10().floor()));
        let mut hi = o.y_max.filter(|v| *v > lo).unwrap_or_else(|| 10f32.powf(dmax.max(lo).log10().ceil()));
        if hi <= lo {
            hi = lo * 10.0;
        }
        lo = lo.max(1e-9);
        let mut major = Vec::new();
        let mut minor = Vec::new();
        let mut d = 10f32.powf(lo.log10().floor());
        let mut guard = 0;
        while d <= hi * 1.0001 && guard < 40 {
            if d >= lo * 0.9999 {
                major.push(d);
            }
            for k in 2..10 {
                let m = d * k as f32;
                if m > lo && m < hi {
                    minor.push(m);
                }
            }
            d *= 10.0;
            guard += 1;
        }
        return Axis { lo, hi, log: true, major, minor };
    }
    let (mut lo, mut hi) = (dmin, dmax);
    if include_zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    let auto = o.y_min.is_none() && o.y_max.is_none();
    let (mut alo, mut ahi, mut step) = nice_ticks(lo, hi, 5);
    if let Some(s) = o.y_step.filter(|s| s.is_finite() && *s > 0.0) {
        step = s;
        if auto {
            alo = (lo / s).floor() * s;
            ahi = (hi / s).ceil() * s;
        }
    }
    if let Some(v) = o.y_min.filter(|v| v.is_finite()) {
        alo = v;
    }
    if let Some(v) = o.y_max.filter(|v| v.is_finite()) {
        ahi = v;
    }
    if ahi <= alo {
        ahi = alo + 1.0;
    }
    if o.y_step.is_none() && !auto {
        step = nice_num((ahi - alo) / 4.0, true).max(1e-6);
    }
    let step = step.max((ahi - alo) / 60.0).max(1e-9);
    let mut major = Vec::new();
    let mut i = 0;
    while i < 80 {
        let x = alo + step * i as f32;
        if x > ahi + step * 0.001 {
            break;
        }
        major.push(if x.abs() < step * 1e-4 { 0.0 } else { x });
        i += 1;
    }
    let mut minor = Vec::new();
    for (i, m) in major.iter().enumerate() {
        for j in 1..5 {
            let v = m + step * j as f32 / 5.0;
            if v < ahi - step * 0.001 && (i + 1 < major.len() || v < ahi) {
                minor.push(v);
            }
        }
    }
    Axis { lo: alo, hi: ahi, log: false, major, minor }
}

fn tick_label(v: f32, ax: &Axis) -> String {
    if ax.log {
        fmt_num(v)
    } else {
        let step = if ax.major.len() > 1 { (ax.major[1] - ax.major[0]).abs() } else { 1.0 };
        let dec = (-(step.max(1e-9).log10().floor())).max(0.0) as usize;
        format!("{v:.dec$}").replace('.', ",")
    }
}

/// Gestapelte Werte je Rubrik: (untere, obere) Grenze je Reihe und Rubrik.
fn stacks(series: &[(String, Vec<f32>)], n: usize, pct: bool) -> Vec<Vec<(f32, f32)>> {
    let mut out: Vec<Vec<(f32, f32)>> = series.iter().map(|_| vec![(0.0, 0.0); n]).collect();
    for i in 0..n {
        let tot: f32 = if pct { series.iter().map(|s| s.1.get(i).copied().unwrap_or(0.0).abs()).sum::<f32>().max(1e-9) } else { 1.0 };
        let (mut pos, mut neg) = (0.0f32, 0.0f32);
        for (si, s) in series.iter().enumerate() {
            let mut v = s.1.get(i).copied().unwrap_or(0.0);
            if pct {
                v = v / tot * 100.0;
            }
            if v >= 0.0 {
                out[si][i] = (pos, pos + v);
                pos += v;
            } else {
                out[si][i] = (neg + v, neg);
                neg += v;
            }
        }
    }
    out
}

fn rot_text(c: &mut Canvas, s: &str, font: FontKey, size: f32, cx: f32, cy: f32, color: u32) {
    let mut pb = PathBuilder::new();
    let tw = text_w(s, font, size);
    let mut pen = -tw / 2.0;
    for ch in s.chars() {
        super::fonts::outline(&mut pb, font, ch, pen, size * 0.35, size);
        pen += super::fonts::advance(font, ch, size);
    }
    if let Some(p) = pb.finish().and_then(|p| p.transform(Transform::from_translate(cx, cy).pre_concat(Transform::from_rotate(-90.0)))) {
        c.draw_path(&p, &Paint::fill(color));
    }
}

/// Zeichnet das Diagramm in den Raum (0,0)–(w,h).
#[allow(clippy::too_many_arguments)]
pub fn draw(c: &mut Canvas, kind: ChartKind, title: &str, data: &[Vec<String>], legend: bool, o: &ChartOpts, w: f32, h: f32) {
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let bold = FontKey { bold: true, ..font };
    let small = 8.0;
    let (labels, mut series) = chart_series(data);
    // Blasen: Reihenpaare (Y, Größe)
    let bubble = kind == ChartKind::Bubble;
    let sizes: Vec<Vec<f32>> = if bubble {
        let mut y = Vec::new();
        let mut z = Vec::new();
        let mut it = series.drain(..);
        while let Some(a) = it.next() {
            let b = it.next().map(|s| s.1).unwrap_or_else(|| vec![1.0; a.1.len()]);
            y.push(a);
            z.push(b);
        }
        drop(it);
        series = y;
        z
    } else {
        Vec::new()
    };
    let (mut l_, mut t_, mut r_, mut b_) = (6.0f32, 8.0f32, w - 8.0, h - 6.0);
    if !title.trim().is_empty() {
        let tw = text_w(title, bold, 12.0);
        put(c, title, bold, 12.0, ((w - tw) / 2.0).max(2.0), 18.0, 0xFF1D1D24);
        t_ = 28.0;
    }
    let pie = matches!(kind, ChartKind::Pie | ChartKind::Donut);
    let names: Vec<String> = if pie { labels.clone() } else { series.iter().map(|s| s.0.clone()).collect() };
    let show_leg = legend && names.iter().any(|n| !n.trim().is_empty());
    if show_leg {
        let ew: Vec<f32> = names.iter().map(|n| text_w(n, font, small) + 22.0).collect();
        match o.legend_pos {
            LegendPos::Top | LegendPos::Bottom => {
                let total: f32 = ew.iter().sum();
                let y = if o.legend_pos == LegendPos::Top { t_ + 2.0 } else { h - 13.0 };
                let mut x = ((w - total) / 2.0).max(4.0);
                for (i, n) in names.iter().enumerate() {
                    c.draw_rect(x, y, x + 8.0, y + 8.0, &Paint::fill(o.color(i)));
                    put(c, n, font, small, x + 11.0, y + 7.5, 0xFF4A4A55);
                    x += ew[i];
                }
                if o.legend_pos == LegendPos::Top {
                    t_ += 18.0;
                } else {
                    b_ -= 18.0;
                }
            }
            LegendPos::Left | LegendPos::Right => {
                let lw = ew.iter().copied().fold(0.0, f32::max) + 4.0;
                let x = if o.legend_pos == LegendPos::Left { l_ } else { w - 8.0 - lw };
                let total_h = names.len() as f32 * 14.0;
                let mut y = t_ + ((b_ - t_ - total_h) / 2.0).max(0.0);
                for (i, n) in names.iter().enumerate() {
                    c.draw_rect(x, y, x + 8.0, y + 8.0, &Paint::fill(o.color(i)));
                    put(c, n, font, small, x + 11.0, y + 7.5, 0xFF4A4A55);
                    y += 14.0;
                }
                if o.legend_pos == LegendPos::Left {
                    l_ += lw + 4.0;
                } else {
                    r_ -= lw + 4.0;
                }
            }
        }
    }
    if pie {
        draw_pie(c, kind == ChartKind::Donut, &labels, &series, o, (l_, t_, r_, b_), bold);
        return;
    }
    if kind == ChartKind::Radar {
        draw_radar(c, &labels, &series, o, (l_, t_, r_, b_));
        return;
    }
    if series.is_empty() || labels.is_empty() && kind != ChartKind::Scatter && !bubble {
        return;
    }
    let n = labels.len().max(1);
    let horizontal = kind == ChartKind::HBar;
    let stackable = matches!(kind, ChartKind::Bar | ChartKind::HBar | ChartKind::Line | ChartKind::Area);
    let stack = if stackable { o.stack } else { Stack::None };
    let st = if stack != Stack::None { stacks(&series, n, stack == Stack::Percent) } else { Vec::new() };
    // Wertebereich
    let all = || series.iter().flat_map(|s| s.1.iter().copied());
    let (dmin, dmax, zero) = match kind {
        _ if stack == Stack::Percent => (if st.iter().flatten().any(|p| p.0 < 0.0) { -100.0 } else { 0.0 }, 100.0, true),
        _ if stack == Stack::Stacked => (st.iter().flatten().map(|p| p.0).fold(0.0, f32::min), st.iter().flatten().map(|p| p.1).fold(0.0, f32::max), true),
        ChartKind::Stock => (all().fold(f32::MAX, f32::min), all().fold(f32::MIN, f32::max), false),
        ChartKind::Scatter | ChartKind::Bubble => (all().fold(f32::MAX, f32::min), all().fold(f32::MIN, f32::max), true),
        _ => (all().fold(0.0f32, f32::min), all().fold(0.0f32, f32::max), true),
    };
    let ax = make_axis(if dmin == f32::MAX { 0.0 } else { dmin }, if dmax == f32::MIN { 1.0 } else { dmax }, o, zero);
    let vlab: Vec<String> = ax.major.iter().map(|v| tick_label(*v, &ax)).collect();
    // Platz für Achsentitel und Beschriftungen
    let ytitle = !o.y_title.trim().is_empty();
    let xtitle = !o.x_title.trim().is_empty();
    let cat_lab_w = if horizontal { labels.iter().map(|l| text_w(l, font, small)).fold(0.0, f32::max) } else { 0.0 };
    let val_lab_w = vlab.iter().map(|l| text_w(l, font, small)).fold(0.0, f32::max);
    // XY/Blasen: Rubrikachse ist numerisch
    let xy = matches!(kind, ChartKind::Scatter | ChartKind::Bubble);
    let (left_w, bottom_h) = if horizontal { (cat_lab_w + 4.0, small + 6.0) } else { (val_lab_w + 4.0, small + 6.0) };
    let left = l_ + 4.0 + left_w + if ytitle { 12.0 } else { 0.0 };
    let right = r_ - 6.0;
    let top = t_ + 2.0;
    let bottom = b_ - bottom_h - if xtitle { 12.0 } else { 0.0 };
    let (pw, ph) = ((right - left).max(4.0), (bottom - top).max(4.0));
    // Abbildungen
    let vpos = |v: f32| -> f32 {
        if horizontal {
            left + pw * ax.frac(v)
        } else {
            bottom - ph * ax.frac(v)
        }
    };
    let x_numeric: Vec<f32> = if xy {
        let parsed: Vec<Option<f32>> = labels.iter().map(|l| l.trim().replace(',', ".").parse::<f32>().ok().filter(|x| x.is_finite())).collect();
        if !parsed.is_empty() && parsed.iter().all(Option::is_some) { parsed.into_iter().flatten().collect() } else { (1..=labels.len()).map(|i| i as f32).collect() }
    } else {
        Vec::new()
    };
    let xax = if xy {
        let (xmin, xmax) = (x_numeric.iter().copied().fold(f32::MAX, f32::min), x_numeric.iter().copied().fold(f32::MIN, f32::max));
        let xo = ChartOpts::default();
        if x_numeric.is_empty() { Some(make_axis(0.0, 1.0, &xo, false)) } else if kind == ChartKind::Bubble { let pad = ((xmax - xmin).abs() * 0.15).max(0.5); Some(make_axis(xmin - pad, xmax + pad, &xo, false)) } else { Some(make_axis(xmin.min(0.0).max(xmin - (xmax - xmin).abs()), xmax, &xo, false)) }
    } else {
        None
    };
    let slot = if horizontal { ph / n as f32 } else { pw / n as f32 };
    // Rubrikmitte als Koordinate entlang der Rubrikachse
    let cat_c = |i: f32| -> f32 {
        if horizontal {
            top + slot * (i + 0.5)
        } else {
            left + slot * (i + 0.5)
        }
    };
    let pt = |cat: f32, v: f32| -> (f32, f32) {
        if horizontal {
            (vpos(v), cat)
        } else {
            (cat, vpos(v))
        }
    };
    let grid_c = |major: bool| Paint::stroke(if major { 0xFF9CA3AF } else { 0xFFE5E7EB }, if major { 0.6 } else { 0.4 }, Cap::Butt);
    // Gitternetz und Wertbeschriftung
    if o.grid_minor {
        for v in &ax.minor {
            let p = vpos(*v);
            if horizontal {
                c.draw_line(p, top, p, bottom, &grid_c(false));
            } else {
                c.draw_line(left, p, right, p, &grid_c(false));
            }
        }
    }
    for (v, s) in ax.major.iter().zip(&vlab) {
        let p = vpos(*v);
        if o.grid_major || *v == 0.0 || (ax.log && *v == ax.lo) {
            if horizontal {
                c.draw_line(p, top, p, bottom, &grid_c(*v == 0.0));
            } else {
                c.draw_line(left, p, right, p, &grid_c(*v == 0.0));
            }
        }
        if horizontal {
            put(c, s, font, small, p - text_w(s, font, small) / 2.0, bottom + small + 2.0, 0xFF6B7280);
        } else {
            put(c, s, font, small, left - 4.0 - text_w(s, font, small), p + 3.0, 0xFF6B7280);
        }
    }
    // Achsenlinien (Rubrikachse am Wert 0 bzw. unten)
    if horizontal {
        c.draw_line(left, top, left, bottom, &grid_c(true));
    } else {
        c.draw_line(left, bottom, right, bottom, &grid_c(true));
    }
    // Rubrikbeschriftung / numerische X-Achse
    if let Some(xa) = &xax {
        let xp = |v: f32| left + pw * xa.frac(v);
        for v in &xa.major {
            let s = tick_label(*v, xa);
            if o.grid_x {
                c.draw_line(xp(*v), top, xp(*v), bottom, &grid_c(false));
            }
            put(c, &s, font, small, xp(*v) - text_w(&s, font, small) / 2.0, bottom + small + 2.0, 0xFF4A4A55);
        }
    } else if horizontal {
        for (i, l) in labels.iter().enumerate() {
            put(c, l, font, small, left - 4.0 - text_w(l, font, small), cat_c(i as f32) + 3.0, 0xFF4A4A55);
        }
    } else {
        for (i, l) in labels.iter().enumerate() {
            let tw = text_w(l, font, small);
            if o.grid_x {
                let x = left + slot * i as f32;
                c.draw_line(x, top, x, bottom, &grid_c(false));
            }
            put(c, l, font, small, cat_c(i as f32) - tw / 2.0, bottom + small + 2.0, 0xFF4A4A55);
        }
    }
    if xtitle {
        let tw = text_w(&o.x_title, bold, 9.0);
        put(c, &o.x_title, bold, 9.0, left + (pw - tw) / 2.0, b_ - 2.0, 0xFF1D1D24);
    }
    if ytitle {
        rot_text(c, &o.y_title, bold, 9.0, l_ + 6.0, top + ph / 2.0, 0xFF1D1D24);
    }
    // Datenbeschriftung
    let lab_text = |si: usize, i: usize, v: f32| -> Option<String> {
        match o.labels {
            DataLabel::Auto | DataLabel::None => None,
            DataLabel::Value => Some(fmt_num(v)),
            DataLabel::Category => labels.get(i).cloned(),
            DataLabel::Percent => {
                let tot: f32 = series.iter().map(|s| s.1.get(i).copied().unwrap_or(0.0).abs()).sum();
                let _ = si;
                (tot > 0.0).then(|| format!("{:.0} %", v.abs() / tot * 100.0))
            }
        }
    };
    let put_lab = |c: &mut Canvas, s: &str, x: f32, y: f32, inside: bool| {
        let tw = text_w(s, font, small);
        put(c, s, font, small, x - tw / 2.0, y, if inside { 0xFFFFFFFF } else { 0xFF1D1D24 });
    };
    let ns = series.len();
    match kind {
        ChartKind::Bar | ChartKind::HBar | ChartKind::BarLine => {
            let nbar = if kind == ChartKind::BarLine && ns > 1 { ns - 1 } else { ns };
            let clustered = stack == Stack::None;
            for (si, (_, vals)) in series.iter().enumerate().take(nbar) {
                for i in 0..n {
                    let v = vals.get(i).copied().unwrap_or(0.0);
                    let (c0, c1) = if clustered {
                        let bw = slot * 0.7 / nbar as f32;
                        let a = slot * 0.15 + bw * si as f32;
                        (a, a + bw * 0.92)
                    } else {
                        (slot * 0.15, slot * 0.85)
                    };
                    let (v0, v1) = if clustered { (0.0, v) } else { st[si][i] };
                    let base = if horizontal { top } else { left };
                    let (p0, p1) = pt(base + slot * i as f32 + c0, v0);
                    let (q0, q1) = pt(base + slot * i as f32 + c1, v1);
                    let paint = Paint::fill(o.color(si));
                    c.draw_rect(p0.min(q0), p1.min(q1), p0.max(q0), p1.max(q1), &paint);
                    if let Some(s) = lab_text(si, i, v) {
                        let (mx, my) = ((p0 + q0) / 2.0, (p1 + q1) / 2.0);
                        if clustered {
                            if horizontal {
                                put_lab(c, &s, q1.max(p1) + text_w(&s, font, small) / 2.0 + 2.0, my + 3.0, false);
                            } else {
                                put_lab(c, &s, mx, if v >= 0.0 { p1.min(q1) - 2.0 } else { p1.max(q1) + small + 1.0 }, false);
                            }
                        } else {
                            put_lab(c, &s, mx, my + 3.0, true);
                        }
                    }
                }
            }
            if kind == ChartKind::BarLine && ns > 1 {
                let vals = &series[ns - 1].1;
                let pts: Vec<(f32, f32)> = (0..n).map(|i| pt(cat_c(i as f32), vals.get(i).copied().unwrap_or(0.0))).collect();
                line_series(c, &pts, o.color(ns - 1), true);
                for (i, (x, y)) in pts.iter().enumerate() {
                    if let Some(s) = lab_text(ns - 1, i, vals.get(i).copied().unwrap_or(0.0)) {
                        put_lab(c, &s, *x, y - 4.0, false);
                    }
                }
            }
        }
        ChartKind::Line | ChartKind::Area => {
            let order: Vec<usize> = if kind == ChartKind::Area && stack != Stack::None { (0..ns).rev().collect() } else { (0..ns).collect() };
            for si in order {
                let vals = &series[si].1;
                let (tops, bots): (Vec<f32>, Vec<f32>) = (0..n).map(|i| if stack == Stack::None { (vals.get(i).copied().unwrap_or(0.0), 0.0) } else { (st[si][i].1, st[si][i].0) }).unzip();
                let pts: Vec<(f32, f32)> = (0..n).map(|i| pt(cat_c(i as f32), tops[i])).collect();
                if pts.is_empty() {
                    continue;
                }
                if kind == ChartKind::Area {
                    let mut pb = PathBuilder::new();
                    pb.move_to(pts[0].0, pt(cat_c(0.0), bots[0]).1);
                    for (x, y) in &pts {
                        pb.line_to(*x, *y);
                    }
                    for i in (0..n).rev() {
                        let (x, y) = pt(cat_c(i as f32), bots[i]);
                        pb.line_to(x, y);
                    }
                    pb.close();
                    if let Some(p) = pb.finish() {
                        c.draw_path(&p, &Paint::fill((o.color(si) & 0x00FF_FFFF) | 0x99000000));
                    }
                }
                line_series(c, &pts, o.color(si), kind == ChartKind::Line);
                for (i, (x, y)) in pts.iter().enumerate() {
                    if let Some(s) = lab_text(si, i, vals.get(i).copied().unwrap_or(0.0)) {
                        put_lab(c, &s, *x, y - 4.0, false);
                    }
                }
            }
        }
        ChartKind::Scatter | ChartKind::Bubble => {
            let xa = xax.as_ref();
            let xp = |v: f32| left + pw * xa.map(|a| a.frac(v)).unwrap_or(0.0);
            let zmax = sizes.iter().flatten().copied().fold(0.0f32, f32::max).max(1e-9);
            for (si, (_, vals)) in series.iter().enumerate() {
                for (i, (x, v)) in x_numeric.iter().zip(vals).enumerate() {
                    let (px, py) = (xp(*x), vpos(*v));
                    if bubble {
                        let z = sizes.get(si).and_then(|s| s.get(i)).copied().unwrap_or(1.0).max(0.0);
                        let r = (z / zmax).sqrt() * (pw.min(ph) * 0.12).max(4.0);
                        c.draw_circle(px, py, r, &Paint::fill((o.color(si) & 0x00FF_FFFF) | 0xAA000000));
                        c.draw_circle(px, py, r, &Paint::stroke(o.color(si), 1.0, Cap::Round));
                    } else {
                        c.draw_circle(px, py, 3.0, &Paint::fill(o.color(si)));
                    }
                    if let Some(s) = lab_text(si, i, *v) {
                        put_lab(c, &s, px, py - 5.0, false);
                    }
                }
            }
        }
        ChartKind::Stock => {
            // 4 Reihen: Eröffnung, Hoch, Tief, Schluss; 3 Reihen: Hoch, Tief, Schluss; 2: Hoch, Tief
            let g = |k: usize, i: usize| series.get(k).and_then(|s| s.1.get(i)).copied();
            let (ih, il, ic, io) = match ns {
                0 | 1 => (0usize, 0usize, 0usize, None),
                2 => (0, 1, 1, None),
                3 => (0, 1, 2, None),
                _ => (1, 2, 3, Some(0usize)),
            };
            for i in 0..n {
                let (Some(hi), Some(lo)) = (g(ih, i), g(il, i)) else { continue };
                let cl = g(ic, i).unwrap_or(hi);
                let x = cat_c(i as f32);
                let (_, yh) = pt(x, hi);
                let (_, yl) = pt(x, lo);
                let col = 0xFF374151;
                c.draw_line(x, yh, x, yl, &Paint::stroke(col, 1.2, Cap::Butt));
                let tick = (slot * 0.18).clamp(2.0, 8.0);
                match io.and_then(|k| g(k, i)) {
                    Some(op) => {
                        let (_, yo) = pt(x, op);
                        let (_, ycl) = pt(x, cl);
                        let up = cl >= op;
                        let bw = (slot * 0.5).clamp(3.0, 18.0);
                        c.draw_rect(x - bw / 2.0, yo.min(ycl), x + bw / 2.0, yo.max(ycl).max(yo.min(ycl) + 0.8), &Paint::fill(if up { 0xFF10B981 } else { 0xFFEF4444 }));
                    }
                    None => {
                        let (_, ycl) = pt(x, cl);
                        c.draw_line(x, ycl, x + tick, ycl, &Paint::stroke(col, 1.4, Cap::Butt));
                    }
                }
                if let Some(s) = lab_text(ic, i, cl) {
                    put_lab(c, &s, x, yh - 3.0, false);
                }
            }
        }
        _ => {}
    }
}

fn line_series(c: &mut Canvas, pts: &[(f32, f32)], color: u32, dots: bool) {
    if pts.is_empty() {
        return;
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
        c.draw_path(&p, &Paint::stroke(color, 1.8, Cap::Round));
    }
    if dots {
        for (x, y) in pts {
            c.draw_circle(*x, *y, 2.2, &Paint::fill(color));
        }
    }
}

fn draw_pie(c: &mut Canvas, donut: bool, labels: &[String], series: &[(String, Vec<f32>)], o: &ChartOpts, area: (f32, f32, f32, f32), bold: FontKey) {
    let (l, t, r, b) = area;
    let font = FontKey { bold: false, ..bold };
    let small = 8.0;
    let vals: Vec<f32> = series.first().map(|s| s.1.iter().map(|v| v.max(0.0)).collect()).unwrap_or_default();
    let sum: f32 = vals.iter().sum();
    if sum <= 0.0 {
        return;
    }
    let rad = ((b - t) / 2.0).min((r - l) / 2.0 - 2.0).max(4.0);
    let (cx, cy) = ((l + r) / 2.0, t + (b - t) / 2.0);
    let inner = if donut { rad * 0.55 } else { 0.0 };
    let mut a0 = -90.0f32;
    for (i, v) in vals.iter().enumerate() {
        let sweep = v / sum * 360.0;
        if sweep <= 0.0 {
            continue;
        }
        let mut pb = PathBuilder::new();
        if sweep >= 359.99 {
            if let Some(rc) = SkRect::from_ltrb(cx - rad, cy - rad, cx + rad, cy + rad) {
                pb.push_oval(rc);
            }
            if donut {
                pb.move_to(cx + inner, cy);
                crate::canvas::arc_to(&mut pb, cx - inner, cy - inner, cx + inner, cy + inner, 0.0, -360.0);
                pb.close();
            }
        } else if donut {
            pb.move_to(cx + a0.to_radians().cos() * rad, cy + a0.to_radians().sin() * rad);
            crate::canvas::arc_to(&mut pb, cx - rad, cy - rad, cx + rad, cy + rad, a0, sweep);
            crate::canvas::arc_to(&mut pb, cx - inner, cy - inner, cx + inner, cy + inner, a0 + sweep, -sweep);
            pb.close();
        } else {
            pb.move_to(cx, cy);
            crate::canvas::arc_to(&mut pb, cx - rad, cy - rad, cx + rad, cy + rad, a0, sweep);
            pb.close();
        }
        if let Some(p) = pb.finish() {
            c.draw_path(&p, &Paint::fill(o.color(i)));
            c.draw_path(&p, &Paint::stroke(0xFFFFFFFF, 1.0, Cap::Round));
        }
        let txt = match o.labels {
            DataLabel::Auto => (v / sum > 0.07).then(|| format!("{:.0} %", v / sum * 100.0)),
            DataLabel::None => None,
            DataLabel::Value => Some(fmt_num(*v)),
            DataLabel::Percent => Some(format!("{:.0} %", v / sum * 100.0)),
            DataLabel::Category => labels.get(i).cloned(),
        };
        if let Some(s) = txt {
            let am = (a0 + sweep / 2.0).to_radians();
            let rr = if donut { (rad + inner) / 2.0 } else { rad * 0.64 };
            let tw = text_w(&s, bold, small + 1.0);
            put(c, &s, bold, small + 1.0, cx + am.cos() * rr - tw / 2.0, cy + am.sin() * rr + 3.0, 0xFFFFFFFF);
        }
        a0 += sweep;
    }
    let _ = font;
}

fn draw_radar(c: &mut Canvas, labels: &[String], series: &[(String, Vec<f32>)], o: &ChartOpts, area: (f32, f32, f32, f32)) {
    let (l, t, r, b) = area;
    let font = FontKey { fam: Family::Sans, bold: false, italic: false };
    let small = 8.0;
    let n = labels.len().max(3);
    let maxv = series.iter().flat_map(|s| s.1.iter().copied()).fold(0.0f32, f32::max);
    let ax = make_axis(0.0, maxv, &ChartOpts { y_min: None, ..o.clone() }, true);
    let rad = (((b - t) / 2.0).min((r - l) / 2.0) - 16.0).max(8.0);
    let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
    let at = |i: usize, f: f32| {
        let a = std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
        (cx + a.cos() * rad * f, cy + a.sin() * rad * f)
    };
    let grid = Paint::stroke(0xFFCBD0D6, 0.6, Cap::Butt);
    if o.grid_major {
        for v in ax.major.iter().skip(1) {
            let f = ax.frac(*v);
            let mut pb = PathBuilder::new();
            for i in 0..n {
                let (x, y) = at(i, f);
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
            if let Some(p) = pb.finish() {
                c.draw_path(&p, &grid);
            }
        }
    }
    for i in 0..n {
        let (x, y) = at(i, 1.0);
        c.draw_line(cx, cy, x, y, &grid);
        if let Some(lb) = labels.get(i) {
            let (lx, ly) = at(i, 1.0 + 12.0 / rad);
            let tw = text_w(lb, font, small);
            put(c, lb, font, small, lx - tw / 2.0, ly + 3.0, 0xFF4A4A55);
        }
    }
    for (si, (_, vals)) in series.iter().enumerate() {
        let mut pb = PathBuilder::new();
        for i in 0..n {
            let (x, y) = at(i, ax.frac(vals.get(i).copied().unwrap_or(0.0)).clamp(0.0, 1.0));
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        pb.close();
        if let Some(p) = pb.finish() {
            c.draw_path(&p, &Paint::fill((o.color(si) & 0x00FF_FFFF) | 0x40000000));
            c.draw_path(&p, &Paint::stroke(o.color(si), 1.8, Cap::Round));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zahlen_formatieren() {
        assert_eq!(fmt_num(12.0), "12");
        assert_eq!(fmt_num(2.5), "2,5");
        assert_eq!(fmt_num(0.126), "0,13");
        assert_eq!(fmt_num(f32::NAN), "");
    }

    #[test]
    fn achse_automatisch_fest_und_logarithmisch() {
        let o = ChartOpts::default();
        let a = make_axis(0.0, 35.0, &o, true);
        assert_eq!((a.lo, a.hi), (0.0, 40.0));
        assert!(a.major.len() >= 4);
        let o = ChartOpts { y_min: Some(10.0), y_max: Some(50.0), y_step: Some(20.0), ..ChartOpts::default() };
        let a = make_axis(0.0, 35.0, &o, true);
        assert_eq!((a.lo, a.hi), (10.0, 50.0));
        assert_eq!(a.major, vec![10.0, 30.0, 50.0]);
        let o = ChartOpts { y_log: true, ..ChartOpts::default() };
        let a = make_axis(3.0, 4500.0, &o, true);
        assert_eq!((a.lo, a.hi), (1.0, 10000.0));
        assert_eq!(a.major, vec![1.0, 10.0, 100.0, 1000.0, 10000.0]);
        assert!(a.minor.contains(&20.0));
        assert!((a.frac(100.0) - 0.5).abs() < 1e-4);
        // kaputte Werte
        let a = make_axis(f32::NAN, f32::INFINITY, &o, false);
        assert!(a.hi > a.lo);
        let o = ChartOpts { y_min: Some(5.0), y_max: Some(5.0), ..ChartOpts::default() };
        assert!(make_axis(0.0, 1.0, &o, true).hi > 5.0);
    }

    #[test]
    fn stapeln_summiert_und_normiert() {
        let s = vec![("a".to_string(), vec![10.0, 20.0]), ("b".to_string(), vec![30.0, -5.0])];
        let st = stacks(&s, 2, false);
        assert_eq!(st[0][0], (0.0, 10.0));
        assert_eq!(st[1][0], (10.0, 40.0));
        assert_eq!(st[1][1], (-5.0, 0.0));
        let p = stacks(&s, 2, true);
        assert!((p[1][0].1 - 100.0).abs() < 1e-3);
        assert!((p[0][0].1 - 25.0).abs() < 1e-3);
    }

    #[test]
    fn optionen_standard_und_farbe() {
        let o = ChartOpts::default();
        assert!(o.is_default() && o.grid_major);
        let o = ChartOpts { colors: vec![0, 0xFF112233], ..ChartOpts::default() };
        assert_eq!(o.color(0), SERIES[0]);
        assert_eq!(o.color(1), 0xFF112233);
        assert_eq!(o.color(7), SERIES[1]);
        assert_eq!(serde_json::from_str::<ChartOpts>("{}").unwrap(), ChartOpts::default());
        let j = serde_json::to_string(&ChartOpts { stack: Stack::Percent, y_log: true, ..ChartOpts::default() }).unwrap();
        assert!(serde_json::from_str::<ChartOpts>(&j).unwrap().y_log);
    }
}
