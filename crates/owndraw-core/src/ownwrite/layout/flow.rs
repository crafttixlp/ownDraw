//! Textfluss: Blöcke einer Story in Bereiche setzen – Seitenspalten (gepaged) oder ein unbegrenzter Kasten (Zellen,
//! Rahmen, Kopf-/Fußzeilen, Noten). Absätze samt Kasten und Umbruchregeln, Bereiche mit Spalten, Rahmen mit Umlauf.

use super::engine::Pass;
use super::para::{self, fin, is_dark, Geo, PLine, Prep, K};
use super::*;
use crate::ownwrite::fill::Fill;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// „Unbegrenzt“ für die Höhe ungepagter Flüsse.
pub(super) const BIG: f32 = 1.0e7;

/// Gesammelte Ausgabe eines Flusses (Seite oder Kasten) in drei Ebenen.
#[derive(Clone, Debug, Default)]
pub(super) struct Sink {
    /// Hintergründe und Rahmen im Hintergrund.
    pub back: Vec<Item>,
    /// Text.
    pub main: Vec<Item>,
    /// Rahmen vor dem Text.
    pub front: Vec<Item>,
    pub regions: Vec<Region>,
    pub grids: Vec<TableGrid>,
    /// Fußnotenanker (y, ID) in ungepagten Flüssen.
    pub notes: Vec<(f32, u32)>,
    /// Erlaubte Schnittstellen (y) für Spaltenausgleich und Zeilenteilung.
    pub breaks: Vec<f32>,
}

/// Verschiebt ein Zeichenelement.
pub(super) fn shift_item(it: &mut Item, dx: f32, dy: f32) {
    match it {
        Item::Fill { r, .. } | Item::Area { r, .. } | Item::ClipStart(r) => {
            r.x += dx;
            r.y += dy;
        }
        Item::Stroke { x0, y0, x1, y1, .. } => {
            *x0 += dx;
            *x1 += dx;
            *y0 += dy;
            *y1 += dy;
        }
        Item::Line(l) => {
            l.x += dx;
            l.y += dy;
            l.base += dy;
            for x in &mut l.xs {
                *x += dx;
            }
            for s in &mut l.segs {
                s.x += dx;
            }
            if let Some(s) = &mut l.label {
                s.x += dx;
            }
        }
        Item::Frame(f) => {
            f.r.x += dx;
            f.r.y += dy;
        }
        Item::Inline(b) => {
            b.r.x += dx;
            b.r.y += dy;
        }
        Item::RotStart { cx, cy, .. } => {
            *cx += dx;
            *cy += dy;
        }
        Item::ClipEnd | Item::RotEnd => {}
    }
}

fn split_items(v: Vec<Item>, y: f32, a: &mut Vec<Item>, b: &mut Vec<Item>) {
    let mut it_v = v.into_iter();
    while let Some(it) = it_v.next() {
        match it {
            // gedrehter Bereich bleibt ganz: Seite nach seinem Mittelpunkt
            Item::RotStart { deg, cx, cy, story } => {
                let dst = if cy < y - 0.01 { &mut *a } else { &mut *b };
                dst.push(Item::RotStart { deg, cx, cy, story });
                let mut depth = 1;
                for x in it_v.by_ref() {
                    match x {
                        Item::RotStart { .. } => depth += 1,
                        Item::RotEnd => depth -= 1,
                        _ => {}
                    }
                    dst.push(x);
                    if depth == 0 {
                        break;
                    }
                }
            }
            Item::RotEnd => {}
            Item::Fill { r, color } => {
                if r.bottom() <= y + 0.01 {
                    a.push(Item::Fill { r, color });
                } else if r.y >= y - 0.01 {
                    b.push(Item::Fill { r, color });
                } else {
                    a.push(Item::Fill { r: Rect::new(r.x, r.y, r.w, y - r.y), color });
                    b.push(Item::Fill { r: Rect::new(r.x, y, r.w, r.bottom() - y), color });
                }
            }
            Item::Area { r, fill } => {
                if r.bottom() <= y + 0.01 {
                    a.push(Item::Area { r, fill });
                } else if r.y >= y - 0.01 {
                    b.push(Item::Area { r, fill });
                } else {
                    a.push(Item::Area { r: Rect::new(r.x, r.y, r.w, y - r.y), fill: fill.clone() });
                    b.push(Item::Area { r: Rect::new(r.x, y, r.w, r.bottom() - y), fill });
                }
            }
            Item::ClipStart(r) => {
                let top = (y - r.y).clamp(0.0, r.h);
                a.push(Item::ClipStart(Rect::new(r.x, r.y, r.w, top)));
                let y0 = r.y.max(y);
                b.push(Item::ClipStart(Rect::new(r.x, y0, r.w, (r.bottom() - y0).max(0.0))));
            }
            Item::ClipEnd => {
                a.push(Item::ClipEnd);
                b.push(Item::ClipEnd);
            }
            Item::Stroke { x0, y0, x1, y1, w, color, style } => {
                let (lo, hi) = (y0.min(y1), y0.max(y1));
                if hi <= y + 0.01 {
                    a.push(Item::Stroke { x0, y0, x1, y1, w, color, style });
                } else if lo >= y - 0.01 {
                    b.push(Item::Stroke { x0, y0, x1, y1, w, color, style });
                } else if (x0 - x1).abs() < 0.01 {
                    a.push(Item::Stroke { x0, y0: lo, x1, y1: y, w, color, style });
                    b.push(Item::Stroke { x0, y0: y, x1, y1: hi, w, color, style });
                } else {
                    a.push(Item::Stroke { x0, y0, x1, y1, w, color, style });
                }
            }
            Item::Line(l) => {
                if l.y < y - 0.01 {
                    a.push(Item::Line(l));
                } else {
                    b.push(Item::Line(l));
                }
            }
            Item::Frame(f) => {
                if f.r.y < y - 0.01 {
                    a.push(Item::Frame(f));
                } else {
                    b.push(Item::Frame(f));
                }
            }
            Item::Inline(ib) => {
                if ib.r.y < y - 0.01 {
                    a.push(Item::Inline(ib));
                } else {
                    b.push(Item::Inline(ib));
                }
            }
        }
    }
}

impl Sink {
    /// Verschiebt alles.
    pub(super) fn translate(&mut self, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for v in [&mut self.back, &mut self.main, &mut self.front] {
            for it in v.iter_mut() {
                shift_item(it, dx, dy);
            }
        }
        for r in &mut self.regions {
            r.r.x += dx;
            r.r.y += dy;
        }
        for g in &mut self.grids {
            for x in &mut g.xs {
                *x += dx;
            }
            for r in &mut g.rows {
                r.1 += dy;
                r.2 += dy;
            }
        }
        for n in &mut self.notes {
            n.0 += dy;
        }
        for b in &mut self.breaks {
            *b += dy;
        }
    }
    /// Hängt eine andere Ausgabe an.
    pub(super) fn append(&mut self, o: Sink) {
        self.back.extend(o.back);
        self.main.extend(o.main);
        self.front.extend(o.front);
        self.regions.extend(o.regions);
        self.grids.extend(o.grids);
        self.notes.extend(o.notes);
        self.breaks.extend(o.breaks);
    }
    /// Teilt bei y: alles, was darüber beginnt, und den Rest.
    pub(super) fn split(self, y: f32) -> (Sink, Sink) {
        let mut a = Sink::default();
        let mut b = Sink::default();
        split_items(self.back, y, &mut a.back, &mut b.back);
        split_items(self.main, y, &mut a.main, &mut b.main);
        split_items(self.front, y, &mut a.front, &mut b.front);
        for r in self.regions {
            if r.r.bottom() <= y + 0.01 {
                a.regions.push(r);
            } else if r.r.y >= y - 0.01 {
                b.regions.push(r);
            } else {
                let mut t = r.clone();
                t.r.h = y - r.r.y;
                a.regions.push(t);
                let mut u = r;
                u.r.h = u.r.bottom() - y;
                u.r.y = y;
                b.regions.push(u);
            }
        }
        for g in self.grids {
            let top: Vec<_> = g.rows.iter().filter(|r| r.1 < y - 0.01).map(|r| (r.0, r.1, r.2.min(y))).collect();
            let bot: Vec<_> = g.rows.iter().filter(|r| r.2 > y + 0.01).map(|r| (r.0, r.1.max(y), r.2)).collect();
            if !top.is_empty() {
                a.grids.push(TableGrid { rows: top, ..g.clone() });
            }
            if !bot.is_empty() {
                b.grids.push(TableGrid { rows: bot, ..g });
            }
        }
        for n in self.notes {
            if n.0 < y - 0.01 {
                a.notes.push(n);
            } else {
                b.notes.push(n);
            }
        }
        for br in self.breaks {
            if br < y - 0.01 {
                a.breaks.push(br);
            } else if br > y + 0.01 {
                b.breaks.push(br);
            }
        }
        (a, b)
    }
    /// Alle Zeilen (für Schnittstellen).
    pub(super) fn lines(&self) -> impl Iterator<Item = &Line> {
        self.back.iter().chain(self.main.iter()).chain(self.front.iter()).filter_map(|i| match i {
            Item::Line(l) => Some(l),
            _ => None,
        })
    }
}

/// „Leeren“ nach einem Zeilenumbruch: Unterkante der Rahmen auf der gewählten Seite des Bereichs `ax0..ax1`, die die
/// Zeile `y..y+h` berühren (links = Rahmen, deren Mitte links der Bereichsmitte liegt). Ohne solche Rahmen `y`.
pub(super) fn clear_below(excl: &[Excl], ax0: f32, ax1: f32, y: f32, h: f32, clear: BreakClear) -> f32 {
    let mid = (ax0 + ax1) / 2.0;
    let mut out = y;
    for e in excl {
        if e.wrap == Wrap::Through || e.r.right() <= ax0 || e.r.x >= ax1 || e.r.bottom() <= y + 0.01 || e.r.y >= y + h.max(0.5) {
            continue;
        }
        let left = e.r.x + e.r.w / 2.0 < mid;
        let hit = match clear {
            BreakClear::None => false,
            BreakClear::Left => left,
            BreakClear::Right => !left,
            BreakClear::All => true,
        };
        if hit {
            out = out.max(e.r.bottom());
        }
    }
    out
}

/// Von einem Rahmen gesperrte Fläche (samt Abstand) und Art des Umlaufs.
#[derive(Clone, Debug)]
pub(super) struct Excl {
    pub r: Rect,
    pub wrap: Wrap,
    /// Gilt nur für den Absatz (Story, Block), an dem der Rahmen verankert ist („Umlauf nur erster Absatz“).
    pub para: Option<(u32, usize)>,
    /// Umlauf an der Kontur: Zeilenstreifen (relativ zum Rahmen `cr`), Abstände links, rechts, oben, unten und
    /// „nur außen“.
    pub shape: Option<(std::sync::Arc<crate::ownwrite::frames::ContourRows>, Rect, [f32; 4], bool)>,
}

