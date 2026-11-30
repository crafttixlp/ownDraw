//! Lineale (oben, optional links): Seitenränder, Einzüge, Tabulatoren, Spaltenbreiten.
//!
//! Alles wird in Bildschirmkoordinaten aus `w.geo` und dem Satz gerechnet. Ziehen ändert das Dokument live
//! (ein Rückgängig-Schritt je Ziehvorgang: `begin` beim ersten echten Wert, `changed` am Ende).

use super::widgets::{self, fmt_len, Unit};
use super::{narrow, Cmd, Edit, Writer};
use crate::app::Shared;
use crate::style::{c, pal};
use egui::{Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use owndraw_core::ownwrite::layout::Page;
use owndraw_core::ownwrite::props::{PageLayout, PageProps, ParaProps, Tab, TabKind};
use owndraw_core::ownwrite::{edit, notes, table, BODY};

/// Dicke der Lineale.
const H: f32 = 20.0;
/// Mindestens so viel Text (pt, 2 cm) bleibt zwischen den Rändern.
const MIN_TEXT: f32 = 56.7;

/// Was ein Zug am Lineal anfasst.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    /// Erstzeileneinzug.
    First,
    /// Linker Einzug (Dreieck): die Erstzeile bleibt an ihrem Platz.
    Left,
    /// Rechteck unter dem linken Einzug: beide zusammen.
    Both,
    Right,
    /// Vorhandener Tabulator (Index) – ist der Index == Anzahl, ein neuer.
    Tab(usize),
    /// Freie Stelle der unteren Hälfte: neuer Tabulator.
    NewTab,
    /// Seitenrand: links, rechts, oben, unten.
    Margin(Side),
    /// Spaltengrenze einer Tabelle.
    Col(usize),
    /// Grenze zwischen Textspalten der Seite bzw. des Bereichs.
    PageCol(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    L,
    R,
    T,
    B,
}

/// Werte beim Start des Ziehens.
#[derive(Clone, Debug, Default)]
struct Orig {
    il: f32,
    ir: f32,
    first: f32,
    tabs: Vec<Tab>,
    /// Nullpunkt (pt auf der Seite) und Breite der Spalte.
    x0: f32,
    sw: f32,
    /// Seitenmaße und Rand: Feld, Kante, Gegenkante.
    page_w: f32,
    field: f32,
    edge: f32,
    opp: f32,
    style: String,
    fld: usize,
    /// Tabelle: Story, Block.
    table: (u32, usize),
    /// Textspalten: 0 = Seitenvorlage, sonst Bereich; Breite, über die sich die Spalten verteilen.
    pc_src: u32,
    pc_w: f32,
}

/// Ein laufender Ziehvorgang.
#[derive(Clone, Debug)]
struct Drag {
    hit: Hit,
    vertical: bool,
    o: Orig,
    start: Pos2,
    last: Pos2,
    begun: bool,
    kind: TabKind,
    /// Zeiger weit außerhalb des Lineals (Tabulator wird gelöscht).
    away: bool,
    /// Bildschirmpunkte je pt zu Beginn.
    k: f32,
    /// Startpunkt auf der Seite (pt), für neue Tabulatoren.
    start_pt: f32,
}

/// Zustand der Lineale.
#[derive(Default)]
pub struct State {
    drag: Option<Drag>,
    /// Art neuer Tabulatoren.
    tab_kind: TabKind,
}

/// Seitenlage der Bezugsseite (Seite der Schreibmarke) und Spalte der Schreibmarke.
struct G {
    pr: Rect,
    k: f32,
    pw: f32,
    ph: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    x0: f32,
    sw: f32,
    style: String,
    left: bool,
    mirrored: bool,
    /// Tabelle der Schreibmarke und ihre Spaltengrenzen (Seitenkoordinaten).
    table: Option<(u32, usize)>,
    xs: Vec<f32>,
    /// Grenzen der Textspalten (Seitenkoordinaten), Quelle (0 = Seitenvorlage, sonst Bereich) und Gesamtbreite.
    pcols: Vec<f32>,
    pc_src: u32,
    pc_w: f32,
}

/// Marken des waagerechten Lineals in Bildschirm-x.
struct Marks {
    first: f32,
    left: f32,
    right: f32,
    tabs: Vec<f32>,
    kinds: Vec<TabKind>,
    margin_l: f32,
    margin_r: f32,
    cols: Vec<f32>,
    pcols: Vec<f32>,
    /// Absatzwerte (pt): linker Einzug, Erstzeile relativ, rechter Einzug.
    il: f32,
    fi: f32,
    ir: f32,
    tabs_ok: bool,
    span: (f32, f32),
}

// ------------------------------------------------------------------------------------------------ reine Rechnung

/// Eine Strichmarke der Skala: Lage (pt ab Nullpunkt), Stufe (0 beschriftet, 1 halb, 2 viertel, 3 fein), Beschriftung.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub t: f32,
    pub level: u8,
    pub label: Option<String>,
}

/// (Hauptabstand pt, Unterteilungen, Zahl je Hauptstrich) einer Einheit.
fn scale_of(u: Unit) -> (f32, i32, f32) {
    match u {
        Unit::Cm | Unit::Mm => (72.0 / 2.54, 4, 1.0),
        Unit::Inch => (72.0, 8, 1.0),
        Unit::Pt => (50.0, 10, 50.0),
    }
}

/// Skalenstriche zwischen `lo` und `hi` (pt ab Nullpunkt) bei `k` Bildschirmpunkten je pt: feine Striche nur, wenn
/// sie mindestens 3,5 Punkte auseinanderliegen; bei engem Maßstab wird nur jede n-te Zahl geschrieben.
pub fn ticks(u: Unit, k: f32, lo: f32, hi: f32) -> Vec<Tick> {
    let (major, div, lab) = scale_of(u);
    if !(k > 0.0) || !lo.is_finite() || !hi.is_finite() || hi < lo {
        return Vec::new();
    }
    let n = [1, 2, 5, 10, 20, 50, 100, 200, 500].into_iter().find(|n| major * k * *n as f32 >= 26.0).unwrap_or(1000);
    let step = major / div as f32;
    let (i0, i1) = ((lo / step).floor() as i32 - 1, (hi / step).ceil() as i32 + 1);
    if i1 - i0 > 20000 {
        return Vec::new();
    }
    let quarter = if div % 4 == 0 { div / 4 } else { 0 };
    let px = |l: u8| match l {
        1 => major * k / 2.0,
        2 => major * k / 4.0,
        _ => major * k / div as f32,
    };
    let mut v = Vec::new();
    for i in i0..=i1 {
        let t = i as f32 * step;
        if i % div == 0 {
            let m = i / div;
            if m % n == 0 {
                v.push(Tick { t, level: 0, label: Some(label_num(m as f32 * lab)) });
            } else if px(1) >= 3.5 {
                v.push(Tick { t, level: 1, label: None });
            }
            continue;
        }
        let level = if div % 2 == 0 && i % div == div / 2 { 1 } else if quarter > 0 && i % quarter == 0 { 2 } else { 3 };
        if px(level) >= 3.5 {
            v.push(Tick { t, level, label: None });
        }
    }
    v
}

