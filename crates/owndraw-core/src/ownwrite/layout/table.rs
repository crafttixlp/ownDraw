//! Tabellen: Spaltenbreiten, Zellen (rekursiv als eigene Flüsse), Zeilenhöhen, Hintergründe, Umrandung (mit
//! Zusammenführen), Seitenumbruch zwischen Zeilen mit wiederholten Kopfzeilen und Teilen zu hoher Zeilen.

use super::engine::Pass;
use super::flow::{Flow, Sink};
use super::para::{fin, is_dark};
use super::*;
use crate::ownwrite::fill::Fill;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::collections::BTreeMap;

/// Gesetzte Zelle (Inhalt am Ursprung 0, 0 des Innenbereichs).
#[derive(Clone, Debug)]
pub(super) struct CellL {
    pub c: usize,
    pub cs: usize,
    pub rs: usize,
    pub story: u32,
    pub sink: Sink,
    /// Höhe des Inhalts.
    pub h: f32,
    /// Innenabstand links, rechts, oben, unten.
    pub pad: [f32; 4],
    pub valign: VAlign,
    pub bg: u32,
    pub fill: Fill,
    /// Umrandung links, rechts, oben, unten.
    pub bd: [Border; 4],
    /// Gedrehter Text (90 = von unten nach oben, 270 = von oben nach unten; 0 = waagerecht) und Ausdehnung des
    /// gedrehten Inhalts quer zur Zeile (wird zur Breite in der Zelle).
    pub rot: u16,
    pub across: f32,
}

fn q(v: f32) -> i64 {
    (v * 100.0).round() as i64
}

/// Umrandungen eines Tabellenstücks; bei `collapse` je Kante nur einmal (die breitere gewinnt).
#[derive(Default)]
struct Edges {
    h: BTreeMap<(i64, usize), (Border, f32, f32, f32)>,
    v: BTreeMap<(usize, i64), (Border, f32, f32, f32)>,
    plain: Vec<Item>,
}

impl Edges {
    fn put_h(&mut self, y: f32, k: usize, x0: f32, x1: f32, b: Border) {
        let e = self.h.entry((q(y), k)).or_insert((b, y, x0, x1));
        if b.visible() && (!e.0.visible() || b.w > e.0.w) {
            e.0 = b;
        }
    }
    fn put_v(&mut self, k: usize, x: f32, y0: f32, y1: f32, b: Border) {
        let e = self.v.entry((k, q(y0))).or_insert((b, x, y0, y1));
        if b.visible() && (!e.0.visible() || b.w > e.0.w) {
            e.0 = b;
        }
    }
    fn emit(self, out: &mut Vec<Item>) {
        for (_, (b, y, x0, x1)) in self.h {
            if b.visible() {
                out.push(Item::Stroke { x0, y0: y, x1, y1: y, w: b.w, color: b.color, style: b.style });
            }
        }
        for (_, (b, x, y0, y1)) in self.v {
            if b.visible() {
                out.push(Item::Stroke { x0: x, y0, x1: x, y1, w: b.w, color: b.color, style: b.style });
            }
        }
        out.extend(self.plain);
    }
}

/// Tabellenstück auf einer Seite/Spalte.
#[derive(Default)]
struct TFrag {
    rows: Vec<(usize, f32, f32)>,
    edges: Edges,
}

/// Feste Angaben einer gesetzten Tabelle.
struct TCtx {
    s: u32,
    b: usize,
    /// Versatz zur Bereichskante und Spaltengrenzen relativ zur Tabellenkante.
    off: f32,
    xs: Vec<f32>,
    x0: f32,
    hn: usize,
    collapse: bool,
    fixed: Vec<bool>,
}

impl TCtx {
    fn abs_xs(&self) -> Vec<f32> {
        self.xs.iter().map(|x| x + self.x0).collect()
    }
}