/// Gesperrte x-Bereiche einer Sperrfläche im Bereich `ax0..ax1` auf Höhe `y..y+h` (Kontur: je Zeile).
fn blocked_x(e: &Excl, ax0: f32, ax1: f32, y: f32, h: f32) -> Vec<(f32, f32)> {
    if e.r.right() <= ax0 || e.r.x >= ax1 {
        return Vec::new();
    }
    let spans: Vec<(f32, f32)> = match &e.shape {
        Some((rows, cr, m, outside)) if e.wrap != Wrap::None => {
            let n = rows.len().max(1) as f32;
            let (y0, y1) = (y - m[3], y + h.max(0.0) + m[2]);
            let mut v = Vec::new();
            for (j, row) in rows.iter().enumerate() {
                let (ry0, ry1) = (cr.y + cr.h * j as f32 / n, cr.y + cr.h * (j + 1) as f32 / n);
                if ry1 <= y0 + 0.01 || ry0 >= y1 - 0.01 {
                    continue;
                }
                for &(a, b) in row {
                    v.push((cr.x + a * cr.w - m[0], cr.x + b * cr.w + m[1]));
                }
            }
            let v = crate::ownwrite::frames::merge_spans(v);
            if *outside && !v.is_empty() {
                vec![(v[0].0, v.iter().map(|s| s.1).fold(f32::MIN, f32::max))]
            } else {
                v
            }
        }
        _ => vec![(e.r.x, e.r.right())],
    };
    if spans.is_empty() {
        return spans;
    }
    let lo = spans.iter().map(|s| s.0).fold(f32::MAX, f32::min);
    let hi = spans.iter().map(|s| s.1).fold(f32::MIN, f32::max);
    if hi <= ax0 || lo >= ax1 {
        return Vec::new();
    }
    match e.wrap {
        Wrap::None => vec![(ax0, ax1)],
        Wrap::Before => vec![(lo, ax1)],
        Wrap::After => vec![(ax0, hi)],
        _ => spans,
    }
}

/// Freie Abschnitte von `ax0..ax1` auf Höhe `y..y+h`.
pub(super) fn free(excl: &[Excl], ax0: f32, ax1: f32, y: f32, h: f32) -> Vec<(f32, f32)> {
    let mut iv = vec![(ax0, ax1)];
    for e in excl {
        if e.r.y >= y + h - 0.01 || e.r.bottom() <= y + 0.01 {
            continue;
        }
        for (b0, b1) in blocked_x(e, ax0, ax1, y, h) {
            let mut out = Vec::with_capacity(iv.len() + 1);
            for (a, b) in iv {
                if b1 <= a || b0 >= b {
                    out.push((a, b));
                    continue;
                }
                if b0 > a {
                    out.push((a, b0));
                }
                if b1 < b {
                    out.push((b1, b));
                }
            }
            iv = out;
        }
    }
    let min = 20.0f32.min(ax1 - ax0 - 0.01);
    iv.retain(|(a, b)| b - a >= min);
    iv
}

/// Nächste y-Position unterhalb von Sperrflächen, die `y..y+h` treffen.
fn next_free_y(excl: &[Excl], ax0: f32, ax1: f32, y: f32, h: f32) -> Option<f32> {
    excl.iter().filter(|e| !(e.r.y >= y + h - 0.01 || e.r.bottom() <= y + 0.01) && !blocked_x(e, ax0, ax1, y, h).is_empty()).map(|e| e.r.bottom()).filter(|b| *b > y).min_by(|a, b| a.total_cmp(b))
}

/// Offener Absatzkasten (Hintergrund/Umrandung) im aktuellen Bereich.
#[derive(Clone, Debug)]
pub(super) struct Deco {
    pub bg: u32,
    pub fill: Fill,
    pub bd: Borders,
    pub il: f32,
    pub ir: f32,
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    /// Oberkante zeichnen; im Bereich schon etwas gesetzt; Index im Hintergrund für die Fläche.
    pub top: bool,
    pub used: bool,
    pub idx: usize,
    /// Mit dem nächsten Absatz verbinden (Eigenschaft des Absatzes, der den Kasten eröffnet).
    pub merge: bool,
}

/// Innenabstände eines Kastens (links, rechts, oben, unten) samt Linienbreiten.
pub(super) fn insets(bd: &Borders) -> [f32; 4] {
    let p = bd.pad.map(|v| fin(v, 0.0).clamp(0.0, 1000.0));
    let w = |b: &Border| if b.visible() { fin(b.w, 0.0).clamp(0.0, 100.0) } else { 0.0 };
    [w(&bd.l) + p[0], w(&bd.r) + p[1], w(&bd.t) + p[2], w(&bd.b) + p[3]]
}

/// Schatten eines Kastens (Umrandung mit Schattenversatz): versetzte Fläche hinter dem Kasten.
pub(super) fn box_shadow(out: &mut Vec<Item>, at: usize, r: Rect, bd: &Borders, filled: bool) {
    let d = fin(bd.shadow, 0.0).clamp(0.0, 200.0);
    if d <= 0.0 || !(bd.any() || filled) || r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let color = if bd.shadow_color >> 24 == 0 { 0xFF808080 } else { bd.shadow_color };
    let i = at.min(out.len());
    // nur der sichtbare Rand rechts und unten (der Kasten selbst kann durchsichtig sein)
    out.insert(i, Item::Fill { r: Rect::new(r.right(), r.y + d, d, r.h), color });
    out.insert(i, Item::Fill { r: Rect::new(r.x + d, r.bottom(), (r.w - d).max(0.0), d), color });
}

/// Linien eines Kastens als Strokes (innen an den Kanten).
pub(super) fn box_strokes(out: &mut Vec<Item>, r: Rect, bd: &Borders, top: bool, bottom: bool) {
    let st = |out: &mut Vec<Item>, b: &Border, x0: f32, y0: f32, x1: f32, y1: f32| {
        if b.visible() {
            out.push(Item::Stroke { x0, y0, x1, y1, w: b.w, color: b.color, style: b.style });
        }
    };
    st(out, &bd.l, r.x + bd.l.w / 2.0, r.y, r.x + bd.l.w / 2.0, r.bottom());
    st(out, &bd.r, r.right() - bd.r.w / 2.0, r.y, r.right() - bd.r.w / 2.0, r.bottom());
    if top {
        st(out, &bd.t, r.x, r.y + bd.t.w / 2.0, r.right(), r.y + bd.t.w / 2.0);
    }
    if bottom {
        st(out, &bd.b, r.x, r.bottom() - bd.b.w / 2.0, r.right(), r.bottom() - bd.b.w / 2.0);
    }
}

/// Zustand eines Textflusses.
#[derive(Clone, Debug)]
pub(super) struct Flow {
    /// Wurzel-Story für `Line::root`, Tiefe für Regionen.
    pub root: u32,
    pub depth: u16,
    pub paged: bool,
    pub page: usize,
    pub col: usize,
    /// Bereich ohne Bereichseinzug.
    pub base_x: f32,
    pub base_w: f32,
    pub x: f32,
    pub w: f32,
    pub top: f32,
    pub y: f32,
    pub bottom: f32,
    /// Im aktuellen Bereich noch nichts gesetzt; Anfang des Dokuments.
    pub fresh: bool,
    pub doc_start: bool,
    pub sink: Sink,
    pub excl: Vec<Excl>,
    pub prev_after: f32,
    pub prev_style: Option<String>,
    pub prev_nss: bool,
    /// Umbruch nach dem vorigen Absatz.
    pub pending: Break,
    pub deco: Option<Deco>,
    /// Aktueller Bereich (Section), seine Einzüge und offene Hintergrundfläche (Farbe, y, Index).
    pub sec: u32,
    pub sec_ind: (f32, f32),
    pub sec_bg: Option<(Fill, f32, usize)>,
    /// Höhe der Fußnoten in der aktuellen Spalte.
    pub note_h: f32,
    pub page_no: u32,
    pub page_label: String,
    /// Dunkler Hintergrund (automatische Schrift weiß).
    pub dark: bool,
    /// Notenzeichen vor dem ersten Absatz (Noten-ID).
    pub note_label: Option<u32>,
    /// Endnote: Flächen je Seite sammeln (ID, Story, (Seite, Rechteck)).
    pub track: Option<(u32, u32, Vec<(usize, Rect)>)>,
    /// Unterkante von Rahmen (für die Höhe ungepagter Flüsse).
    pub max_y: f32,
    /// Textrichtung der Umgebung (Seite, Bereich, Zelle): rechts nach links; Richtung des aktuellen Bereichs.
    pub rtl: bool,
    pub sec_rtl: Option<bool>,
    /// Fortsetzung (verkettete Rahmen): Block und Zeichen, ab dem gesetzt wird.
    pub cont: Option<(usize, usize)>,
    /// Senkrechte Schreibrichtung des aktuellen Bereichs (`Section::dir`), gilt für Absätze „aus der Umgebung“.
    pub vert_env: bool,
    /// In einer senkrechten Gruppe (schon gedreht): Absätze normal setzen.
    pub no_vert: bool,
}

impl Flow {
    /// Unbegrenzter Kasten der Breite `w` ab (0, 0).
    pub(super) fn unpaged(root: u32, depth: u16, w: f32, dark: bool, page_no: u32, page_label: &str) -> Flow {
        let w = fin(w, 20.0).max(20.0);
        Flow {
            root,
            depth,
            paged: false,
            page: 0,
            col: 0,
            base_x: 0.0,
            base_w: w,
            x: 0.0,
            w,
            top: 0.0,
            y: 0.0,
            bottom: BIG,
            fresh: true,
            doc_start: true,
            sink: Sink::default(),
            excl: Vec::new(),
            prev_after: 0.0,
            prev_style: None,
            prev_nss: false,
            pending: Break::None,
            deco: None,
            sec: 0,
            sec_ind: (0.0, 0.0),
            sec_bg: None,
            note_h: 0.0,
            page_no,
            page_label: page_label.to_string(),
            dark,
            note_label: None,
            track: None,
            max_y: 0.0,
            rtl: false,
            sec_rtl: None,
            cont: None,
            vert_env: false,
            no_vert: false,
        }
    }
    /// Haupttextfluss über Seiten.
    pub(super) fn paged() -> Flow {
        Flow { paged: true, ..Flow::unpaged(BODY, 0, 20.0, false, 1, "1") }
    }
}

/// Bezugsflächen für die Lage eines Rahmens.
#[derive(Clone, Debug)]
pub(super) struct FrameRef {
    /// Absatzbereich: x, Breite, Oberkante.
    pub ax: f32,
    pub aw: f32,
    pub ay: f32,
    /// Zeichen: x, Zeilenoberkante, Zeilenhöhe.
    pub chr: Option<(f32, f32, f32)>,
    /// Als Zeichen: x und Grundlinie.
    pub inline: Option<(f32, f32)>,
    /// Seite und Seitentextbereich (nur im Haupttext).
    pub page: Option<(Rect, Rect)>,
    pub depth: u16,
    pub pno: u32,
    pub plabel: String,
}

/// Spaltenlagen (x relativ, Breite) für `n` Spalten in Breite `w`.
pub(super) fn col_widths(w: f32, n: usize, gap: f32, props: &[f32]) -> Vec<(f32, f32)> {
    let n = n.max(1);
    let mut gap = fin(gap, 0.0).max(0.0);
    if n > 1 && gap * (n - 1) as f32 > w - 20.0 * n as f32 {
        gap = ((w - 20.0 * n as f32) / (n - 1) as f32).max(0.0);
    }
    let avail = (w - gap * (n - 1) as f32).max(1.0);
    let ok = props.len() == n && props.iter().all(|v| v.is_finite() && *v > 0.0);
    let sum: f32 = if ok { props.iter().sum() } else { n as f32 };
    let mut x = 0.0;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let cw = (avail * if ok { props[i] } else { 1.0 } / sum).max(20.0);
        out.push((x, cw));
        x += cw + gap;
    }
    out
}