/// Zahl für die Skala (ohne Vorzeichen, ohne Nachkommastellen).
fn label_num(v: f32) -> String {
    format!("{}", v.abs().round() as i64)
}

/// Rastschritt (pt) einer Einheit: 0,25 cm, 1/8 Zoll, 5 pt.
pub fn snap_step(u: Unit) -> f32 {
    match u {
        Unit::Cm | Unit::Mm => 72.0 / 2.54 / 4.0,
        Unit::Inch => 9.0,
        Unit::Pt => 5.0,
    }
}

/// Rastet `v` auf das Raster ein; `None` = frei.
pub fn snap(v: f32, step: Option<f32>) -> f32 {
    match step {
        Some(s) if s > 0.0 => (v / s).round() * s,
        _ => v,
    }
}

/// Neuer Randwert (pt) beim Ziehen einer Kante um `d` pt. `near` = linke/obere Kante (Rand wächst mit der Kante),
/// `edge0` Kante, `opp` Gegenkante, `field0` alter Rand. Mindestens 0, und 2 cm Text bleiben.
pub fn margin_after(near: bool, edge0: f32, opp: f32, field0: f32, d: f32, step: Option<f32>) -> f32 {
    let (lo, hi) = if near { (edge0 - field0, opp - MIN_TEXT) } else { (opp + MIN_TEXT, edge0 + field0) };
    let e = snap(edge0 + d, step);
    let e = if lo <= hi { e.clamp(lo, hi) } else { edge0 };
    let delta = e - edge0;
    (field0 + if near { delta } else { -delta }).max(0.0)
}

/// Nächste Art für neue Tabulatoren.
fn next_kind(k: TabKind) -> TabKind {
    match k {
        TabKind::Left => TabKind::Center,
        TabKind::Center => TabKind::Right,
        TabKind::Right => TabKind::Decimal,
        TabKind::Decimal => TabKind::Left,
    }
}

fn kind_name(k: TabKind) -> &'static str {
    match k {
        TabKind::Left => "links",
        TabKind::Center => "zentriert",
        TabKind::Right => "rechts",
        TabKind::Decimal => "dezimal",
    }
}

/// Welches Randfeld gehört zu einer Seite des Textbereichs (gespiegelte linke Seiten tauschen).
fn field_of(side: Side, mirrored: bool, left_page: bool) -> usize {
    let swap = mirrored && left_page;
    match (side, swap) {
        (Side::L, false) | (Side::R, true) => 0,
        (Side::R, false) | (Side::L, true) => 1,
        (Side::T, _) => 2,
        (Side::B, _) => 3,
    }
}

fn get_field(p: &PageProps, f: usize) -> f32 {
    [p.ml, p.mr, p.mt, p.mb][f.min(3)]
}

fn set_field(p: &mut PageProps, f: usize, v: f32) {
    match f {
        0 => p.ml = v,
        1 => p.mr = v,
        2 => p.mt = v,
        _ => p.mb = v,
    }
}

// ------------------------------------------------------------------------------------------------ Geometrie

/// Seitenlage der Bezugsseite; `None`, solange noch keine Seiten angeordnet sind.
fn geom(w: &Writer) -> Option<G> {
    let lay = w.lay();
    let cur = w.cur;
    let caret = lay.caret(cur);
    let page = caret.as_ref().map(|c| c.page).unwrap_or(0);
    let pg: &Page = lay.pages.get(page)?;
    let pr = *w.geo.pages.get(page)?;
    let ps = w.d.styles.page_or_default(&pg.style);
    // Spalte der Schreibmarke: Bereich der Story (Zelle, Rahmen, Kopfzeile …) oder Textspalte
    let (x0, sw) = if cur.s != BODY {
        match pg.regions.iter().filter(|r| r.story == cur.s).max_by_key(|r| r.depth) {
            Some(r) => (r.r.x, r.r.w),
            None => (pg.body.x, pg.body.w),
        }
    } else {
        let cx = caret.as_ref().map(|c| c.x).unwrap_or(pg.body.x);
        let col = pg.cols.iter().find(|r| cx >= r.x - 0.5 && cx <= r.x + r.w + 0.5).or(pg.cols.first());
        col.map(|r| (r.x, r.w)).unwrap_or((pg.body.x, pg.body.w))
    };
    let table = w.table_ctx().map(|t| (t.0, t.1));
    let xs = table.and_then(|(s, b)| pg.grids.iter().find(|g| g.story == s && g.b == b)).map(|g| g.xs.clone()).unwrap_or_default();
    // Textspalten des Bereichs bzw. der Seite (nicht in Tabellen, Rahmen, Kopfzeilen)
    let (mut pcols, mut pc_src, mut pc_w) = (Vec::new(), 0u32, 0.0f32);
    if table.is_none() && cur.s == BODY {
        let sec = notes::section_at(&w.d, cur).and_then(|id| w.d.sections.get(&id).map(|s| (id, s))).filter(|(_, s)| s.cols.n >= 2);
        if let Some((id, sd)) = sec {
            let (sx0, sw0) = (x0 + sd.indent_l, (sw - sd.indent_l - sd.indent_r).max(1.0));
            pcols = notes::column_edges(&sd.cols, sw0).iter().map(|e| sx0 + e).collect();
            pc_src = id;
            pc_w = sw0;
        } else if ps.p.cols.n >= 2 {
            pcols = notes::column_edges(&ps.p.cols, pg.body.w).iter().map(|e| pg.body.x + e).collect();
            pc_w = pg.body.w;
        }
    }
    Some(G { pr, k: if w.geo.k > 0.0 { w.geo.k } else { 1.0 }, pw: pg.w, ph: pg.h, bx: pg.body.x, by: pg.body.y, bw: pg.body.w, bh: pg.body.h, x0, sw, style: pg.style.clone(), left: pg.left, mirrored: ps.p.layout == PageLayout::Mirrored, table, xs, pcols, pc_src, pc_w })
}