/// Spaltengrenzen (relativ) und Versatz der Tabelle in einem Bereich der Breite `avail`.
fn geometry(t: &Table, avail: f32) -> (Vec<f32>, f32) {
    let raw: Vec<f32> = if t.cols.is_empty() { vec![avail] } else { t.cols.iter().map(|v| if v.is_finite() && *v > 0.0 { v.min(20000.0) } else { 1.0 }).collect() };
    let sum: f32 = raw.iter().sum::<f32>().max(0.001);
    let ml = fin(t.p.margin_l, 0.0).clamp(0.0, 5000.0);
    let mr = fin(t.p.margin_r, 0.0).clamp(0.0, 5000.0);
    let mut ws: Vec<f32> = match t.p.align {
        TableAlign::Auto => raw.iter().map(|v| v / sum * avail).collect(),
        _ => raw,
    };
    let tw: f32 = ws.iter().sum();
    if tw < 20.0 {
        let k = 20.0 / tw.max(0.001);
        for w in &mut ws {
            *w *= k;
        }
    }
    let tw: f32 = ws.iter().sum();
    let off = match t.p.align {
        TableAlign::Auto => 0.0,
        TableAlign::Left | TableAlign::FromLeft | TableAlign::Manual => ml,
        TableAlign::Center => (avail - tw) / 2.0,
        TableAlign::Right => avail - tw - mr,
    };
    let mut xs = Vec::with_capacity(ws.len() + 1);
    let mut x = 0.0;
    xs.push(0.0);
    for w in ws {
        x += w;
        xs.push(x);
    }
    (xs, off)
}