/// Schnittstellen eines ungepagten Inhalts der Höhe `th` (sortiert, ohne 0).
pub(super) fn cands_of(sk: &Sink, th: f32) -> Vec<f32> {
    let mut c: Vec<f32> = sk.breaks.iter().copied().filter(|v| v.is_finite() && *v > 0.01 && *v < th - 0.01).collect();
    c.push(th);
    c.sort_by(|a, b| a.total_cmp(b));
    c.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    c
}

/// Spaltenenden bei Höhe `h` ab `start` (höchstens `n`).
pub(super) fn greedy(cands: &[f32], start: f32, n: usize, h: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut pos = start;
    for _ in 0..n {
        let lim = pos + h + 0.01;
        match cands.iter().copied().filter(|c| *c > pos + 0.001 && *c <= lim).last() {
            Some(c) => pos = c,
            None => break,
        }
        out.push(pos);
        if pos >= cands.last().copied().unwrap_or(0.0) - 0.01 {
            break;
        }
    }
    out
}

/// Kleinste Spaltenhöhe, mit der `n` Spalten den Inhalt ab `start` aufnehmen.
pub(super) fn balance(cands: &[f32], start: f32, n: usize) -> f32 {
    let th = cands.last().copied().unwrap_or(start);
    let rest = (th - start).max(0.0);
    let ok = |h: f32| greedy(cands, start, n, h).last().is_some_and(|l| *l >= th - 0.01);
    let (mut lo, mut hi) = (rest / n.max(1) as f32, rest);
    if ok(lo) {
        return lo;
    }
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if ok(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

fn label_hash(list: Option<&crate::ownwrite::numbering::ListLabel>, note: &Option<(String, String)>, dark: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Some(l) = list {
        l.text.hash(&mut h);
        l.level.label_at.to_bits().hash(&mut h);
        l.level.text_at.to_bits().hash(&mut h);
        (l.level.align as u8).hash(&mut h);
        (l.level.follow as u8).hash(&mut h);
        l.level.char_style.hash(&mut h);
        l.level.color.hash(&mut h);
        l.level.rel_size.to_bits().hash(&mut h);
        l.level.image.hash(&mut h);
        l.level.tab_at.to_bits().hash(&mut h);
    }
    note.hash(&mut h);
    dark.hash(&mut h);
    h.finish()
}

/// Zeilenraster (Textgitter oder Registerhaltigkeit): Oberkante, Zeilenabstand, Grundlinie in einer Rasterzeile,
/// Zeichenzelle (0 = keine).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LineGrid {
    pub top: f32,
    pub pitch: f32,
    pub base: f32,
    pub cell: f32,
}

impl LineGrid {
    /// Nächste Rasterlinie ab `y`.
    pub(super) fn snap_y(&self, y: f32) -> f32 {
        if y <= self.top {
            return self.top;
        }
        let k = ((y - self.top) / self.pitch - 1e-3).ceil().min(1.0e6);
        self.top + k * self.pitch
    }
    /// Zeilen auf ganze Rasterzeilen bringen; die Grundlinie steht wie in der Referenzzeile.
    pub(super) fn snap_lines(&self, lines: &[PLine]) -> Vec<PLine> {
        lines
            .iter()
            .map(|l| {
                let mut l = l.clone();
                let n = (l.h / self.pitch - 1e-3).ceil().clamp(1.0, 1000.0);
                let h = n * self.pitch;
                l.base = (h - (self.pitch - self.base)).clamp(1.0, h);
                l.h = h;
                l
            })
            .collect()
    }
}

/// Einstellungen und Zeilen eines Absatzes bei einer Bereichsbreite (so im Zwischenspeicher abgelegt).
#[derive(Debug)]
pub(super) struct Setup {
    pub fmt: ParaFmt,
    /// Innenabstände des Kastens (links, rechts, oben, unten).
    pub ins: [f32; 4],
    pub boxed: bool,
    pub dark: bool,
    pub g: Geo,
    pub lines: Arc<Vec<PLine>>,
}

/// Einstellungen eines Absatzes samt Messung (nur, wenn neu umbrochen wurde).
struct ParaSetup {
    st: Arc<Setup>,
    prep: Option<Prep>,
}

impl std::ops::Deref for ParaSetup {
    type Target = Setup;
    fn deref(&self) -> &Setup {
        &self.st
    }
}

impl<'a> Pass<'a> {
    // ------------------------------------------------------------ Bereiche und Seitenwechsel

    /// Setzt den Bereich auf die aktuelle Spalte der aktuellen Seite.
    pub(super) fn set_area(&self, fl: &mut Flow) {
        let Some(pb) = self.pages.get(fl.page) else { return };
        let c = pb.page.cols.get(fl.col).copied().unwrap_or(pb.page.body);
        fl.base_x = c.x;
        fl.base_w = c.w;
        fl.x = c.x + fl.sec_ind.0;
        fl.w = (c.w - fl.sec_ind.0 - fl.sec_ind.1).max(20.0);
        fl.top = c.y;
        fl.y = c.y;
        fl.note_h = pb.note_h.get(fl.col).copied().unwrap_or(0.0);
        fl.bottom = pb.col_bottom.get(fl.col).copied().unwrap_or(c.bottom()) - fl.note_h;
        fl.fresh = true;
        fl.page_no = pb.page.number;
        fl.page_label = pb.page.label.clone();
        if fl.paged {
            fl.rtl = fl.sec_rtl.unwrap_or(pb.props.dir == TextDir::Rtl);
        }
    }

    /// Betritt Seite `idx` (Spalte 0).
    pub(super) fn enter_page(&self, fl: &mut Flow, idx: usize) {
        fl.page = idx;
        fl.col = 0;
        fl.excl = self.pages.get(idx).map(|p| p.excl.clone()).unwrap_or_default();
        self.set_area(fl);
    }

    /// Übergibt das Gesammelte an die aktuelle Seite.
    pub(super) fn flush(&mut self, fl: &mut Flow) {
        let sk = std::mem::take(&mut fl.sink);
        if let Some(pb) = self.pages.get_mut(fl.page) {
            pb.sink.append(sk);
        }
    }

    /// Nächste Spalte bzw. Seite (`Break::Page` erzwingt eine neue Seite).
    pub(super) fn advance(&mut self, fl: &mut Flow, kind: Break, style: &str, restart: u32) {
        if !fl.paged {
            return;
        }
        // Weblayout: keine Seitenumbrüche
        if self.cx.web.is_some() && kind == Break::Page {
            return;
        }
        self.close_frag(fl);
        let ncols = self.pages.get(fl.page).map_or(1, |p| p.page.cols.len());
        if kind != Break::Page && fl.col + 1 < ncols {
            fl.col += 1;
            self.set_area(fl);
            self.open_frag(fl);
            return;
        }
        let next = if style.is_empty() { self.next_style(fl.page) } else { style.to_string() };
        self.flush(fl);
        if self.new_page(&next, restart) {
            let idx = self.pages.len() - 1;
            self.enter_page(fl, idx);
            self.place_carry(fl);
        } else {
            // Höchstzahl erreicht: auf der letzten Seite weiter (überstehend)
            fl.bottom = BIG;
        }
        self.open_frag(fl);
    }

    /// Seitenumbruch vor einem Block (am Dokumentanfang bzw. auf leerer Seite nur die Vorlage wechseln).
    pub(super) fn page_break(&mut self, fl: &mut Flow, style: &str, number: u32) {
        if !fl.paged || self.cx.web.is_some() {
            return;
        }
        let empty = self.pages.get(fl.page).is_some_and(|p| !p.has_body) && fl.col == 0 && fl.fresh && fl.page + 1 == self.pages.len();
        if fl.doc_start || empty {
            let cur = self.pages.get(fl.page).map(|p| p.page.style.clone()).unwrap_or_default();
            let want = if style.is_empty() { cur.clone() } else { style.to_string() };
            if want != cur || number > 0 {
                let restart = if number > 0 { number } else { self.pages.get(fl.page).map_or(1, |p| p.page.number) };
                self.pages.pop();
                self.new_page(&want, restart);
                let idx = self.pages.len().saturating_sub(1);
                self.enter_page(fl, idx);
            }
            return;
        }
        self.advance(fl, Break::Page, style, number);
    }

    /// Spaltenumbruch vor einem Block.
    pub(super) fn col_break(&mut self, fl: &mut Flow) {
        if fl.paged && !fl.doc_start && self.cx.web.is_none() {
            self.advance(fl, Break::Column, "", 0);
        }
    }

    /// Schließt offene Kästen/Bereichsflächen am Ende eines Bereichs (ohne Unterkante).
    fn close_frag(&mut self, fl: &mut Flow) {
        if let Some(d) = fl.deco.clone() {
            if d.used {
                emit_deco(&mut fl.sink, &d, fl.y, false);
            }
        }
        if let Some((c, y0, idx)) = fl.sec_bg.clone() {
            if fl.y > y0 + 0.01 {
                let r = Rect::new(fl.x, y0, fl.w, fl.y - y0);
                let i = idx.min(fl.sink.back.len());
                if let Some(it) = Item::area(r, 0, &c) {
                    fl.sink.back.insert(i, it);
                }
            }
        }
    }

    /// Öffnet Kästen/Bereichsflächen im neuen Bereich wieder.
    fn open_frag(&mut self, fl: &mut Flow) {
        if let Some(d) = fl.deco.as_mut() {
            let top = d.top && !d.used;
            d.x0 = fl.x + d.il;
            d.x1 = fl.x + fl.w - d.ir;
            d.y0 = fl.y;
            d.top = top;
            d.used = false;
            d.idx = fl.sink.back.len();
            if top {
                fl.y += insets(&d.bd)[2];
            }
        }
        if let Some(sb) = fl.sec_bg.as_mut() {
            sb.1 = fl.y;
            sb.2 = fl.sink.back.len();
        }
    }

    /// Schließt den offenen Absatzkasten (mit Unterkante und unterem Innenabstand).
    pub(super) fn end_deco(&mut self, fl: &mut Flow) {
        if let Some(d) = fl.deco.take() {
            fl.y += insets(&d.bd)[3];
            emit_deco(&mut fl.sink, &d, fl.y, true);
        }
    }

    // ------------------------------------------------------------ Blöcke

    /// Setzt die Blöcke `r0..r1` der Story `s`.
    pub(super) fn place_blocks(&mut self, fl: &mut Flow, s: u32, r0: usize, r1: usize) {
        let doc = self.doc;
        let st = doc.story(s);
        let r1 = r1.min(st.blocks.len());
        let mut b = r0;
        while b < r1 {
            let sec = st.blocks[b].sec();
            if sec != 0 && sec != fl.sec {
                let mut e = b + 1;
                while e < r1 && st.blocks[e].sec() == sec {
                    e += 1;
                }
                if let Some(sd) = doc.sections.get(&sec) {
                    if !crate::ownwrite::fields::section_hidden(doc, self.nums, self.cx, sd, Pos::new(s, b, 0)) || self.cx.show_hidden {
                        self.place_section(fl, s, b, e, sec, sd);
                    }
                    b = e;
                    continue;
                }
            }
            if !self.cx.show_hidden && st.blocks[b].as_para().is_some_and(|p| p.runs.iter().any(|r| matches!(r.a.inl, Some(Inline::Field(Field::HiddenPara { .. }))))) && crate::ownwrite::fields::para_hidden(doc, self.nums, self.cx, s, b) {
                b += 1;
                continue;
            }
            if let Block::Para(p) = &st.blocks[b] {
                if self.is_vertical(fl, p) {
                    let sec0 = st.blocks[b].sec();
                    let mut e = b + 1;
                    while e < r1 && st.blocks[e].sec() == sec0 && matches!(&st.blocks[e], Block::Para(q) if self.is_vertical(fl, q)) {
                        e += 1;
                    }
                    self.place_vertical(fl, s, b, e);
                    b = e;
                    continue;
                }
            }
            let keep = match &st.blocks[b] {
                Block::Para(p) => self.place_para(fl, s, b, p),
                Block::Table(t) => {
                    let k = self.place_table(fl, s, b, t);
                    fl.doc_start = false;
                    k
                }
            };
            if !fl.paged && !keep {
                fl.sink.breaks.push(fl.y);
            }
            b += 1;
        }
    }

    /// Ist der Absatz senkrecht zu setzen (oben nach unten)? Nur im Haupttext über Seiten; Absatz, Bereich oder
    /// Seitenvorlage können die Richtung vorgeben.
    fn is_vertical(&self, fl: &Flow, p: &Para) -> bool {
        if fl.no_vert || !fl.paged || self.cx.web.is_some() {
            return false;
        }
        let page_vert = self.pages.get(fl.page).is_some_and(|pb| pb.props.dir.vertical());
        match self.doc.styles.para_fmt(p).dir {
            TextDir::Ttb => true,
            TextDir::Inherit => fl.vert_env || page_vert,
            _ => false,
        }
    }

    /// Senkrechte Schreibrichtung: die Absätze `b..e` werden ungedreht in Spaltenlänge der Seite gesetzt (Zeilen =
    /// Spalten), auf Seitenbreite verteilt und als um 90° gedrehte Gruppe auf die Seite gestellt. Die erste Zeile steht
    /// ganz rechts, die folgenden links davon. Was nicht auf eine Seite passt, geht auf die nächste Seite.
    fn place_vertical(&mut self, fl: &mut Flow, s: u32, b: usize, e: usize) {
        if !fl.fresh {
            self.advance(fl, Break::Page, "", 0);
        }
        let hb = (fl.bottom - fl.y).clamp(40.0, 20000.0);
        let mut sub = Flow::unpaged(fl.root, fl.depth, hb, fl.dark, fl.page_no, &fl.page_label);
        sub.no_vert = true;
        sub.sec = fl.sec;
        sub.rtl = false;
        sub.doc_start = true;
        self.place_blocks(&mut sub, s, b, e);
        self.end_deco(&mut sub);
        fl.prev_after = 0.0;
        fl.prev_style = None;
        fl.prev_nss = false;
        let th = sub.y.max(sub.max_y);
        let mut sink = std::mem::take(&mut sub.sink);
        let cands = cands_of(&sink, th);
        let mut start = 0.0f32;
        let mut guard = 0;
        while start < th - 0.01 && guard < 10_000 {
            guard += 1;
            let avail = fl.w.max(20.0);
            let cut = if th - start <= avail + 0.01 {
                th
            } else {
                cands.iter().copied().filter(|c| *c > start + 0.001 && *c <= start + avail + 0.01).last().or_else(|| cands.iter().copied().find(|c| *c > start + 0.001)).unwrap_or(th)
            };
            let (mut part, rest) = std::mem::take(&mut sink).split(cut);
            sink = rest;
            let used = (cut - start).max(1.0);
            part.translate(0.0, -start);
            // gedrehte Fläche: rechtsbündig im Textbereich, Spaltenlänge = Höhe des Textbereichs
            let x0 = fl.x + fl.w - used;
            let (cx, cy) = (x0 + used / 2.0, fl.y + hb / 2.0);
            part.translate(cx - hb / 2.0, cy - used / 2.0);
            part.regions.clear();
            part.grids.clear();
            let notes = std::mem::take(&mut part.notes);
            part.breaks.clear();
            fl.sink.main.push(Item::RotStart { deg: 90.0, cx, cy, story: s });
            fl.sink.main.push(Item::ClipStart(Rect::new(cx - hb / 2.0, cy - used / 2.0, hb, used)));
            fl.sink.main.append(&mut part.back);
            fl.sink.main.append(&mut part.main);
            fl.sink.main.append(&mut part.front);
            fl.sink.main.push(Item::ClipEnd);
            fl.sink.main.push(Item::RotEnd);
            if let Some(pb) = self.pages.get_mut(fl.page) {
                pb.has_body = true;
            }
            fl.fresh = false;
            fl.doc_start = false;
            fl.y += hb;
            self.line_bot = fl.y;
            for (_, id) in notes {
                self.add_note(fl, id);
            }
            start = cut;
            if start < th - 0.01 {
                self.advance(fl, Break::Page, "", 0);
                if (fl.bottom - fl.y) < hb - 0.5 {
                    // Seite mit anderer Höhe: Rest trotzdem in der alten Spaltenlänge setzen
                    fl.bottom = fl.y + hb;
                }
            }
        }
    }

    /// Bereich (Section): Einzüge, Hintergrund, ggf. ausgeglichene Spalten.
    fn place_section(&mut self, fl: &mut Flow, s: u32, b: usize, e: usize, sec: u32, sd: &Section) {
        self.end_deco(fl);
        let old = (fl.sec, fl.sec_ind, fl.sec_bg.clone());
        let old_dir = (fl.rtl, fl.sec_rtl);
        let old_vert = fl.vert_env;
        if sd.dir != TextDir::Inherit {
            fl.rtl = sd.dir.rtl(fl.rtl);
            fl.sec_rtl = Some(fl.rtl);
            fl.vert_env = sd.dir.vertical();
        }
        fl.sec = sec;
        fl.sec_ind = (old.1 .0 + fin(sd.indent_l, 0.0).clamp(-1000.0, 1000.0), old.1 .1 + fin(sd.indent_r, 0.0).clamp(-1000.0, 1000.0));
        fl.x = fl.base_x + fl.sec_ind.0;
        fl.w = (fl.base_w - fl.sec_ind.0 - fl.sec_ind.1).max(20.0);
        fl.sec_bg = Some(Fill::eff(sd.bg, &sd.fill)).filter(|x| !x.is_empty()).map(|x| (x, fl.y, fl.sink.back.len()));
        let collect = sd.foot_end || sd.end_end;
        if collect {
            self.collect.push((sec, sd.foot_end, sd.end_end, Vec::new()));
        }
        if sd.cols.n > 1 {
            self.section_cols(fl, s, b, e, sd);
        } else {
            self.place_blocks(fl, s, b, e);
        }
        self.end_deco(fl);
        // gesammelte Noten am Ende des Bereichs (Fußnoten vor Endnoten, je in Reihenfolge der Anker)
        if collect {
            if let Some((_, _, _, ids)) = self.collect.pop() {
                let (mut foot, end): (Vec<u32>, Vec<u32>) = ids.into_iter().partition(|id| self.doc.notes.get(id).is_some_and(|n| !n.end));
                foot.extend(end);
                if !foot.is_empty() {
                    let sep = Rect::new(fl.x, fl.y + 4.0, fl.w * 0.25, 0.0);
                    fl.sink.main.push(Item::Stroke { x0: sep.x, y0: sep.y, x1: sep.x + sep.w, y1: sep.y, w: 0.5, color: 0xFF000000, style: BorderStyle::Solid });
                    fl.y += 8.0;
                    self.place_note_list(fl, &foot);
                }
            }
        }
        if let Some((c, y0, idx)) = fl.sec_bg.take() {
            if fl.y > y0 + 0.01 {
                let i = idx.min(fl.sink.back.len());
                if let Some(it) = Item::area(Rect::new(fl.x, y0, fl.w, fl.y - y0), 0, &c) {
                    fl.sink.back.insert(i, it);
                }
            }
        }
        fl.sec = old.0;
        fl.sec_ind = old.1;
        (fl.rtl, fl.sec_rtl) = old_dir;
        fl.vert_env = old_vert;
        fl.sec_bg = old.2.map(|(c, _, _)| (c, fl.y, fl.sink.back.len()));
        fl.x = fl.base_x + fl.sec_ind.0;
        fl.w = (fl.base_w - fl.sec_ind.0 - fl.sec_ind.1).max(20.0);
    }

    /// Bereich mit Spalten: ungepagt in Spaltenbreite setzen, dann ausgeglichen auf Spalten (und Seiten) verteilen.
    fn section_cols(&mut self, fl: &mut Flow, s: u32, b: usize, e: usize, sd: &Section) {
        let n = (sd.cols.n as usize).clamp(2, 32);
        let ws = col_widths(fl.w, n, sd.cols.gap, &sd.cols.widths);
        let cw = ws.iter().map(|c| c.1).fold(BIG, f32::min);
        let mut sub = Flow::unpaged(fl.root, fl.depth, cw, fl.dark, fl.page_no, &fl.page_label);
        sub.sec = fl.sec;
        sub.rtl = fl.rtl;
        sub.prev_after = fl.prev_after;
        sub.prev_style = fl.prev_style.clone();
        sub.prev_nss = fl.prev_nss;
        sub.doc_start = fl.doc_start || !fl.fresh || !fl.paged;
        self.place_blocks(&mut sub, s, b, e);
        self.end_deco(&mut sub);
        fl.prev_after = sub.prev_after;
        fl.prev_style = sub.prev_style.clone();
        fl.prev_nss = sub.prev_nss;
        let th = sub.y.max(sub.max_y);
        let mut sink = std::mem::take(&mut sub.sink);
        let cands = cands_of(&sink, th);
        let mut start = 0.0f32;
        let mut guard = 0;
        while start < th - 0.01 && guard < 10_000 {
            guard += 1;
            let avail = if fl.paged { fl.bottom - fl.y } else { BIG };
            let need = balance(&cands, start, n);
            let (hh, mut cuts) = if need <= avail + 0.01 { (need, greedy(&cands, start, n, need)) } else { (avail, greedy(&cands, start, n, avail.max(0.0))) };
            if cuts.is_empty() {
                if fl.paged && !fl.fresh {
                    self.advance(fl, Break::Column, "", 0);
                    continue;
                }
                // Nichts passt in eine frische Spalte: nächste Schnittstelle erzwingen
                match cands.iter().copied().find(|c| *c > start + 0.001) {
                    Some(c) => cuts.push(c),
                    None => break,
                }
            }
            let mut cs = start;
            let mut maxh = 0.0f32;
            let mut used = 0;
            for (i, ce) in cuts.iter().copied().enumerate() {
                if ce <= cs + 0.001 {
                    continue;
                }
                let (mut part, rest) = std::mem::take(&mut sink).split(ce);
                sink = rest;
                part.translate(fl.x + ws[i].0, fl.y - cs);
                self.merge(fl, part, None);
                maxh = maxh.max(ce - cs);
                cs = ce;
                used = i + 1;
            }
            if sd.cols.sep.visible() {
                for i in 0..used.saturating_sub(1) {
                    let x = fl.x + ws[i].0 + ws[i].1 + (ws[i + 1].0 - ws[i].0 - ws[i].1) / 2.0;
                    let (sy0, sy1) = sd.cols.sep_span(fl.y, fl.y + hh.min(maxh.max(1.0)));
                    fl.sink.back.push(Item::Stroke { x0: x, y0: sy0, x1: x, y1: sy1, w: sd.cols.sep.w, color: sd.cols.sep.color, style: sd.cols.sep.style });
                }
            }
            fl.fresh = false;
            if let Some(pb) = self.pages.get_mut(fl.page).filter(|_| fl.paged) {
                pb.has_body = true;
            }
            start = cs;
            if start < th - 0.01 {
                fl.y += hh;
                self.advance(fl, Break::Column, "", 0);
            } else {
                fl.y += maxh;
            }
        }
        fl.doc_start = false;
    }

    /// Übernimmt eine fertige (verschobene) Ausgabe in den Fluss; `clip` beschneidet alles darauf.
    pub(super) fn merge(&mut self, fl: &mut Flow, mut sk: Sink, clip: Option<Rect>) {
        for (dst, src) in [(&mut fl.sink.back, std::mem::take(&mut sk.back)), (&mut fl.sink.main, std::mem::take(&mut sk.main)), (&mut fl.sink.front, std::mem::take(&mut sk.front))] {
            if src.is_empty() {
                continue;
            }
            if let Some(r) = clip {
                dst.push(Item::ClipStart(r));
            }
            dst.extend(src);
            if clip.is_some() {
                dst.push(Item::ClipEnd);
            }
        }
        fl.sink.regions.append(&mut sk.regions);
        fl.sink.grids.append(&mut sk.grids);
        let notes = std::mem::take(&mut sk.notes);
        if fl.paged {
            self.line_bot = fl.y;
            for (_, id) in notes {
                self.add_note(fl, id);
            }
        } else {
            fl.sink.notes.extend(notes);
        }
    }

    // ------------------------------------------------------------ Absätze

    fn prep(&self, fl: &Flow, p: &Para, s: u32, b: usize, fmt: &ParaFmt, dark: bool) -> Prep {
        let (doc, cx, nums) = (self.doc, self.cx, self.nums);
        let (pno, lab) = (fl.page_no, fl.page_label.clone());
        let mut pr = para::prepare(doc, cx, nums, p, s, b, fmt, dark, &mut |f, pos| self.eval_field(f, pos, pno, &lab));
        if let Some(cell) = self.line_grid(fl, fmt).map(|g| g.cell).filter(|c| *c > 0.5) {
            para::snap_chars(&mut pr, cell);
        }
        para::set_dir(&mut pr, fmt.dir.rtl(fl.rtl));
        pr
    }

    /// Zeilenraster für einen Absatz im aktuellen Bereich: Textgitter der Seite (falls „am Raster ausrichten“) oder
    /// Registerhaltigkeit (Seitenvorlage und Absatz). Nur im Haupttext und nicht im Weblayout.
    pub(super) fn line_grid(&self, fl: &Flow, fmt: &ParaFmt) -> Option<LineGrid> {
        if !fl.paged || fl.root != BODY || self.cx.web.is_some() {
            return None;
        }
        let pb = self.pages.get(fl.page)?;
        let p = &pb.props;
        let body = pb.page.body;
        let doc = self.doc;
        let metrics = |name: &str| {
            let cf = doc.styles.para_style_char(name);
            let font = crate::ownwrite::fonts::FontKey::new(&cf.font, cf.bold, cf.italic);
            crate::ownwrite::fonts::metrics(font, fin(cf.size, 12.0).clamp(1.0, 2000.0))
        };
        if p.grid.mode != GridMode::None && fmt.snap_grid {
            let pitch = body.h / p.grid.lines.clamp(1, 500) as f32;
            let (asc, desc) = metrics("Standard");
            let nat = (asc + desc).max(0.1);
            let base = if pitch >= nat { (pitch - nat) / 2.0 + asc } else { asc * pitch / nat };
            let cell = if p.grid.mode == GridMode::Chars { body.w / p.grid.chars.clamp(1, 500) as f32 } else { 0.0 };
            return Some(LineGrid { top: body.y, pitch, base, cell });
        }
        if p.register && fmt.register {
            let name = if doc.styles.para_style(&p.register_style).is_some() { p.register_style.as_str() } else { "Standard" };
            let rf = doc.styles.para_style_fmt(name);
            let (asc, desc) = metrics(name);
            let (pitch, base) = para::spaced(&rf.line_spacing, asc, desc);
            if pitch.is_finite() && pitch >= 1.0 {
                return Some(LineGrid { top: body.y, pitch, base, cell: 0.0 });
            }
        }
        None
    }

    /// Format, Geometrie und Zeilen eines Absatzes bei der aktuellen Bereichsbreite (mit Zwischenspeicher).
    fn para_setup(&mut self, fl: &Flow, s: u32, b: usize, arc: &Arc<Para>, note: Option<u32>) -> ParaSetup {
        let doc = self.doc;
        // bedingte Absatzvorlage: der Absatz wird mit der Vorlage des Zusammenhangs gesetzt
        let cond = super::super::styleops::cond_style(doc, s, arc);
        let cond_para: Option<Para> = cond.as_ref().map(|name| Para { style: name.clone(), ..(**arc).clone() });
        let p: &Para = cond_para.as_ref().unwrap_or(arc);
        let nums = self.nums;
        let list = nums.label(s, b);
        let note = note.and_then(|id| doc.notes.get(&id).map(|n| (nums.note(id), if n.end { doc.set.endnotes.label_style.clone() } else { doc.set.footnotes.label_style.clone() })));
        let dynamic = p.runs.iter().any(|r| matches!(r.a.inl, Some(Inline::Field(_) | Inline::Note(_) | Inline::Frame(_))));
        let gkey = if fl.paged && fl.root == BODY { self.pages.get(fl.page).map(|pb| pb.props.grid.mode != GridMode::None).unwrap_or(false) } else { false };
        let gcell = if gkey { self.line_grid(fl, &doc.styles.para_fmt(p)).map(|g| g.cell.to_bits() as u64).unwrap_or(0) } else { 0 };
        let cond_h = cond.as_ref().map(|c| c.bytes().fold(7u64, |h, x| h.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0);
        let key = (Arc::as_ptr(arc) as usize, fl.w.to_bits(), label_hash(list, &note, fl.dark) ^ gcell.rotate_left(17) ^ cond_h.rotate_left(33) ^ u64::from(fl.rtl).rotate_left(41));
        if !dynamic {
            let gen = self.cache.gen;
            if let Some(e) = self.cache.map.get_mut(&key) {
                if Arc::ptr_eq(&e.para, arc) {
                    e.gen = gen;
                    self.cache.hits += 1;
                    return ParaSetup { st: e.setup.clone(), prep: None };
                }
            }
        }
        let fmt = doc.styles.para_fmt(p);
        let boxed = fmt.bg != 0 || fmt.fill.is_set() || fmt.borders.any();
        let ins = if boxed { insets(&fmt.borders) } else { [0.0; 4] };
        let dark = if fmt.fill.is_set() { is_dark(fmt.fill.approx()) } else if fmt.bg != 0 { is_dark(fmt.bg) } else { fl.dark };
        let w = (fl.w - ins[0] - ins[1]).max(20.0);
        let mut g = para::geo(doc, self.cx, p, &fmt, w, list, note.as_ref().map(|(a, b)| (a.as_str(), b.as_str())), dark);
        g.rtl = fmt.dir.rtl(fl.rtl);
        let pr = self.prep(fl, p, s, b, &fmt, dark);
        let lines = Arc::new(para::break_all(&pr, &g));
        let st = Arc::new(Setup { fmt, ins, boxed, dark, g, lines });
        if !dynamic {
            let gen = self.cache.gen;
            self.cache.map.insert(key, super::engine::CEntry { para: arc.clone(), setup: st.clone(), gen });
        }
        ParaSetup { st, prep: Some(pr) }
    }

    /// Höhe, die ein Block mindestens auf derselben Seite braucht (für „mit dem nächsten zusammenhalten“).
    pub(super) fn next_need(&mut self, fl: &Flow, s: u32, b: usize, depth: u8) -> f32 {
        let doc = self.doc;
        let st = doc.story(s);
        let Some(blk) = st.blocks.get(b) else { return 0.0 };
        if let Some(sd) = doc.sections.get(&blk.sec()) {
            if !self.cx.show_hidden && crate::ownwrite::fields::section_hidden(doc, self.nums, self.cx, sd, Pos::new(s, b, 0)) {
                return 0.0;
            }
        }
        match blk {
            Block::Para(arc) => {
                let ps = self.para_setup(fl, s, b, arc, None);
                let before = fin(ps.fmt.space_before, 0.0).max(0.0) + ps.ins[2];
                if ps.fmt.keep_next && depth < 4 {
                    before + ps.lines.iter().map(|l| l.h).sum::<f32>() + self.next_need(fl, s, b + 1, depth + 1)
                } else {
                    let k = (ps.fmt.orphans.max(1) as usize).min(ps.lines.len());
                    before + ps.lines.iter().take(k).map(|l| l.h).sum::<f32>()
                }
            }
            Block::Table(t) => fin(t.p.space_before, 0.0).max(0.0) + self.table_head_h(fl, t),
        }
    }

    /// Setzt einen Absatz; liefert „mit dem nächsten zusammenhalten“.
    pub(super) fn place_para(&mut self, fl: &mut Flow, s: u32, b: usize, arc: &Arc<Para>) -> bool {
        let r = self.place_para_inner(fl, s, b, arc);
        if fl.excl.iter().any(|e| e.para == Some((s, b))) {
            fl.excl.retain(|e| e.para != Some((s, b)));
        }
        r
    }

    fn place_para_inner(&mut self, fl: &mut Flow, s: u32, b: usize, arc: &Arc<Para>) -> bool {
        let doc = self.doc;
        let p: &Para = arc;
        let note = fl.note_label.take();
        let mut ps = self.para_setup(fl, s, b, arc, note);
        let st0 = ps.st.clone();
        let fmt = &st0.fmt;
        if fl.paged {
            let pend = std::mem::take(&mut fl.pending);
            let w0 = fl.w;
            if fmt.break_before == Break::Page || !fmt.page_style.is_empty() || pend == Break::Page {
                self.page_break(fl, &fmt.page_style, fmt.page_number);
            } else if fmt.break_before == Break::Column || pend == Break::Column {
                self.col_break(fl);
            }
            if (fl.w - w0).abs() > 0.01 || (ps.prep.as_ref().is_some_and(|p| p.page_fields)) {
                ps = self.para_setup(fl, s, b, arc, note);
            }
        }
        let same_box = ps.boxed && fl.deco.as_ref().is_some_and(|d| d.merge && d.bg == fmt.bg && d.fill == fmt.fill && d.bd == fmt.borders && d.il == fmt.indent_left && d.ir == fmt.indent_right);
        let same = fl.prev_style.as_deref() == Some(p.style.as_str());
        let (before, after) = (if fmt.no_space_same && same { 0.0 } else { fin(fmt.space_before, 0.0).max(0.0) }, if fl.prev_nss && same { 0.0 } else { fl.prev_after });
        let gap = if self.cx.collapse_spacing { before.max(after) } else { before + after };
        // Zusammenhalten / mit dem nächsten zusammenhalten
        if fl.paged && !fl.fresh && (fmt.keep_together || fmt.keep_next) {
            let avail = fl.bottom - fl.y;
            let full = fl.bottom - fl.top;
            let own = gap + ps.lines.iter().map(|l| l.h).sum::<f32>() + if same_box { 0.0 } else { ps.ins[2] + ps.ins[3] };
            let need = if fmt.keep_next { own + self.next_need(fl, s, b + 1, 0) } else { own };
            if need > avail + 0.01 && need - gap <= full + 0.01 {
                let w0 = fl.w;
                self.advance(fl, Break::Column, "", 0);
                if (fl.w - w0).abs() > 0.01 || ps.prep.as_ref().is_some_and(|p| p.page_fields) {
                    ps = self.para_setup(fl, s, b, arc, note);
                }
            }
        }
        if !same_box {
            self.end_deco(fl);
        } else if let Some(d) = fl.deco.as_mut() {
            d.merge = fmt.border_merge;
        }
        // Fortsetzung in einem verketteten Rahmen: mitten im Absatz, ohne Abstand davor
        let cont_o = match fl.cont {
            Some((cb, co)) if cb == b => {
                fl.cont = None;
                Some(co)
            }
            _ => None,
        };
        let gap = if (fl.paged && fl.fresh && !fl.doc_start && !self.cx.keep_top_space) || cont_o.is_some() { 0.0 } else { gap };
        fl.y += gap;
        if ps.boxed && !same_box {
            fl.deco = Some(Deco { bg: fmt.bg, fill: fmt.fill.clone(), bd: fmt.borders, il: fmt.indent_left, ir: fmt.indent_right, x0: fl.x + fin(fmt.indent_left, 0.0), x1: fl.x + fl.w - fin(fmt.indent_right, 0.0), y0: fl.y, top: true, used: false, idx: fl.sink.back.len(), merge: fmt.border_merge });
            fl.y += ps.ins[2];
        }
        fl.doc_start = false;
        let (bl, br) = (ps.ins[0], ps.ins[1]);
        let orph = fmt.orphans.max(1) as usize;
        let wid = fmt.widows.max(1) as usize;
        let mut lines = ps.lines.clone();
        let mut li0 = 0usize;
        let mut prep = ps.prep.take();
        if let Some(co) = cont_o.filter(|o| *o > 0) {
            if prep.is_none() {
                prep = Some(self.prep(fl, p, s, b, fmt, ps.dark));
            }
            if let Some(pr) = prep.as_ref() {
                lines = Arc::new(para::break_from(pr, &ps.g, co, 1));
                li0 = 1;
            }
        }
        // Textgitter / Registerhaltigkeit: Zeilen auf das Raster der Seite
        let mut grid = self.line_grid(fl, fmt);
        if let Some(gr) = grid {
            fl.y = gr.snap_y(fl.y);
            lines = Arc::new(gr.snap_lines(&lines));
        }
        let total = lines.len();
        let mut cur_w = ps.g.w;
        let mut g_own: Option<Geo> = None;
        let mut i = 0usize;
        let mut frames_done = false;
        let mut path_b: Option<(usize, usize)> = None;
        let mut guard = 0;
        while i < lines.len() {
            guard += 1;
            if guard > 100_000 {
                break;
            }
            let ox = fl.x + bl;
            if !frames_done {
                frames_done = true;
                self.para_frames(fl, s, b, p, &fmt, ox, cur_w);
            }
            let rem = lines.len() - i;
            let fit = if fl.paged { self.fit_count(fl, &lines[i..]) } else { rem };
            let mut take = fit.min(rem);
            if take < rem {
                if rem - take < wid {
                    take = rem.saturating_sub(wid);
                }
                if li0 + i == 0 && (take < orph || fmt.keep_together) {
                    take = 0;
                }
                if take == 0 && fl.fresh {
                    take = fit.max(1).min(rem);
                }
            }
            for _ in 0..take {
                let l = &lines[i];
                if !fl.excl.is_empty() && self.blocked(fl, ox, cur_w, fl.y, l.h) {
                    path_b = Some((l.start, li0 + i));
                    break;
                }
                self.emit_line(fl, s, b, l, ox, fl.y);
                fl.y += l.h;
                i += 1;
                if !fl.paged {
                    let c = li0 + i;
                    if c < total && c >= orph && total - c >= wid && !fmt.keep_together {
                        fl.sink.breaks.push(fl.y);
                    }
                }
            }
            if path_b.is_some() {
                break;
            }
            if i < lines.len() {
                let pf = prep.as_ref().is_some_and(|p| p.page_fields);
                self.advance(fl, Break::Column, "", 0);
                // neue Seite: deren Raster gilt
                let ng = self.line_grid(fl, fmt);
                if ng != grid {
                    if prep.is_none() {
                        prep = Some(self.prep(fl, p, s, b, fmt, ps.dark));
                    }
                    let raw: Vec<PLine> = match prep.as_ref() {
                        Some(pr) => para::break_from(pr, g_own.as_ref().unwrap_or(&ps.g), lines[i].start, li0 + i),
                        None => Vec::new(),
                    };
                    li0 += i;
                    i = 0;
                    lines = Arc::new(match ng {
                        Some(gr) => gr.snap_lines(&raw),
                        None => raw,
                    });
                    grid = ng;
                    if let Some(gr) = grid {
                        fl.y = gr.snap_y(fl.y);
                    }
                }
                let nw = (fl.w - bl - br).max(20.0);
                if (nw - cur_w).abs() > 0.01 || (pf && li0 + i == 0) {
                    let o = lines[i].start;
                    li0 += i;
                    if (nw - cur_w).abs() > 0.01 {
                        let mut g = para::geo(doc, self.cx, p, fmt, nw, self.nums.label(s, b), None, ps.dark);
                        g.label = ps.g.label.clone();
                        g.rtl = fmt.dir.rtl(fl.rtl);
                        g_own = Some(g);
                    }
                    if pf || prep.is_none() {
                        prep = Some(self.prep(fl, p, s, b, &fmt, ps.dark));
                    }
                    if let Some(pr) = prep.as_ref() {
                        let raw = para::break_from(pr, g_own.as_ref().unwrap_or(&ps.g), o, li0);
                        lines = Arc::new(match grid {
                            Some(gr) => gr.snap_lines(&raw),
                            None => raw,
                        });
                    }
                    i = 0;
                    cur_w = nw;
                }
            }
        }
        if let Some((o, li)) = path_b {
            if prep.is_none() {
                prep = Some(self.prep(fl, p, s, b, &fmt, ps.dark));
            }
            if let Some(pr) = prep.as_ref() {
                self.path_b(fl, s, b, pr, g_own.as_ref().unwrap_or(&ps.g), bl, br, o, li);
            }
        }
        fl.prev_after = fin(fmt.space_after, 0.0).max(0.0);
        if fl.prev_style.as_deref() != Some(p.style.as_str()) {
            fl.prev_style = Some(p.style.clone());
        }
        fl.prev_nss = fmt.no_space_same;
        if fl.paged && fmt.break_after != Break::None {
            fl.pending = fmt.break_after;
        }
        fmt.keep_next
    }

    /// Ist der Textbereich `ox..ox+w` auf Höhe `y..y+h` durch Rahmen eingeengt?
    fn blocked(&self, fl: &Flow, ox: f32, w: f32, y: f32, h: f32) -> bool {
        let iv = free(&fl.excl, ox, ox + w, y, h);
        !(iv.len() == 1 && (iv[0].0 - ox).abs() < 0.01 && (iv[0].1 - (ox + w)).abs() < 0.01)
    }

    /// Wie viele der Zeilen passen ab `fl.y` (samt ihrer Fußnoten)?
    fn fit_count(&mut self, fl: &Flow, lines: &[PLine]) -> usize {
        let mut y = fl.y;
        let mut extra = 0.0;
        let mut seen: Vec<u32> = Vec::new();
        let mut c = 0;
        for l in lines {
            let room = fl.bottom - extra - y - l.h;
            let ex = if l.notes.is_empty() { 0.0 } else { self.notes_extra_split(fl, &l.notes, &mut seen, room) };
            if y + l.h > fl.bottom - extra - ex + 0.01 {
                break;
            }
            y += l.h;
            extra += ex;
            c += 1;
        }
        c
    }

    /// Zeilenweise Satz um Rahmen herum (Pfad B), ab Zeichen `o`, Zeilennummer `li`.
    #[allow(clippy::too_many_arguments)]
    fn path_b(&mut self, fl: &mut Flow, s: u32, b: usize, pr: &Prep, g: &Geo, bl: f32, br: f32, mut o: usize, mut li: usize) {
        let mut last_h = pr.base_h(g);
        let mut guard = 0;
        let mut run = 0u32;
        loop {
            guard += 1;
            if guard > 20_000 {
                break;
            }
            let ox = fl.x + bl;
            let aw = (fl.w - bl - br).max(20.0);
            let mut g2 = g.clone();
            g2.w = aw;
            let ivs = free(&fl.excl, ox, ox + aw, fl.y, last_h);
            if ivs.is_empty() {
                let ny = next_free_y(&fl.excl, ox, ox + aw, fl.y, last_h).unwrap_or(fl.y + last_h).max(fl.y + 1.0);
                if fl.paged && ny + last_h > fl.bottom + 0.01 {
                    self.advance(fl, Break::Column, "", 0);
                    continue;
                }
                fl.y = ny;
                continue;
            }
            let (o0, li0, run0) = (o, li, run);
            let mut pieces: Vec<PLine> = Vec::new();
            let mut done = false;
            let mut clear = BreakClear::None;
            for &(a, bnd) in &ivs {
                let allow = g.hyph_max == 0 || run < g.hyph_max as u32;
                let mut pl = para::line(pr, &g2, o, li, (a - ox, bnd - ox), allow);
                if pl.h > last_h + 0.5 {
                    let iv2 = free(&fl.excl, ox, ox + aw, fl.y, pl.h);
                    if let Some(&(a2, b2)) = iv2.iter().find(|(x0, x1)| *x0 < bnd && *x1 > a) {
                        if a2 > a + 0.01 || b2 < bnd - 0.01 {
                            pl = para::line(pr, &g2, o, li, (a2.max(a) - ox, b2.min(bnd) - ox), allow);
                        }
                    }
                }
                o = pl.end;
                li += 1;
                done = pl.last;
                run = if pl.hyph { run + 1 } else { 0 };
                clear = pl.clear;
                pieces.push(pl);
                // „Leeren“: der Rest dieser Höhe bleibt frei
                if done || clear != BreakClear::None {
                    break;
                }
            }
            let mh = pieces.iter().map(|p| p.h).fold(0.0f32, f32::max);
            let ids: Vec<u32> = pieces.iter().flat_map(|p| p.notes.iter().copied()).collect();
            let ex = if fl.paged && !ids.is_empty() { self.notes_extra_split(fl, &ids, &mut Vec::new(), fl.bottom - fl.y - mh) } else { 0.0 };
            if fl.paged && fl.y + mh > fl.bottom - ex + 0.01 && !fl.fresh {
                o = o0;
                li = li0;
                run = run0;
                self.advance(fl, Break::Column, "", 0);
                continue;
            }
            for pl in &pieces {
                self.emit_line(fl, s, b, pl, ox, fl.y);
            }
            fl.y += mh;
            if clear != BreakClear::None {
                let y1 = clear_below(&fl.excl, ox, ox + aw, fl.y - mh, mh, clear);
                if y1 > fl.y {
                    fl.y = y1;
                }
            }
            last_h = mh.max(1.0);
            if !fl.paged {
                fl.sink.breaks.push(fl.y);
            }
            if done || pieces.is_empty() {
                break;
            }
        }
    }

    /// Gibt eine Zeile aus (Bereichsursprung `ox`, Oberkante `y`) samt Rahmen, Steuerelementen und Noten.
    pub(super) fn emit_line(&mut self, fl: &mut Flow, s: u32, b: usize, pl: &PLine, ox: f32, y: f32) {
        let l = Line {
            story: s,
            b,
            root: fl.root,
            start: pl.start,
            end: pl.end,
            x: ox + pl.lx,
            y,
            w: pl.lw,
            h: pl.h,
            base: y + pl.base,
            xs: pl.xs.iter().map(|x| x + ox).collect(),
            segs: pl
                .segs
                .iter()
                .map(|sg| {
                    let mut sg = sg.clone();
                    sg.x += ox;
                    sg
                })
                .collect(),
            label: pl.label.clone().map(|mut sg| {
                sg.x += ox;
                sg
            }),
            first: pl.first,
            last: pl.last,
        };
        if let Some((_, _, v)) = fl.track.as_mut() {
            let r = Rect::new(l.x, l.y, l.w, l.h);
            match v.iter_mut().find(|e| e.0 == fl.page) {
                Some(e) => {
                    let (x0, y0) = (e.1.x.min(r.x), e.1.y.min(r.y));
                    let (x1, y1) = (e.1.right().max(r.right()), e.1.bottom().max(r.bottom()));
                    e.1 = Rect::new(x0, y0, x1 - x0, y1 - y0);
                }
                None => v.push((fl.page, r)),
            }
        }
        fl.sink.main.push(Item::Line(l));
        if let Some(d) = fl.deco.as_mut() {
            d.used = true;
        }
        fl.fresh = false;
        fl.max_y = fl.max_y.max(y + pl.h);
        if fl.paged {
            if let Some(pb) = self.pages.get_mut(fl.page) {
                pb.has_body = true;
            }
        }
        let doc = self.doc;
        for o in &pl.objs {
            match o.k {
                K::Control => fl.sink.main.push(Item::Inline(InlineBox { r: Rect::new(ox + o.x, y, o.w, pl.h), pos: Pos::new(s, b, o.i) })),
                K::Frame(id, inl) => {
                    let Some(f) = doc.frames.get(&id) else { continue };
                    let mut rf = self.frame_ref(fl, fl.x, fl.w, y);
                    if inl {
                        rf.inline = Some((ox + o.x, y + pl.base));
                    } else {
                        match f.anchor {
                            Anchor::Para | Anchor::AsChar | Anchor::Frame => continue,
                            Anchor::Char => rf.chr = Some((ox + o.x, y, pl.h)),
                            Anchor::Page => {}
                        }
                    }
                    let bot = self.place_frame(id, Pos::new(s, b, o.i), &rf, &mut fl.sink, &mut fl.excl);
                    fl.max_y = fl.max_y.max(bot);
                }
                _ => {}
            }
        }
        self.line_bot = y + pl.h;
        for &id in &pl.notes {
            self.note_ref(fl, id, y);
        }
    }

    /// Bezugsflächen für Rahmen an der aktuellen Stelle.
    fn frame_ref(&self, fl: &Flow, ax: f32, aw: f32, ay: f32) -> FrameRef {
        let page = if fl.paged { self.pages.get(fl.page).map(|pb| (Rect::new(0.0, 0.0, pb.page.w, pb.page.h), pb.page.body)) } else { None };
        FrameRef { ax, aw, ay, chr: None, inline: None, page, depth: fl.depth, pno: fl.page_no, plabel: fl.page_label.clone() }
    }

    /// Am Absatz verankerte Rahmen (vor den Zeilen, damit der Text umläuft).
    #[allow(clippy::too_many_arguments)]
    fn para_frames(&mut self, fl: &mut Flow, s: u32, b: usize, p: &Para, fmt: &ParaFmt, ox: f32, w: f32) {
        let doc = self.doc;
        for (o, inl) in p.inlines() {
            let Inline::Frame(id) = inl else { continue };
            if doc.frames.get(id).is_none_or(|f| !matches!(f.anchor, Anchor::Para | Anchor::Frame)) {
                continue;
            }
            if p.attr_of(o).is_some_and(|a| a.del != 0 && !self.cx.show_changes) {
                continue;
            }
            let il = fin(fmt.indent_left, 0.0);
            let ir = fin(fmt.indent_right, 0.0);
            let rf = self.frame_ref(fl, ox + il, (w - il - ir).max(20.0), fl.y);
            let bot = self.place_frame(*id, Pos::new(s, b, o), &rf, &mut fl.sink, &mut fl.excl);
            fl.max_y = fl.max_y.max(bot);
        }
    }

    // ------------------------------------------------------------ Rahmen

    /// Platziert einen Rahmen: Kasten, Inhalt, Fläche, Umlauf. Liefert die Unterkante (samt Abstand) bei umlaufenden
    /// Rahmen, sonst 0.
    pub(super) fn place_frame(&mut self, id: u32, anchor: Pos, rf: &FrameRef, out: &mut Sink, excl: &mut Vec<Excl>) -> f32 {
        let doc = self.doc;
        let Some(f) = doc.frames.get(&id) else { return 0.0 };
        // „Am Rahmen“: Bezug ist der umgebende Rahmen, sofern der Anker in einem steht
        let host_rf;
        let rf = match (f.anchor, self.hosts.last()) {
            (Anchor::Frame, Some(&(hw, hh))) => {
                let r = Rect::new(0.0, 0.0, hw, hh);
                host_rf = FrameRef { page: Some((r, r)), ..rf.clone() };
                &host_rf
            }
            _ => rf,
        };
        self.placed.insert(id);
        let w = fin(f.w, 20.0).clamp(1.0, 20000.0);
        let mut h = fin(f.h, 20.0).clamp(1.0, 20000.0);
        let m = f.margin.map(|v| fin(v, 0.0).clamp(0.0, 1000.0));
        let depth = rf.depth.saturating_add(100);
        let ins = insets(&f.borders);
        let mut content: Option<(u32, Sink, f32, f32, f32)> = None;
        let chained = f.next != 0 || crate::ownwrite::frames::chain_prev(doc, id).is_some();
        // senkrechter Text: Inhalt ungedreht in (Höhe × Breite) setzen, beim Zeichnen um 90° gedreht
        let mut rot: Option<(f32, f32, f32)> = None;
        match &f.kind {
            FrameKind::Text { .. } if chained || f.vertical => {
                let (iw0, ih0) = ((w - ins[0] - ins[1]).max(20.0), (h - ins[2] - ins[3]).max(1.0));
                let (lw, lh) = if f.vertical { (ih0.max(20.0), iw0) } else { (iw0, ih0) };
                let story = crate::ownwrite::frames::chain_story(doc, id).or(f.story()).unwrap_or(0);
                let (sk, ch) = if chained {
                    self.chain_part(id, story, depth, is_dark(f.bg), rf.pno, &rf.plabel)
                } else {
                    let rtl = self.rtl_env.last().copied().unwrap_or(false);
                    self.rtl_env.push(rtl);
                    self.hosts.push((lw, lh));
                    let r = self.layout_story(story, lw, story, depth, is_dark(f.bg), rf.pno, &rf.plabel, None);
                    self.hosts.pop();
                    self.rtl_env.pop();
                    r
                };
                let dy = match f.content_valign {
                    Some(VAlign::Center) => ((lh - ch) / 2.0).max(0.0),
                    Some(VAlign::Bottom) => (lh - ch).max(0.0),
                    _ => 0.0,
                };
                if f.vertical {
                    // Mittelpunkt des Innenbereichs; ungedreht liegt der Inhalt (lw × lh) mittig darum
                    let (cx, cy) = (ins[0] + iw0 / 2.0, ins[2] + ih0 / 2.0);
                    rot = Some((cx, cy, 90.0));
                    content = Some((story, sk, ch.min(lh), cx - lw / 2.0, cy - lh / 2.0 + dy));
                } else {
                    content = Some((story, sk, ch, ins[0], ins[2] + dy));
                }
            }
            FrameKind::Text { story, cols } => {
                let iw = (w - ins[0] - ins[1]).max(20.0);
                let fixed = if f.auto_h { None } else { Some((h - ins[2] - ins[3]).max(1.0)) };
                self.hosts.push((iw, fixed.unwrap_or(0.0)));
                let (sk, ch) = self.layout_cols(*story, cols, iw, fixed, depth, is_dark(f.bg), rf.pno, &rf.plabel);
                self.hosts.pop();
                if f.auto_h {
                    h = h.max(ch + ins[2] + ins[3]).min(20000.0);
                }
                let inner_h = (h - ins[2] - ins[3]).max(0.0);
                let dy = match f.content_valign {
                    Some(VAlign::Center) => ((inner_h - ch) / 2.0).max(0.0),
                    Some(VAlign::Bottom) => (inner_h - ch).max(0.0),
                    _ => 0.0,
                };
                content = Some((*story, sk, ch, ins[0], ins[2] + dy));
            }
            FrameKind::Shape { story, .. } if *story != 0 => {
                let pad = if ins.iter().all(|v| *v == 0.0) { 4.0 } else { ins[0].max(ins[1]) };
                let iw = (w - 2.0 * pad).max(20.0);
                self.hosts.push((iw, h));
                let (sk, ch) = self.layout_story(*story, iw, *story, depth, is_dark(f.bg), rf.pno, &rf.plabel, None);
                self.hosts.pop();
                let yoff = match f.content_valign {
                    Some(VAlign::Top) => 0.0,
                    Some(VAlign::Bottom) => (h - ch).max(0.0),
                    _ => ((h - ch) / 2.0).max(0.0),
                };
                content = Some((*story, sk, ch, (w - iw) / 2.0, yoff));
            }
            _ => {}
        }
        let (x, y) = if let Some((ix, base)) = rf.inline {
            (ix + m[0], base - h - m[3])
        } else {
            let (rx, rw) = match f.hrel {
                RelTo::Para => (rf.ax, rf.aw),
                RelTo::PageText => rf.page.map_or((rf.ax, rf.aw), |(_, bd)| (bd.x, bd.w)),
                RelTo::Page => rf.page.map_or((rf.ax, rf.aw), |(pg, _)| (pg.x, pg.w)),
                RelTo::Char => rf.chr.map_or((rf.ax, rf.aw), |(cx, _, _)| (cx, 0.0)),
            };
            let x = match f.halign {
                HAlign::Left => rx,
                HAlign::Center => rx + (rw - w) / 2.0,
                HAlign::Right => rx + rw - w,
                HAlign::From => rx + fin(f.x, 0.0).clamp(-20000.0, 20000.0),
            };
            let (ry, rh) = match f.vrel {
                RelTo::Para => (rf.ay, 0.0),
                RelTo::PageText => rf.page.map_or((rf.ay, 0.0), |(_, bd)| (bd.y, bd.h)),
                RelTo::Page => rf.page.map_or((rf.ay, 0.0), |(pg, _)| (pg.y, pg.h)),
                RelTo::Char => rf.chr.map_or((rf.ay, 0.0), |(_, cy, chh)| (cy, chh)),
            };
            let y = match f.valign {
                VAlignF::Top => ry,
                VAlignF::Center => ry + (rh - h) / 2.0,
                VAlignF::Bottom => ry + rh - h,
                VAlignF::From => ry + fin(f.y, 0.0).clamp(-20000.0, 20000.0),
            };
            (x, y)
        };
        let r = Rect::new(x, y, w, h);
        let mut extra_regions = Vec::new();
        let mut extra_grids = Vec::new();
        let mut extra_notes = Vec::new();
        let hidden = self.cx.print && f.no_print;
        {
            let mut scratch = Vec::new();
            let layer = if hidden {
                &mut scratch
            } else if f.behind {
                &mut out.back
            } else {
                &mut out.front
            };
            if matches!(f.kind, FrameKind::Text { .. }) {
                // Schatten des Textrahmens (Bilder und Formen zeichnen ihren Schatten selbst)
                let at = layer.len();
                box_shadow(layer, at, r, &f.borders, f.bg != 0 || f.fill.is_set());
            }
            if let Some(it) = Item::area(r, f.bg, &f.fill) {
                layer.push(it);
            }
            layer.push(Item::Frame(FrameBox { id, r, rot: fin(f.rot, 0.0), anchor, inline: rf.inline.is_some() }));
            box_strokes(layer, r, &f.borders, true, true);
            if let Some((story, mut sk, ch, dx, dy)) = content {
                sk.translate(x + dx, y + dy);
                if let Some((cx, cy, deg)) = rot {
                    let (iw0, ih0) = ((w - ins[0] - ins[1]).max(20.0), (h - ins[2] - ins[3]).max(1.0));
                    let (lw, lh) = (ih0.max(20.0), iw0);
                    layer.push(Item::ClipStart(r));
                    layer.push(Item::RotStart { deg, cx: x + cx, cy: y + cy, story });
                    layer.push(Item::ClipStart(Rect::new(x + cx - lw / 2.0, y + cy - lh / 2.0, lw, lh)));
                    layer.append(&mut sk.back);
                    layer.append(&mut sk.main);
                    layer.append(&mut sk.front);
                    layer.push(Item::ClipEnd);
                    layer.push(Item::RotEnd);
                    layer.push(Item::ClipEnd);
                    // gedrehte Zeilen: Regionen der Zellen darin wären ungedreht – weglassen
                    sk.regions.clear();
                    sk.grids.clear();
                } else {
                let clip = ch + dy > h + 0.5;
                if clip {
                    layer.push(Item::ClipStart(r));
                }
                layer.append(&mut sk.back);
                layer.append(&mut sk.main);
                layer.append(&mut sk.front);
                if clip {
                    layer.push(Item::ClipEnd);
                }
                }
                extra_regions.push(Region { r, story, kind: RegionKind::Frame(id), depth });
                extra_regions.append(&mut sk.regions);
                extra_grids.append(&mut sk.grids);
                extra_notes.append(&mut sk.notes);
            }
        }
        out.regions.extend(extra_regions);
        out.grids.extend(extra_grids);
        out.notes.extend(extra_notes);
        if rf.inline.is_none() && f.wrap != Wrap::Through && !f.behind {
            let er = Rect::new(x - m[0], y - m[2], w + m[0] + m[1], h + m[2] + m[3]);
            let wrap = match f.wrap {
                Wrap::Optimal => {
                    let (ax0, ax1) = rf.page.map_or((rf.ax, rf.ax + rf.aw), |(_, bd)| (bd.x.min(rf.ax), bd.right().max(rf.ax + rf.aw)));
                    if er.x - ax0 >= ax1 - er.right() {
                        Wrap::Before
                    } else {
                        Wrap::After
                    }
                }
                o => o,
            };
            let shape = if f.contour && !matches!(wrap, Wrap::None | Wrap::Through) { crate::ownwrite::frames::contour_rows(f).map(|rows| (rows, r, m, f.contour_outside)) } else { None };
            excl.push(Excl { r: er, wrap, para: if f.wrap_first && f.anchor != Anchor::Page { Some((anchor.s, anchor.b)) } else { None }, shape });
            return er.bottom();
        }
        0.0
    }

    // ------------------------------------------------------------ Verkettete Rahmen

    /// Inhalt des Rahmens `id` einer Kette: der Teil des Kettentexts, der in ihn passt (Ausgabe, Höhe). Beim ersten
    /// Aufruf je Durchlauf wird die ganze Kette aufgeteilt.
    pub(super) fn chain_part(&mut self, id: u32, story: u32, depth: u16, dark: bool, pno: u32, plabel: &str) -> (Sink, f32) {
        if let Some(v) = self.chain_memo.remove(&id) {
            return v;
        }
        let doc = self.doc;
        let chain = crate::ownwrite::frames::chain_of(doc, id);
        let mut from: Option<(usize, usize)> = Some((0, 0));
        let mut mine = (Sink::default(), 0.0);
        let last = chain.last().copied();
        for fid in chain {
            let Some(f) = doc.frames.get(&fid) else { continue };
            let ins = insets(&f.borders);
            let (w, h) = (fin(f.w, 20.0).clamp(1.0, 20000.0), fin(f.h, 20.0).clamp(1.0, 20000.0));
            let (iw0, ih0) = ((w - ins[0] - ins[1]).max(20.0), (h - ins[2] - ins[3]).max(1.0));
            let (lw, lh) = if f.vertical { (ih0.max(20.0), iw0) } else { (iw0, ih0) };
            let part = match from {
                Some(st) => {
                    self.cont_from = Some(st);
                    self.hosts.push((lw, lh));
                    let rtl = self.rtl_env.last().copied().unwrap_or(false);
                    self.rtl_env.push(rtl);
                    let (sk, ch) = self.layout_story(story, lw, story, depth, dark, pno, plabel, None);
                    self.rtl_env.pop();
                    self.hosts.pop();
                    self.cont_from = None;
                    if Some(fid) == last {
                        // letzter Rahmen: was nicht passt, wird abgeschnitten
                        from = None;
                        (sk, ch)
                    } else {
                        let (sk, ch, next) = chain_cut(sk, ch, story, lh);
                        from = next;
                        (sk, ch)
                    }
                }
                None => (Sink::default(), 0.0),
            };
            if fid == id {
                mine = part;
            } else {
                self.chain_memo.insert(fid, part);
            }
        }
        mine
    }

    /// Setzt eine Story in einen unbegrenzten Kasten der Breite `w` (Ursprung 0, 0); liefert Ausgabe und Höhe.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn layout_story(&mut self, story: u32, w: f32, root: u32, depth: u16, dark: bool, pno: u32, plabel: &str, note: Option<u32>) -> (Sink, f32) {
        if self.visiting.contains(&story) || self.visiting.len() > 24 {
            return (Sink::default(), 0.0);
        }
        self.visiting.push(story);
        let mut fl = Flow::unpaged(root, depth, w, dark, pno, plabel);
        fl.note_label = note;
        fl.rtl = self.rtl_env.last().copied().unwrap_or(false);
        let from = self.cont_from.take();
        fl.cont = from;
        let n = self.doc.story(story).blocks.len();
        self.place_blocks(&mut fl, story, from.map_or(0, |c| c.0), n);
        self.end_deco(&mut fl);
        fl.y += fl.prev_after;
        self.visiting.pop();
        let h = fl.y.max(fl.max_y);
        (fl.sink, h)
    }

    /// Wie [`Self::layout_story`], mit Spalten (ausgeglichen, bei fester Höhe `fixed` nacheinander gefüllt).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn layout_cols(&mut self, story: u32, cols: &Columns, w: f32, fixed: Option<f32>, depth: u16, dark: bool, pno: u32, plabel: &str) -> (Sink, f32) {
        let n = (cols.n as usize).clamp(1, 32);
        if n <= 1 {
            return self.layout_story(story, w, story, depth, dark, pno, plabel, None);
        }
        let ws = col_widths(w, n, cols.gap, &cols.widths);
        let cw = ws.iter().map(|c| c.1).fold(BIG, f32::min);
        let (mut sk, th) = self.layout_story(story, cw, story, depth, dark, pno, plabel, None);
        let cands = cands_of(&sk, th);
        let hh = match fixed {
            Some(h) => h,
            None => balance(&cands, 0.0, n),
        };
        let cuts = greedy(&cands, 0.0, n, hh);
        let mut out = Sink::default();
        let mut cs = 0.0f32;
        let mut maxh = 0.0f32;
        for (i, (off, _)) in ws.iter().enumerate() {
            let ce = if i + 1 == n { th } else { cuts.get(i).copied().unwrap_or(th) };
            if ce <= cs + 0.001 {
                continue;
            }
            let (mut part, rest) = std::mem::take(&mut sk).split(ce);
            sk = rest;
            part.translate(*off, -cs);
            maxh = maxh.max(ce - cs);
            out.append(part);
            cs = ce;
        }
        if cols.sep.visible() {
            for i in 0..n - 1 {
                let x = ws[i].0 + ws[i].1 + (ws[i + 1].0 - ws[i].0 - ws[i].1) / 2.0;
                let (sy0, sy1) = cols.sep_span(0.0, maxh);
                out.back.push(Item::Stroke { x0: x, y0: sy0, x1: x, y1: sy1, w: cols.sep.w, color: cols.sep.color, style: cols.sep.style });
            }
        }
        out.breaks.clear();
        (out, maxh)
    }
}