fn marks(w: &Writer, g: &G) -> Marks {
    let f = w.fmt();
    let pa = &f.pa;
    let (il, fi, ir) = (pa.indent_left.unwrap_or(0.0), pa.indent_first.unwrap_or(0.0), pa.indent_right.unwrap_or(0.0));
    let sx = |x: f32| g.pr.min.x + x * g.k;
    let tabs = pa.tabs.clone();
    let tabs_ok = tabs.is_some() && !w.read_only();
    let tl = tabs.unwrap_or_default();
    Marks {
        first: sx(g.x0 + il + fi),
        left: sx(g.x0 + il),
        right: sx(g.x0 + g.sw - ir),
        tabs: tl.iter().map(|t| sx(g.x0 + il + t.pos)).collect(),
        kinds: tl.iter().map(|t| t.kind).collect(),
        margin_l: sx(g.bx),
        margin_r: sx(g.bx + g.bw),
        cols: g.xs.iter().map(|x| sx(*x)).collect(),
        pcols: g.pcols.iter().map(|x| sx(*x)).collect(),
        il,
        fi,
        ir,
        tabs_ok,
        span: (sx(g.x0), sx(g.x0 + g.sw)),
    }
}

/// Was liegt am Punkt `p` des waagerechten Lineals (`top` = Oberkante)?
fn hit_h(m: &Marks, p: Pos2, top: f32, edit: bool) -> Option<Hit> {
    if !edit {
        return None;
    }
    let ly = p.y - top;
    let near = |x: f32, r: f32| (p.x - x).abs() <= r;
    if ly < 7.5 && near(m.first, 5.5) {
        return Some(Hit::First);
    }
    if ly >= 12.0 {
        let (dl, dr) = ((p.x - m.left).abs(), (p.x - m.right).abs());
        if dl <= 5.5 && dl <= dr {
            return Some(if ly >= 16.5 { Hit::Both } else { Hit::Left });
        }
        if dr <= 5.5 {
            return Some(Hit::Right);
        }
    }
    if ly >= 10.0 && m.tabs_ok {
        let best = m.tabs.iter().enumerate().filter(|(_, x)| (p.x - **x).abs() <= 4.5).min_by(|a, b| (p.x - a.1).abs().total_cmp(&(p.x - b.1).abs()));
        if let Some((i, _)) = best {
            return Some(Hit::Tab(i));
        }
    }
    if let Some((i, _)) = m.cols.iter().enumerate().find(|(_, x)| near(**x, 4.0)) {
        return Some(Hit::Col(i));
    }
    if let Some((i, _)) = m.pcols.iter().enumerate().find(|(_, x)| near(**x, 5.0)) {
        return Some(Hit::PageCol(i));
    }
    if near(m.margin_l, 4.5) {
        return Some(Hit::Margin(Side::L));
    }
    if near(m.margin_r, 4.5) {
        return Some(Hit::Margin(Side::R));
    }
    if ly >= 10.0 && m.tabs_ok && p.x >= m.span.0 && p.x <= m.span.1 {
        return Some(Hit::NewTab);
    }
    None
}

// ------------------------------------------------------------------------------------------------ Bearbeiten

/// Setzt Absatzwerte auf alle betroffenen Absätze, ohne Rückgängig-Schritt (den setzt der Aufrufer).
fn put_para(w: &mut Writer, set: &ParaProps, now: f64) {
    for (a, b) in w.ranges() {
        edit::set_para(&mut w.d, a, b, set);
    }
    w.touch(now);
}

fn start_drag(w: &Writer, g: &G, hit: Hit, at: Pos2, vertical: bool) -> Drag {
    let m = marks(w, g);
    let ps = w.d.styles.page_or_default(&g.style);
    let side = match hit {
        Hit::Margin(s) => s,
        _ => Side::L,
    };
    let (edge, opp) = match side {
        Side::L => (g.bx, g.bx + g.bw),
        Side::R => (g.bx + g.bw, g.bx),
        Side::T => (g.by, g.by + g.bh),
        Side::B => (g.by + g.bh, g.by),
    };
    let fld = field_of(side, g.mirrored, g.left);
    let tabs = w.fmt().pa.tabs.clone().unwrap_or_default();
    let o = Orig { il: m.il, ir: m.ir, first: m.fi, tabs, x0: g.x0, sw: g.sw, page_w: g.pw, field: get_field(&ps.p, fld), edge, opp, style: g.style.clone(), fld, table: g.table.unwrap_or((0, 0)), pc_src: g.pc_src, pc_w: g.pc_w };
    Drag { hit, vertical, o, start: at, last: at, begun: false, kind: w.rulers.tab_kind, away: false, k: g.k, start_pt: (at.x - g.pr.min.x) / g.k }
}