impl<'a> Pass<'a> {
    /// Setzt alle Zellen einer Zeile (bzw. aller Zeilen `rows`).
    fn table_cells(&mut self, fl: &Flow, t: &Table, xs: &[f32], rows: std::ops::Range<usize>) -> Vec<Vec<CellL>> {
        let ncols = xs.len().saturating_sub(1);
        let nrows = t.rows.len();
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let Some(row) = t.rows.get(r) else { break };
            let mut v = Vec::new();
            for (c, cell) in row.cells.iter().enumerate().take(ncols) {
                if cell.covered {
                    continue;
                }
                let cs = (cell.cs as usize).max(1).min(ncols - c);
                let rs = (cell.rs as usize).max(1).min(nrows - r);
                let pad = cell.p.pad.map(|v| fin(v, 0.0).clamp(0.0, 1000.0));
                let iw = (xs[c + cs] - xs[c] - pad[0] - pad[1]).max(20.0);
                let fill = if cell.p.fill.is_set() { cell.p.fill.clone() } else { Fill::default() };
                let bg = if cell.p.bg != 0 {
                    cell.p.bg
                } else if row.bg != 0 {
                    row.bg
                } else {
                    t.p.bg
                };
                let dark = if fill.is_set() { is_dark(fill.approx()) } else if bg != 0 { is_dark(bg) } else { fl.dark };
                let label = fl.page_label.clone();
                let rot = if matches!(cell.p.rot, 90 | 270) { cell.p.rot } else { 0 };
                self.rtl_env.push(cell.p.dir.rtl(fl.rtl));
                let (sink, h, across) = if rot != 0 {
                    // gedreht: Zeilenlänge = feste Zeilenhöhe oder natürliche Länge des Inhalts
                    let fixed = match row.h {
                        RowHeight::Fixed(m) | RowHeight::AtLeast(m) if fin(m, 0.0) > 1.0 => Some((fin(m, 0.0) - pad[2] - pad[3]).max(20.0)),
                        _ => None,
                    };
                    let len = match fixed {
                        Some(v) => v.min(20000.0),
                        None => {
                            let (sk, _) = self.layout_story(cell.story, 2000.0, fl.root, fl.depth + 1, dark, fl.page_no, &label, None);
                            let nat = sk.lines().map(|l| l.segs.iter().map(|s| s.x + s.w).fold(0.0f32, f32::max)).fold(0.0f32, f32::max);
                            (nat + 1.0).clamp(20.0, 700.0)
                        }
                    };
                    let (sk, ch) = self.layout_story(cell.story, len, fl.root, fl.depth + 1, dark, fl.page_no, &label, None);
                    (sk, len, ch)
                } else {
                    let (sk, h) = self.layout_story(cell.story, iw, fl.root, fl.depth + 1, dark, fl.page_no, &label, None);
                    (sk, h, 0.0)
                };
                self.rtl_env.pop();
                v.push(CellL { c, cs, rs, story: cell.story, sink, h, pad, valign: cell.p.valign, bg, fill, bd: [cell.p.l, cell.p.r, cell.p.t, cell.p.b], rot, across });
            }
            out.push(v);
        }
        out
    }

    /// Höhe der ersten Zeile(n) einer Tabelle (Schätzung für „mit dem nächsten zusammenhalten“).
    pub(super) fn table_head_h(&mut self, fl: &Flow, t: &Table) -> f32 {
        let (xs, _) = geometry(t, fl.w);
        let n = (t.p.header_rows as usize + 1).min(t.rows.len());
        let cells = self.table_cells(fl, t, &xs, 0..n);
        let mut h = 0.0;
        for (r, v) in cells.iter().enumerate() {
            let mut rh = v.iter().filter(|c| c.rs == 1).map(|c| c.h + c.pad[2] + c.pad[3]).fold(1.0f32, f32::max);
            match t.rows[r].h {
                RowHeight::AtLeast(m) => rh = rh.max(fin(m, 0.0)),
                RowHeight::Fixed(m) => rh = fin(m, rh).max(1.0),
                RowHeight::Auto => {}
            }
            h += rh;
        }
        h
    }

    /// Setzt eine Tabelle; liefert „mit dem nächsten zusammenhalten“.
    pub(super) fn place_table(&mut self, fl: &mut Flow, s: u32, b: usize, t: &Table) -> bool {
        if fl.paged {
            let pend = std::mem::take(&mut fl.pending);
            if t.p.break_before == Break::Page || !t.p.page_style.is_empty() || pend == Break::Page {
                self.page_break(fl, &t.p.page_style, 0);
            } else if t.p.break_before == Break::Column || pend == Break::Column {
                self.col_break(fl);
            }
        }
        self.end_deco(fl);
        let mut gap = fl.prev_after + fin(t.p.space_before, 0.0).max(0.0);
        let (xs, off) = geometry(t, fl.w);
        let nrows = t.rows.len();
        let mut cells = self.table_cells(fl, t, &xs, 0..nrows);
        // Zeilenhöhen
        let mut rh = vec![1.0f32; nrows];
        let mut fixed = vec![false; nrows];
        for r in 0..nrows {
            for c in cells[r].iter().filter(|c| c.rs == 1) {
                rh[r] = rh[r].max(c.h + c.pad[2] + c.pad[3]);
            }
            match t.rows[r].h {
                RowHeight::AtLeast(m) => rh[r] = rh[r].max(fin(m, 0.0).min(20000.0)),
                RowHeight::Fixed(m) => {
                    rh[r] = fin(m, rh[r]).clamp(1.0, 20000.0);
                    fixed[r] = true;
                }
                RowHeight::Auto => {}
            }
        }
        for r in 0..nrows {
            for c in cells[r].iter().filter(|c| c.rs > 1) {
                let need = c.h + c.pad[2] + c.pad[3];
                let have: f32 = rh[r..r + c.rs].iter().sum();
                let last = r + c.rs - 1;
                if need > have && !fixed[last] {
                    rh[last] += need - have;
                }
            }
        }
        let mut can_break = vec![true; nrows + 1];
        for (r, v) in cells.iter().enumerate() {
            for c in v {
                for k in can_break.iter_mut().take((r + c.rs).min(nrows)).skip(r + 1) {
                    *k = false;
                }
            }
        }
        let hn = if fl.paged && t.p.split { (t.p.header_rows as usize).min(nrows.saturating_sub(1)) } else { 0 };
        let mut ctx = TCtx { s, b, off, xs, x0: fl.x + off, hn, collapse: t.p.collapse, fixed };
        // Abstand, nicht trennen, mit dem nächsten zusammenhalten
        if fl.paged && fl.fresh && !fl.doc_start {
            gap = 0.0;
        }
        let total: f32 = rh.iter().sum();
        if fl.paged && !fl.fresh {
            let avail = fl.bottom - fl.y - gap;
            let full = fl.bottom - fl.top;
            let mut need = if !t.p.split { total } else { 0.0 };
            if t.p.keep_next {
                need = total + self.next_need(fl, s, b + 1, 0);
            }
            if need > avail + 0.01 && need <= full + 0.01 {
                self.advance(fl, Break::Column, "", 0);
                gap = 0.0;
                ctx.x0 = fl.x + off;
            }
        }
        fl.y += gap;
        fl.doc_start = false;
        let mut fr = TFrag::default();
        let mut fresh_t = fl.fresh;
        let mut r = 0;
        let mut guard = 0;
        while r < nrows {
            guard += 1;
            if guard > 100_000 {
                break;
            }
            let mut e = r + 1;
            while e < nrows && !can_break[e] {
                e += 1;
            }
            let gh: f32 = rh[r..e].iter().sum();
            if fl.paged {
                let ids: Vec<u32> = cells[r..e].iter().flatten().flat_map(|c| c.sink.notes.iter().map(|n| n.1)).collect();
                let ex = if ids.is_empty() { 0.0 } else { self.notes_extra(fl, &ids, &mut Vec::new()) };
                if fl.y + gh > fl.bottom - ex + 0.01 {
                    if !fresh_t {
                        self.table_next(fl, &mut fr, &mut ctx, &mut cells, &rh);
                        fresh_t = true;
                        continue;
                    }
                    let row = &t.rows[r];
                    if e == r + 1 && r >= hn && t.p.split && t.p.row_split && !row.no_split && !ctx.fixed[r] && cells[r].iter().all(|c| c.rot == 0) {
                        self.split_row(fl, &mut fr, &mut ctx, &mut cells, &rh, r);
                        fresh_t = false;
                        r = e;
                        continue;
                    }
                }
            }
            self.put_rows(fl, &mut fr, &ctx, &mut cells, &rh, r, e, false);
            fresh_t = false;
            if !fl.paged && e < nrows {
                fl.sink.breaks.push(fl.y);
            }
            r = e;
        }
        self.close_tfrag(fl, &mut fr, &ctx);
        fl.prev_after = fin(t.p.space_after, 0.0).max(0.0);
        fl.prev_style = None;
        fl.prev_nss = false;
        fl.fresh = false;
        if fl.paged {
            if let Some(pb) = self.pages.get_mut(fl.page) {
                pb.has_body = true;
            }
        }
        t.p.keep_next
    }

    /// Schließt das Tabellenstück, wechselt den Bereich und wiederholt die Kopfzeilen.
    fn table_next(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &mut TCtx, cells: &mut [Vec<CellL>], rh: &[f32]) {
        self.close_tfrag(fl, fr, ctx);
        self.advance(fl, Break::Column, "", 0);
        ctx.x0 = fl.x + ctx.off;
        if ctx.hn > 0 {
            self.put_rows(fl, fr, ctx, cells, rh, 0, ctx.hn, true);
        }
    }

    /// Raster und Umrandung des Tabellenstücks ausgeben.
    fn close_tfrag(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &TCtx) {
        let f = std::mem::take(fr);
        if f.rows.is_empty() {
            return;
        }
        f.edges.emit(&mut fl.sink.back);
        fl.sink.grids.push(TableGrid { story: ctx.s, b: ctx.b, xs: ctx.abs_xs(), rows: f.rows, depth: fl.depth });
    }

    /// Setzt die Zeilen `r0..r1` ab `fl.y` (Kopfzeilen werden kopiert, sonst verschoben).
    #[allow(clippy::too_many_arguments)]
    fn put_rows(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &TCtx, cells: &mut [Vec<CellL>], rh: &[f32], r0: usize, r1: usize, copy: bool) {
        let mut ys = Vec::with_capacity(r1 - r0 + 1);
        let mut y = fl.y;
        for h in &rh[r0..r1] {
            ys.push(y);
            y += h;
        }
        ys.push(y);
        for r in r0..r1 {
            fr.rows.push((r, ys[r - r0], ys[r - r0 + 1]));
        }
        for r in r0..r1 {
            for i in 0..cells[r].len() {
                let (c, cs, rs) = (cells[r][i].c, cells[r][i].cs, cells[r][i].rs);
                let end = (r + rs).min(r1);
                let x = ctx.x0 + ctx.xs[c];
                let rect = Rect::new(x, ys[r - r0], ctx.xs[c + cs] - ctx.xs[c], ys[end - r0] - ys[r - r0]);
                let sink = if copy || r < ctx.hn { cells[r][i].sink.clone() } else { std::mem::take(&mut cells[r][i].sink) };
                let slots: Vec<(f32, f32)> = (r..end).map(|k| (ys[k - r0], ys[k - r0 + 1])).collect();
                let meta = cells[r][i].clone_meta();
                self.put_cell(fl, fr, ctx, &meta, r, rect, sink, ctx.fixed[r], &slots);
            }
        }
        fl.y = y;
        fl.fresh = false;
        fl.max_y = fl.max_y.max(y);
    }

    /// Eine Zelle ausgeben: Hintergrund, Inhalt (ggf. beschnitten), Fläche, Kanten.
    #[allow(clippy::too_many_arguments)]
    fn put_cell(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &TCtx, cell: &CellL, r: usize, rect: Rect, mut sink: Sink, fixed: bool, slots: &[(f32, f32)]) {
        if let Some(it) = Item::area(rect, cell.bg, &cell.fill) {
            fl.sink.back.push(it);
        }
        let avail = rect.h - cell.pad[2] - cell.pad[3];
        let h = cell.h;
        if cell.rot != 0 {
            // gedrehter Inhalt: ungedreht mittig um die Zellmitte legen und als Ganzes drehen
            let (ix, iy) = (rect.x + cell.pad[0], rect.y + cell.pad[2]);
            let (iw, ih) = ((rect.w - cell.pad[0] - cell.pad[1]).max(1.0), avail.max(1.0));
            let (cx, cy) = (ix + iw / 2.0, iy + ih / 2.0);
            let v0 = match cell.valign {
                VAlign::Top => 0.0,
                VAlign::Center => ((iw - cell.across) / 2.0).max(0.0),
                VAlign::Bottom => (iw - cell.across).max(0.0),
            };
            sink.translate(cx - ih / 2.0, cy - iw / 2.0 + v0);
            sink.regions.clear();
            sink.grids.clear();
            let deg = if cell.rot == 270 { 90.0 } else { -90.0 };
            let clip = Rect::new(cx - ih / 2.0, cy - iw / 2.0, ih, iw);
            for layer in [&mut sink.back, &mut sink.main, &mut sink.front] {
                if layer.is_empty() {
                    continue;
                }
                let inner = std::mem::take(layer);
                layer.push(Item::RotStart { deg, cx, cy, story: cell.story });
                layer.push(Item::ClipStart(clip));
                layer.extend(inner);
                layer.push(Item::ClipEnd);
                layer.push(Item::RotEnd);
            }
            self.merge(fl, sink, None);
        } else {
        let off = match cell.valign {
            VAlign::Top => 0.0,
            VAlign::Center => ((avail - h) / 2.0).max(0.0),
            VAlign::Bottom => (avail - h).max(0.0),
        };
        sink.translate(rect.x + cell.pad[0], rect.y + cell.pad[2] + off);
        let clip = fixed && h > avail + 0.5;
        self.merge(fl, sink, clip.then_some(rect));
        }
        fl.sink.regions.push(Region { r: rect, story: cell.story, kind: RegionKind::Cell { story: ctx.s, b: ctx.b, r, c: cell.c }, depth: fl.depth + 1 });
        let xs = ctx.abs_xs();
        let [bl, br, bt, bb] = cell.bd;
        if ctx.collapse {
            for k in cell.c..cell.c + cell.cs {
                fr.edges.put_h(rect.y, k, xs[k], xs[k + 1], bt);
                fr.edges.put_h(rect.bottom(), k, xs[k], xs[k + 1], bb);
            }
            for &(y0, y1) in slots {
                fr.edges.put_v(cell.c, xs[cell.c], y0, y1, bl);
                fr.edges.put_v(cell.c + cell.cs, xs[cell.c + cell.cs], y0, y1, br);
            }
        } else {
            let bd = Borders { l: bl, r: br, t: bt, b: bb, ..Borders::default() };
            super::flow::box_strokes(&mut fr.edges.plain, rect, &bd, true, true);
        }
    }

    /// Teilt eine Zeile, die höher als ein ganzer Bereich ist, zwischen Zeilen des Zellinhalts.
    fn split_row(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &mut TCtx, cells: &mut [Vec<CellL>], rh: &[f32], r: usize) {
        let mut parts: Vec<CellL> = std::mem::take(&mut cells[r]);
        let mut first = true;
        let mut fresh = true;
        let mut guard = 0;
        loop {
            guard += 1;
            let avail = fl.bottom - fl.y;
            let mut need = parts.iter().map(|c| c.h + c.pad[2] + c.pad[3]).fold(1.0f32, f32::max);
            if first {
                need = need.max(rh[r]);
            }
            if need <= avail + 0.01 || guard > 5000 {
                self.put_parts(fl, fr, ctx, &mut parts, r, need);
                return;
            }
            let padb = parts.iter().map(|c| c.pad[3]).fold(0.0f32, f32::max);
            let mut cut = avail - padb;
            for _ in 0..64 {
                let mut changed = false;
                for c in &parts {
                    for l in c.sink.lines() {
                        let (y0, y1) = (l.y + c.pad[2], l.y + l.h + c.pad[2]);
                        if y0 < cut - 0.01 && y1 > cut + 0.01 {
                            cut = y0;
                            changed = true;
                        }
                    }
                    for g in &c.sink.grids {
                        for &(_, a, bb) in &g.rows {
                            let (y0, y1) = (a + c.pad[2], bb + c.pad[2]);
                            if y0 < cut - 0.01 && y1 > cut + 0.01 {
                                cut = y0;
                                changed = true;
                            }
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            let minpad = parts.iter().map(|c| c.pad[2]).fold(0.0f32, f32::max);
            if cut <= minpad + 0.5 {
                if fresh {
                    self.put_parts(fl, fr, ctx, &mut parts, r, need);
                    return;
                }
                self.table_next(fl, fr, ctx, cells, rh);
                fresh = true;
                continue;
            }
            let mut tops = Vec::with_capacity(parts.len());
            for c in &mut parts {
                let at = (cut - c.pad[2]).max(0.0);
                let (top, mut rest) = std::mem::take(&mut c.sink).split(at);
                rest.translate(0.0, -at);
                let th = at.min(c.h);
                c.h = (c.h - at).max(0.0);
                c.sink = rest;
                tops.push(CellL { sink: top, h: th, valign: VAlign::Top, ..c.clone_meta() });
            }
            self.put_parts(fl, fr, ctx, &mut tops, r, avail);
            first = false;
            self.table_next(fl, fr, ctx, cells, rh);
            fresh = true;
        }
    }

    /// Setzt Teilstücke einer Zeile mit Höhe `h` ab `fl.y`.
    fn put_parts(&mut self, fl: &mut Flow, fr: &mut TFrag, ctx: &TCtx, parts: &mut [CellL], r: usize, h: f32) {
        let y = fl.y;
        fr.rows.push((r, y, y + h));
        for c in parts.iter_mut() {
            let rect = Rect::new(ctx.x0 + ctx.xs[c.c], y, ctx.xs[c.c + c.cs] - ctx.xs[c.c], h);
            let sink = std::mem::take(&mut c.sink);
            let meta = c.clone_meta();
            self.put_cell(fl, fr, ctx, &meta, r, rect, sink, false, &[(y, y + h)]);
        }
        fl.y = y + h;
        fl.fresh = false;
        fl.max_y = fl.max_y.max(fl.y);
    }
}

impl CellL {
    /// Kopie ohne Inhalt.
    fn clone_meta(&self) -> CellL {
        CellL { sink: Sink::default(), ..self.clone_shallow() }
    }
    fn clone_shallow(&self) -> CellL {
        CellL { c: self.c, cs: self.cs, rs: self.rs, story: self.story, sink: Sink::default(), h: self.h, pad: self.pad, valign: self.valign, bg: self.bg, fill: self.fill.clone(), bd: self.bd, rot: self.rot, across: self.across }
    }
}