/// Zeichnet ein Kastenstück (Fläche hinter den Inhalt, Linien).
fn emit_deco(sk: &mut Sink, d: &Deco, y1: f32, bottom: bool) {
    let r = Rect::new(d.x0, d.y0, (d.x1 - d.x0).max(0.0), (y1 - d.y0).max(0.0));
    if let Some(it) = Item::area(r, d.bg, &d.fill) {
        let i = d.idx.min(sk.back.len());
        sk.back.insert(i, it);
    }
    // Schatten unten rechts: nur am letzten Stück eines Kastens die Unterkante, sonst bis zum Bereichsende
    box_shadow(&mut sk.back, d.idx, r, &d.bd, d.bg != 0);
    box_strokes(&mut sk.back, r, &d.bd, d.top, bottom);
}

/// Schneidet den Inhalt eines verketteten Rahmens bei der Innenhöhe `lh` ab: (Teil, Höhe, Fortsetzung als Block und
/// Zeichen). Geschnitten wird vor der ersten Zeile bzw. Tabelle des Kettentexts, die nicht mehr ganz hineinpasst.
fn chain_cut(sk: Sink, ch: f32, story: u32, lh: f32) -> (Sink, f32, Option<(usize, usize)>) {
    if ch <= lh + 0.01 {
        return (sk, ch, None);
    }
    let mut cut: Option<(f32, (usize, usize))> = None;
    let mut take = |y: f32, at: (usize, usize)| {
        if cut.is_none_or(|(cy, cat)| y < cy - 0.01 || ((y - cy).abs() <= 0.01 && at < cat)) {
            cut = Some((y, at));
        }
    };
    for l in sk.lines() {
        if l.story == story && l.y + l.h > lh + 0.01 {
            take(l.y, (l.b, l.start));
        }
    }
    for g in &sk.grids {
        if g.story == story && g.rows.iter().any(|r| r.2 > lh + 0.01) {
            let y0 = g.rows.first().map(|r| r.1).unwrap_or(0.0);
            take(y0, (g.b, 0));
        }
    }
    match cut {
        Some((y, at)) => {
            let (top, _) = sk.split(y.max(0.0));
            (top, y.max(0.0), Some(at))
        }
        None => (sk, ch, None),
    }
}