/// Wendet den Stand des Ziehens (Zeiger `ptr`) auf das Dokument an.
fn apply(w: &mut Writer, d: &mut Drag, ptr: Pos2, alt: bool, now: f64, unit: Unit, rect: Rect) {
    let step = if alt { None } else { Some(snap_step(unit)) };
    let k = d.k.max(0.001);
    let dx = (ptr.x - d.start.x) / k;
    let dy = (ptr.y - d.start.y) / k;
    let o = d.o.clone();
    // erst beim ersten Zug, der etwas ändert, einen Rückgängig-Schritt anlegen
    let begin = |w: &mut Writer, d: &mut Drag| {
        if !d.begun {
            w.begin(Edit::Other, now);
            d.begun = true;
        }
    };
    match d.hit {
        Hit::First => {
            let a = snap(o.il + o.first + dx, step).clamp(-o.x0, o.sw - 10.0);
            if (a - (o.il + o.first)).abs() > 1e-3 || d.begun {
                begin(w, d);
                put_para(w, &ParaProps { indent_first: Some(a - o.il), ..Default::default() }, now);
            }
        }
        Hit::Left | Hit::Both => {
            let l = snap(o.il + dx, step).clamp(-o.x0, (o.sw - 10.0 - o.ir.max(0.0)).max(-o.x0));
            if (l - o.il).abs() > 1e-3 || d.begun {
                begin(w, d);
                let first = if d.hit == Hit::Left { o.il + o.first - l } else { o.first };
                put_para(w, &ParaProps { indent_left: Some(l), indent_first: Some(first), ..Default::default() }, now);
            }
        }
        Hit::Right => {
            let pos = snap(o.sw - o.ir + dx, step);
            let r = (o.sw - pos).clamp(-(o.page_w - o.x0 - o.sw).max(0.0), (o.sw - 10.0 - o.il.max(0.0)).max(0.0));
            if (r - o.ir).abs() > 1e-3 || d.begun {
                begin(w, d);
                put_para(w, &ParaProps { indent_right: Some(r), ..Default::default() }, now);
            }
        }
        Hit::Tab(i) => {
            let away = ptr.y < rect.top() - 14.0 || ptr.y > rect.bottom() + 14.0;
            d.away = away;
            let base = if i < o.tabs.len() { o.il + o.tabs[i].pos } else { d.start_pt - o.x0 };
            let a = snap(base + dx, step).clamp(o.il, o.sw);
            let mut v = o.tabs.clone();
            if i < v.len() {
                v[i].pos = a - o.il;
                if away {
                    v.remove(i);
                }
            } else if !away {
                v.push(Tab { pos: a - o.il, kind: d.kind, fill: None, dec: None });
            }
            v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            if v != o.tabs || d.begun {
                begin(w, d);
                put_para(w, &ParaProps { tabs: Some(v), ..Default::default() }, now);
            }
        }
        Hit::NewTab => {}
        Hit::Margin(side) => {
            let near = matches!(side, Side::L | Side::T);
            let delta = if d.vertical { dy } else { dx };
            let v = margin_after(near, o.edge, o.opp, o.field, delta, step);
            if (v - o.field).abs() > 1e-3 || d.begun {
                begin(w, d);
                let fld = o.fld;
                if let Some(ps) = w.d.styles.page_style_mut(&o.style) {
                    set_field(&mut ps.p, fld, v);
                }
                w.touch(now);
            }
        }
        Hit::Col(edge) => {
            let step_dx = (ptr.x - d.last.x) / k;
            if step_dx.abs() > 1e-4 {
                begin(w, d);
                table::move_col_edge(&mut w.d, o.table.0, o.table.1, edge, step_dx);
                w.touch(now);
            }
        }
        Hit::PageCol(edge) => {
            let step_dx = (ptr.x - d.last.x) / k;
            if step_dx.abs() > 1e-4 {
                begin(w, d);
                let cols = if o.pc_src != 0 { w.d.sections.get_mut(&o.pc_src).map(|s| &mut s.cols) } else { w.d.styles.page_style_mut(&o.style).map(|ps| &mut ps.p.cols) };
                if let Some(cols) = cols {
                    notes::move_column_edge(cols, o.pc_w, edge, step_dx);
                }
                w.touch(now);
            }
        }
    }
    d.last = ptr;
}

// ------------------------------------------------------------------------------------------------ Zeichnen

fn tri(p: &egui::Painter, pts: [Pos2; 3], fill: Color32, stroke: Color32) {
    p.add(Shape::convex_polygon(pts.to_vec(), fill, Stroke::new(1.0, stroke)));
}

/// Tabulatormarke (Fuß auf `y1`, Spitze oben `y0`).
fn tab_mark(p: &egui::Painter, x: f32, y0: f32, y1: f32, kind: TabKind, col: Color32) {
    let st = Stroke::new(1.5, col);
    let x = x.round();
    p.line_segment([Pos2::new(x, y0), Pos2::new(x, y1)], st);
    let b = y1 - 0.5;
    let (a, z) = match kind {
        TabKind::Left => (x, x + 5.0),
        TabKind::Right => (x - 5.0, x),
        TabKind::Center | TabKind::Decimal => (x - 5.0, x + 5.0),
    };
    p.line_segment([Pos2::new(a, b), Pos2::new(z, b)], st);
    if kind == TabKind::Decimal {
        p.circle_filled(Pos2::new(x + 3.0, y0 + (y1 - y0) * 0.45), 1.2, col);
    }
}

/// Schwebendes Wertefeld neben dem Zeiger.
fn bubble(ctx: &egui::Context, at: Pos2, text: &str) {
    let p = pal();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("w-ruler-bubble")));
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(crate::style::fs::SMALL), c(p.text));
    let r = Rect::from_min_size(at, g.size() + Vec2::new(10.0, 6.0));
    painter.rect_filled(r, crate::style::btn_r(), c(p.card));
    painter.rect_stroke(r, crate::style::btn_r(), Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
    painter.galley(r.min + Vec2::new(5.0, 3.0), g, c(p.text));
}

/// Sichtbarer Bereich der Dokumentansicht (waagerecht, senkrecht) ∩ Leiste.
fn clip_of(w: &Writer, rect: Rect) -> Rect {
    let v = w.geo.view;
    if v.is_positive() { rect.intersect(v.expand2(Vec2::new(if rect.width() > rect.height() { 0.0 } else { 1e5 }, if rect.width() > rect.height() { 1e5 } else { 0.0 }))) } else { rect }
}

/// Text zum Hinweis und zur Anzeige beim Ziehen.
fn hint(hit: Hit, m: &Marks, g: &G, unit: Unit, tabs: &[Tab], vertical: bool) -> String {
    match hit {
        Hit::First => format!("Erstzeileneinzug: {}", fmt_len(m.il + m.fi, unit)),
        Hit::Left => format!("Linker Einzug: {}", fmt_len(m.il, unit)),
        Hit::Both => format!("Linker Einzug samt Erstzeile verschieben: {}", fmt_len(m.il, unit)),
        Hit::Right => format!("Rechter Einzug: {}", fmt_len(m.ir, unit)),
        Hit::Tab(i) => match tabs.get(i) {
            Some(t) => format!("Tabulator ({}) bei {} – ziehen verschiebt, herausziehen löscht, Doppelklick öffnet „Absatz“", kind_name(t.kind), fmt_len(t.pos, unit)),
            None => "Neuer Tabulator".into(),
        },
        Hit::NewTab => "Klicken setzt einen Tabulator".into(),
        Hit::Margin(s) => {
            let (name, v) = match (s, vertical) {
                (Side::L, _) => ("links", g.bx),
                (Side::R, _) => ("rechts", g.pw - g.bx - g.bw),
                (Side::T, _) => ("oben", g.by),
                (Side::B, _) => ("unten", g.ph - g.by - g.bh),
            };
            format!("Seitenrand {name}: {} – Doppelklick öffnet „Seitenvorlage“", fmt_len(v, unit))
        }
        Hit::Col(_) => "Spaltengrenze der Tabelle ziehen".into(),
        Hit::PageCol(_) => if g.pc_src != 0 { "Spaltengrenze des Bereichs ziehen".into() } else { "Spaltengrenze der Seite ziehen – Doppelklick öffnet „Seitenvorlage“".into() },
    }
}

/// Waagerechtes Lineal.
fn hruler(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let ctx = ui.ctx().clone();
    let unit = widgets::unit(&ctx);
    let rect = ui.max_rect();
    let ro = w.read_only();
    let main = Rect::from_min_max(Pos2::new(rect.left() + H, rect.top()), rect.max);
    let resp = ui.interact(main, Id::unique("w-ruler-h"), if ro { Sense::hover() } else { Sense::click_and_drag() });
    let corner = Rect::from_min_size(rect.min, Vec2::splat(H));
    let cr = ui.interact(corner, Id::unique("w-ruler-kind"), if ro { Sense::hover() } else { Sense::click() });
    let alt = ui.input(|i| i.modifiers.alt);
    let ptr = ui.input(|i| i.pointer.latest_pos());
    let now = sh.now;
    w.layout();
    let mut g = geom(w);
    let mut dialog: Option<Cmd> = None;

    if cr.clicked() {
        w.rulers.tab_kind = next_kind(w.rulers.tab_kind);
    }
    cr.on_hover_text(format!("Art neuer Tabulatoren: {} – Klick schaltet weiter", kind_name(w.rulers.tab_kind)));

    if let (false, Some(gg)) = (ro, g.as_ref()) {
        let m = marks(w, gg);
        // Ziehen beginnen
        if resp.drag_started() && w.rulers.drag.is_none() {
            let press = ui.input(|i| i.pointer.press_origin()).or(ptr);
            if let Some(pp) = press {
                if let Some(hit) = hit_h(&m, pp, rect.top(), true) {
                    let mut d = start_drag(w, gg, hit, pp, false);
                    if hit == Hit::NewTab {
                        d.hit = Hit::Tab(d.o.tabs.len());
                    }
                    w.rulers.drag = Some(d);
                }
            }
        }
        // Klick auf freie Stelle: Tabulator setzen
        if resp.clicked() && !resp.double_clicked() {
            if let Some(pp) = resp.interact_pointer_pos().or(ptr) {
                if hit_h(&m, pp, rect.top(), true) == Some(Hit::NewTab) {
                    let mut d = start_drag(w, gg, Hit::NewTab, pp, false);
                    d.hit = Hit::Tab(d.o.tabs.len());
                    apply(w, &mut d, pp, alt, now, unit, rect);
                    if d.begun {
                        w.changed(now);
                    }
                }
            }
        }
        if resp.double_clicked() {
            let pp = resp.interact_pointer_pos().or(ptr).unwrap_or(rect.center());
            dialog = Some(match hit_h(&m, pp, rect.top(), true) {
                Some(Hit::First | Hit::Left | Hit::Both | Hit::Right | Hit::Tab(_) | Hit::NewTab) => Cmd::ParaDialog,
                _ => Cmd::PageDialog,
            });
        }
    }
    // laufenden Zug fortsetzen
    if let Some(mut d) = w.rulers.drag.take() {
        if d.vertical {
            w.rulers.drag = Some(d);
        } else {
            if let Some(pt) = ptr {
                if resp.dragged() || resp.drag_stopped() {
                    apply(w, &mut d, pt, alt, now, unit, rect);
                }
            }
            if resp.drag_stopped() || (!resp.dragged() && !ui.input(|i| i.pointer.any_down())) {
                if d.begun {
                    w.changed(now);
                }
            } else {
                ctx.request_repaint();
                w.rulers.drag = Some(d);
            }
        }
    }
    if w.rulers.drag.is_some() {
        w.layout();
        g = geom(w);
    }

    // ---- Zeichnen ----
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, c(p.card));
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c(p.line)));
    // Feld für die Art neuer Tabulatoren
    {
        let inner = corner.shrink(3.0);
        painter.rect_filled(inner, crate::style::btn_r(), c(p.sunken));
        tab_mark(&painter, inner.center().x - 1.0, inner.top() + 3.0, inner.bottom() - 3.0, w.rulers.tab_kind, c(p.text));
    }
    let Some(g) = g else { return };
    let m = marks(w, &g);
    let clip = clip_of(w, Rect::from_min_max(Pos2::new(rect.left() + H, rect.top()), rect.max));
    let pt = painter.with_clip_rect(clip);
    let sx = |x: f32| g.pr.min.x + x * g.k;
    let (ytop, ybot) = (rect.top() + 4.0, rect.top() + 16.0);
    let page_x = (sx(0.0), sx(g.pw));
    let (mx0, mx1) = (sx(g.bx), sx(g.bx + g.bw));
    let strip = |a: f32, b: f32, col: u32| {
        pt.rect_filled(Rect::from_min_max(Pos2::new(a, ytop), Pos2::new(b, ybot)), 0.0, c(col));
    };
    strip(page_x.0, mx0, p.sunken);
    strip(mx0, mx1, p.bg);
    strip(mx1, page_x.1, p.sunken);
    pt.rect_stroke(Rect::from_min_max(Pos2::new(page_x.0, ytop), Pos2::new(page_x.1, ybot)), 0.0, Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
    // Skala
    let tcol = c(p.dim);
    let mid = (ytop + ybot) / 2.0;
    let (lo, hi) = ((clip.left() - g.pr.min.x) / g.k - g.x0, (clip.right() - g.pr.min.x) / g.k - g.x0);
    for t in ticks(unit, g.k, lo.max(-g.x0), hi.min(g.pw - g.x0)) {
        let x = sx(g.x0 + t.t);
        match &t.label {
            Some(l) => {
                pt.text(Pos2::new(x, mid), Align2::CENTER_CENTER, l, FontId::proportional(9.5), tcol);
            }
            None => {
                let hh = [0.0, 2.5, 1.7, 1.0][t.level.min(3) as usize];
                pt.line_segment([Pos2::new(x.round(), mid - hh), Pos2::new(x.round(), mid + hh)], Stroke::new(1.0, tcol));
            }
        }
    }
    // Standard-Tabstopps hinter dem letzten eigenen Tabulator
    {
        let f = w.fmt();
        let deft = if w.d.set.tab >= 1.0 { w.d.set.tab } else { 35.4 };
        if deft * g.k >= 5.0 && f.pa.tabs.is_some() {
            let last = f.pa.tabs.as_ref().and_then(|t| t.iter().map(|t| t.pos).reduce(f32::max)).unwrap_or(0.0);
            let n0 = ((last / deft).floor() as i32 + 1).max(1);
            for n in n0..n0 + 400 {
                let x = sx(g.x0 + m.il + n as f32 * deft);
                if x > clip.right() || x > m.span.1 {
                    break;
                }
                if x >= clip.left() {
                    pt.line_segment([Pos2::new(x.round(), ybot + 1.0), Pos2::new(x.round(), ybot + 3.0)], Stroke::new(1.0, tcol));
                }
            }
        }
    }
    // Spaltengrenzen der Tabelle
    let hov = if ro || w.rulers.drag.is_some() { None } else { resp.hover_pos().and_then(|pp| hit_h(&m, pp, rect.top(), true)) };
    let active = w.rulers.drag.as_ref().filter(|d| !d.vertical).map(|d| d.hit);
    let on = |h: Hit| hov == Some(h) || active == Some(h);
    for (i, x) in m.cols.iter().enumerate() {
        let col = if on(Hit::Col(i)) { c(p.accent) } else { c(p.dim) };
        pt.rect_filled(Rect::from_center_size(Pos2::new(x.round(), mid), Vec2::new(3.0, 11.0)), 1.5, col);
    }
    // Grenzen der Textspalten (Seite bzw. Bereich): breiterer Griff
    for (i, x) in m.pcols.iter().enumerate() {
        let col = if on(Hit::PageCol(i)) { c(p.accent) } else { c(p.dim) };
        pt.rect_filled(Rect::from_center_size(Pos2::new(x.round(), mid), Vec2::new(6.0, 13.0)), 2.0, col);
    }
    // Ränder: Griffe nur bei Berührung
    for (s, x) in [(Side::L, mx0), (Side::R, mx1)] {
        if on(Hit::Margin(s)) {
            pt.rect_filled(Rect::from_center_size(Pos2::new(x.round(), mid), Vec2::new(3.0, 12.0)), 1.5, c(p.accent));
        }
    }
    // Tabulatoren
    let tabs_live = w.fmt().pa.tabs.clone().unwrap_or_default();
    for (i, x) in m.tabs.iter().enumerate() {
        let col = if on(Hit::Tab(i)) { c(p.accent) } else { c(p.text) };
        tab_mark(&pt, *x, rect.top() + 10.5, rect.top() + 17.5, m.kinds[i], col);
    }
    // Einzüge
    let fill = |h: Hit| if on(h) { c(p.accent) } else { c(p.card) };
    let line = |h: Hit| if on(h) { c(p.accent) } else { c(p.text) };
    let top = rect.top();
    let (xf, xl, xr) = (m.first.round(), m.left.round(), m.right.round());
    tri(&pt, [Pos2::new(xf - 4.5, top + 1.0), Pos2::new(xf + 4.5, top + 1.0), Pos2::new(xf, top + 7.5)], fill(Hit::First), line(Hit::First));
    tri(&pt, [Pos2::new(xl, top + 11.5), Pos2::new(xl + 4.5, top + 16.0), Pos2::new(xl - 4.5, top + 16.0)], fill(Hit::Left), line(Hit::Left));
    let both = if on(Hit::Both) { Hit::Both } else { Hit::Left };
    pt.rect(Rect::from_min_max(Pos2::new(xl - 4.5, top + 16.0), Pos2::new(xl + 4.5, top + 19.0)), 1.0, fill(Hit::Both), Stroke::new(1.0, line(both)), egui::StrokeKind::Inside);
    tri(&pt, [Pos2::new(xr, top + 11.5), Pos2::new(xr + 4.5, top + 17.5), Pos2::new(xr - 4.5, top + 17.5)], fill(Hit::Right), line(Hit::Right));

    // Zeiger und Hinweis
    if let Some(d) = w.rulers.drag.as_ref().filter(|d| !d.vertical) {
        ctx.set_cursor_icon(if matches!(d.hit, Hit::Margin(_) | Hit::Col(_) | Hit::PageCol(_)) { CursorIcon::ResizeHorizontal } else { CursorIcon::Grabbing });
        if let Some(pp) = ptr {
            let txt = if d.away && matches!(d.hit, Hit::Tab(_)) { "Tabulator löschen".to_string() } else { hint(d.hit, &m, &g, unit, &tabs_live, false) };
            bubble(&ctx, Pos2::new(pp.x + 12.0, rect.bottom() + 6.0), txt.split(" – ").next().unwrap_or(""));
        }
    } else if let Some(h) = hov {
        ctx.set_cursor_icon(if matches!(h, Hit::Margin(_) | Hit::Col(_) | Hit::PageCol(_)) { CursorIcon::ResizeHorizontal } else if h == Hit::NewTab { CursorIcon::PointingHand } else { CursorIcon::Grab });
        resp.clone().on_hover_text_at_pointer(hint(h, &m, &g, unit, &tabs_live, false));
    }
    if let Some(cmd) = dialog {
        w.run(cmd, sh, &ctx);
    }
}

/// Senkrechtes Lineal: Skala ab Oberkante des Textbereichs, Ränder oben und unten ziehen.
fn vruler(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let ctx = ui.ctx().clone();
    let unit = widgets::unit(&ctx);
    let rect = ui.max_rect();
    let ro = w.read_only();
    let resp = ui.interact(rect, Id::unique("w-ruler-v"), if ro { Sense::hover() } else { Sense::click_and_drag() });
    let alt = ui.input(|i| i.modifiers.alt);
    let ptr = ui.input(|i| i.pointer.latest_pos());
    let now = sh.now;
    w.layout();
    let mut g = geom(w);
    let mut dialog = None;
    let hit_v = |g: &G, pp: Pos2| -> Option<Hit> {
        if ro {
            return None;
        }
        let (a, b) = (g.pr.min.y + g.by * g.k, g.pr.min.y + (g.by + g.bh) * g.k);
        if (pp.y - a).abs() <= 4.5 {
            Some(Hit::Margin(Side::T))
        } else if (pp.y - b).abs() <= 4.5 {
            Some(Hit::Margin(Side::B))
        } else {
            None
        }
    };
    if let Some(gg) = g.as_ref() {
        if resp.drag_started() && w.rulers.drag.is_none() {
            if let Some(pp) = ui.input(|i| i.pointer.press_origin()).or(ptr) {
                if let Some(hit) = hit_v(gg, pp) {
                    w.rulers.drag = Some(start_drag(w, gg, hit, pp, true));
                }
            }
        }
        if resp.double_clicked() && !ro {
            dialog = Some(Cmd::PageDialog);
        }
    }
    if let Some(mut d) = w.rulers.drag.take() {
        if !d.vertical {
            w.rulers.drag = Some(d);
        } else {
            if let Some(pt) = ptr {
                if resp.dragged() || resp.drag_stopped() {
                    apply(w, &mut d, pt, alt, now, unit, rect);
                }
            }
            if resp.drag_stopped() || (!resp.dragged() && !ui.input(|i| i.pointer.any_down())) {
                if d.begun {
                    w.changed(now);
                }
            } else {
                ctx.request_repaint();
                w.rulers.drag = Some(d);
            }
        }
    }
    if w.rulers.drag.is_some() {
        w.layout();
        g = geom(w);
    }

    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, c(p.card));
    painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, c(p.line)));
    let Some(g) = g else { return };
    let clip = clip_of(w, rect);
    let pt = painter.with_clip_rect(clip);
    let sy = |y: f32| g.pr.min.y + y * g.k;
    let (xl, xr) = (rect.left() + 4.0, rect.left() + 16.0);
    let (py0, py1) = (sy(0.0), sy(g.ph));
    let (my0, my1) = (sy(g.by), sy(g.by + g.bh));
    let band = |a: f32, b: f32, col: u32| pt.rect_filled(Rect::from_min_max(Pos2::new(xl, a), Pos2::new(xr, b)), 0.0, c(col));
    band(py0, my0, p.sunken);
    band(my0, my1, p.bg);
    band(my1, py1, p.sunken);
    pt.rect_stroke(Rect::from_min_max(Pos2::new(xl, py0), Pos2::new(xr, py1)), 0.0, Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
    let tcol = c(p.dim);
    let mid = (xl + xr) / 2.0;
    let (lo, hi) = ((clip.top() - g.pr.min.y) / g.k - g.by, (clip.bottom() - g.pr.min.y) / g.k - g.by);
    for t in ticks(unit, g.k, lo.max(-g.by), hi.min(g.ph - g.by)) {
        let y = sy(g.by + t.t);
        match &t.label {
            Some(l) => {
                pt.text(Pos2::new(mid, y), Align2::CENTER_CENTER, l, FontId::proportional(9.5), tcol);
            }
            None => {
                let hh = [0.0, 2.5, 1.7, 1.0][t.level.min(3) as usize];
                pt.line_segment([Pos2::new(mid - hh, y.round()), Pos2::new(mid + hh, y.round())], Stroke::new(1.0, tcol));
            }
        }
    }
    let hov = if ro || w.rulers.drag.is_some() { None } else { resp.hover_pos().and_then(|pp| hit_v(&g, pp)) };
    let active = w.rulers.drag.as_ref().filter(|d| d.vertical).map(|d| d.hit);
    for (s, y) in [(Side::T, my0), (Side::B, my1)] {
        if hov == Some(Hit::Margin(s)) || active == Some(Hit::Margin(s)) {
            pt.rect_filled(Rect::from_center_size(Pos2::new(mid, y.round()), Vec2::new(12.0, 3.0)), 1.5, c(p.accent));
        }
    }
    let mk = marks_dummy();
    if let Some(d) = w.rulers.drag.as_ref().filter(|d| d.vertical) {
        ctx.set_cursor_icon(CursorIcon::ResizeVertical);
        if let Some(pp) = ptr {
            let txt = hint(d.hit, &mk, &g, unit, &[], true);
            bubble(&ctx, Pos2::new(rect.right() + 6.0, pp.y + 8.0), txt.split(" – ").next().unwrap_or(""));
        }
    } else if let Some(h) = hov {
        ctx.set_cursor_icon(CursorIcon::ResizeVertical);
        resp.clone().on_hover_text_at_pointer(hint(h, &mk, &g, unit, &[], true));
    }
    if let Some(cmd) = dialog {
        w.run(cmd, sh, &ctx);
    }
}

/// Leere Marken (das senkrechte Lineal braucht für den Hinweistext nur die Seitenlage).
fn marks_dummy() -> Marks {
    Marks { first: 0.0, left: 0.0, right: 0.0, tabs: Vec::new(), kinds: Vec::new(), margin_l: 0.0, margin_r: 0.0, cols: Vec::new(), pcols: Vec::new(), il: 0.0, fi: 0.0, ir: 0.0, tabs_ok: false, span: (0.0, 0.0) }
}

/// Lineale als Leisten oben und (wenn `w.view.ruler_v`) links; am Handy ausgeblendet.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    if narrow(ui.ctx()) {
        return;
    }
    let fill = c(pal().card);
    egui::Panel::top("w-ruler-h").exact_size(H).frame(egui::Frame::new().fill(fill)).show(ui, |ui| hruler(w, ui, sh));
    if w.view.ruler_v {
        egui::Panel::left("w-ruler-v").exact_size(H).frame(egui::Frame::new().fill(fill)).show(ui, |ui| vruler(w, ui, sh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skala_zentimeter() {
        let t = ticks(Unit::Cm, 1.0, 0.0, 100.0);
        let labels: Vec<_> = t.iter().filter_map(|x| x.label.clone()).collect();
        assert_eq!(&labels[..4], ["0", "1", "2", "3"]);
        // zwischen 0 und 1 cm: Viertel, Halbe, Viertel
        let lv: Vec<u8> = t.iter().filter(|x| x.t > 0.1 && x.t < 28.0).map(|x| x.level).collect();
        assert_eq!(lv, vec![2, 1, 2]);
        // sehr klein: nur jede n-te Zahl, keine feinen Striche
        let t = ticks(Unit::Cm, 0.2, 0.0, 600.0);
        assert!(t.iter().all(|x| x.level <= 1));
        assert!(t.iter().filter(|x| x.label.is_some()).count() < 8);
    }

    #[test]
    fn skala_zoll_und_pt() {
        let t = ticks(Unit::Inch, 2.0, 0.0, 72.0);
        // 1/8-Striche (alle 9 pt) bei Maßstab 2: 18 px Abstand
        assert_eq!(t.iter().filter(|x| x.level == 3 && (0.0..=72.0).contains(&x.t)).count(), 4);
        assert_eq!(t.iter().filter(|x| x.level == 2).count(), 2);
        let t = ticks(Unit::Pt, 1.0, 0.0, 110.0);
        let l: Vec<_> = t.iter().filter_map(|x| x.label.clone()).collect();
        assert_eq!(&l[..3], ["0", "50", "100"]);
        assert!(ticks(Unit::Cm, 0.0, 0.0, 10.0).is_empty());
    }

    #[test]
    fn einrasten_und_raender() {
        let s = snap_step(Unit::Cm);
        assert!((s - 7.0866).abs() < 1e-3);
        assert!((snap(8.0, Some(s)) - s).abs() < 1e-4);
        assert_eq!(snap(8.0, None), 8.0);
        // linker Rand 56,7 auf A4: nach links höchstens bis 0
        assert_eq!(margin_after(true, 56.7, 538.6, 56.7, -100.0, None), 0.0);
        // nach rechts nie über „2 cm Text“
        let v = margin_after(true, 56.7, 538.6, 56.7, 1000.0, None);
        assert!((v - (538.6 - MIN_TEXT)).abs() < 1e-3);
        // rechter Rand: Kante nach rechts verkleinert den Rand
        let v = margin_after(false, 538.6, 56.7, 56.7, 20.0, None);
        assert!((v - 36.7).abs() < 1e-3);
        assert_eq!(margin_after(false, 538.6, 56.7, 56.7, 200.0, None), 0.0);
        // Raster
        let v = margin_after(true, 56.7, 538.6, 56.7, 3.0, Some(s));
        assert!((v / s - (v / s).round()).abs() < 1e-3);
    }

    #[test]
    fn tabarten_und_felder() {
        assert_eq!(next_kind(TabKind::Decimal), TabKind::Left);
        assert_eq!(field_of(Side::L, false, false), 0);
        assert_eq!(field_of(Side::L, true, true), 1);
        assert_eq!(field_of(Side::R, true, true), 0);
        assert_eq!(field_of(Side::B, true, true), 3);
        let mut p = PageProps::default();
        set_field(&mut p, 2, 10.0);
        assert_eq!(get_field(&p, 2), 10.0);
    }

    /// Fährt Frames mit dem Beispieldokument und gibt (Writer, App) zurück.
    fn setup(dark: bool) -> (Writer, crate::app::App, egui::Context) {
        let dir = tempfile::tempdir().unwrap();
        let mut st = crate::settings::Settings::default();
        st.theme = if dark { crate::settings::Theme::Dark } else { crate::settings::Theme::Light };
        let app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.keep())), st, None);
        let mut w = Writer::open(super::super::demo::sample(true), None);
        w.demo_side = Some(false);
        w.view.ruler_v = true;
        (w, app, egui::Context::default())
    }

    fn frame(w: &mut Writer, app: &mut crate::app::App, ctx: &egui::Context, t: &mut f64, size: Vec2, ev: Vec<egui::Event>, sp: Option<&mut crate::softraster::SoftPainter>) {
        *t += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(*t), focused: true, events: ev, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            crate::style::apply(ui.ctx(), &app.sh.settings);
            app.sh.now = *t;
            w.ui(ui, &mut app.sh);
        });
        if sp.is_none() {
            out.textures_delta.clear();
        }
        if let Some(sp) = sp {
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            let mut d = out.textures_delta;
            sp.paint(size.x as usize, size.y as usize, Color32::from_gray(200), &prims, 1.0, &mut d);
        }
    }

    fn mv(p: Pos2) -> egui::Event {
        egui::Event::PointerMoved(p)
    }

    fn btn(p: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    /// Ziehen am linken Seitenrand und am Erstzeileneinzug ändert das Dokument; Rückgängig stellt es in einem Schritt her.
    #[test]
    fn ziehen_aendert_dokument() {
        let (mut w, mut app, ctx) = setup(false);
        let (mut t, size) = (0.0, Vec2::new(1280.0, 800.0));
        for _ in 0..6 {
            frame(&mut w, &mut app, &ctx, &mut t, size, vec![], None);
        }
        assert!(!w.geo.pages.is_empty());
        let g = geom(&w).expect("Geometrie");
        let ruler_top = w.geo.view.min.y - H;
        let ml0 = w.d.styles.page_or_default(&g.style).p.ml;
        let undo0 = w.undo.len();
        // Rand links: Mitte des Lineals (Höhe 9 pt), 20 pt nach rechts
        let x = g.pr.min.x + g.bx * g.k;
        let y = ruler_top + 9.0;
        let (a, b) = (Pos2::new(x, y), Pos2::new(x + 20.0, y));
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(a)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![btn(a, true)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(Pos2::new(x + 8.0, y))], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(b)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![btn(b, false)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![], None);
        let ml1 = w.d.styles.page_or_default(&g.style).p.ml;
        assert!(ml1 > ml0 + 10.0 / g.k - 8.0, "Rand wächst: {ml0} -> {ml1}");
        assert_eq!(w.undo.len(), undo0 + 1, "ein Rückgängig-Schritt");
        // Erstzeileneinzug (oberes Dreieck) um 30 pt nach rechts
        let m = marks(&w, &geom(&w).unwrap());
        let (a, b) = (Pos2::new(m.first, ruler_top + 3.0), Pos2::new(m.first + 30.0, ruler_top + 3.0));
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(a)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![btn(a, true)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(Pos2::new(a.x + 10.0, a.y))], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(b)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![btn(b, false)], None);
        frame(&mut w, &mut app, &ctx, &mut t, size, vec![], None);
        let fi = w.fmt().pa.indent_first.unwrap_or(0.0);
        assert!(fi > 5.0, "Erstzeile eingerückt: {fi}");
        assert_eq!(w.undo.len(), undo0 + 2);
    }

    /// Bildschirmfotos der Lineale (von Hand: `--ignored`) nach `ruler.png` und `ruler_dunkel.png`.
    #[test]
    #[ignore]
    fn lineal_bild() {
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        for (name, dark) in [("ruler", false), ("ruler_dunkel", true)] {
            let (mut w, mut app, ctx) = setup(dark);
            let (mut t, size) = (0.0, Vec2::new(1280.0, 800.0));
            let mut sp = crate::softraster::SoftPainter::new();
            if let Some((a, b)) = owndraw_core::ownwrite::find::find_all(&w.d, "Statik, Kosten und Zeitplan", &Default::default()).first().copied() {
                w.select(a, b);
                w.set_cur(a, false);
            }
            for _ in 0..6 {
                frame(&mut w, &mut app, &ctx, &mut t, size, vec![], Some(&mut sp));
            }
            // Tabulatoren setzen und Zeiger über den Einzug halten
            let g = geom(&w).unwrap();
            let ruler_top = w.geo.view.min.y - H;
            let kinds = [TabKind::Left, TabKind::Center, TabKind::Right, TabKind::Decimal];
            let mut tabs = Vec::new();
            for (i, kd) in kinds.iter().enumerate() {
                tabs.push(Tab { pos: 100.0 + 90.0 * i as f32, kind: *kd, fill: None, dec: None });
            }
            w.begin(Edit::Other, 0.0);
            put_para(&mut w, &ParaProps { tabs: Some(tabs), indent_left: Some(28.35), indent_first: Some(-14.0), indent_right: Some(20.0), ..Default::default() }, 0.0);
            w.changed(0.0);
            let m = marks(&w, &g);
            let hover = Pos2::new(m.left, ruler_top + 14.0);
            for _ in 0..4 {
                frame(&mut w, &mut app, &ctx, &mut t, size, vec![mv(hover)], Some(&mut sp));
            }
            let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            image::RgbaImage::from_raw(size.x as u32, size.y as u32, flat).unwrap().save(format!("{dir}/{name}.png")).unwrap();
        }
    }
}
