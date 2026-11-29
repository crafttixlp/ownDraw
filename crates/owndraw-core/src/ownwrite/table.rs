//! Tabellen: einfügen, Zeilen/Spalten, verbinden/teilen, Breiten, Sortieren, Text↔Tabelle, Tabellenvorlagen, Formeln.
//!
//! Eine Tabelle wird über `(story, b)` angesprochen (Story und Blockindex der Tabelle). Das Raster ist immer
//! rechteckig; verbundene Zellen haben `cs`/`rs` > 1, die überdeckten Zellen `covered` und eine eigene (leere) Story.

use super::fonts::{self, FontKey};
use super::model::*;
use super::props::*;
use super::style::{CellFmt, TableStyle};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

/// Mindestbreite einer Spalte beim Ziehen (pt).
const MIN_COL: f32 = 14.0;

/// Eine Zelle: Story und Blockindex der Tabelle, Zeile, Spalte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPos {
    pub story: u32,
    pub b: usize,
    pub r: usize,
    pub c: usize,
}

/// Zelle zu einer Zellen-Story (über [`Doc::owner`]).
pub fn cell_pos(doc: &Doc, cell_story: u32) -> Option<CellPos> {
    match doc.owner(cell_story) {
        Owner::Cell { story, b, r, c } => Some(CellPos { story, b, r, c }),
        _ => None,
    }
}

/// Einstellungen für neue Tabellen.
#[derive(Clone, Debug, PartialEq)]
pub struct TableOpts {
    /// Erste Zeile als Überschrift (Absatzvorlage „Tabellenüberschrift“, `header_rows = 1`).
    pub header: bool,
    /// Tabellenvorlage (leer = keine).
    pub style: String,
    /// Gesamtbreite in pt.
    pub width: f32,
    /// Mit Rahmenlinien.
    pub borders: bool,
}

impl Default for TableOpts {
    fn default() -> Self {
        TableOpts { header: true, style: String::new(), width: 481.9, borders: true }
    }
}

// ---------------------------------------------------------------- Hilfen

/// Nächster Absatz ab Block `b` (sonst rückwärts); Cursorposition darin. Für Positionen, die auf einer Tabelle stehen.
pub fn near_para(doc: &Doc, s: u32, b: usize) -> Pos {
    let st = doc.story(s);
    let n = st.len();
    let b = b.min(n.saturating_sub(1));
    for i in b..n {
        if st.para(i).is_some() {
            return Pos::new(s, i, 0);
        }
    }
    for i in (0..b).rev() {
        if let Some(p) = st.para(i) {
            return Pos::new(s, i, p.len());
        }
    }
    Pos::new(s, 0, 0)
}

/// Begrenzte Position, die garantiert in einem Absatz liegt.
pub fn para_pos(doc: &Doc, pos: Pos) -> Pos {
    let pos = doc.clamp(pos);
    if doc.story(pos.s).para(pos.b).is_some() {
        pos
    } else {
        near_para(doc, pos.s, pos.b)
    }
}

/// Kopie des ersten Absatzes einer Zelle ohne Text (Vorlage und Formatierung bleiben, Umbrüche nicht).
fn blank_like(p: &Para, style: Option<&str>) -> Para {
    let a = p.attr_at(0);
    let mut pp = p.p.clone();
    pp.break_before = None;
    pp.break_after = None;
    pp.page_style = None;
    pp.page_number = None;
    Para { style: style.map(String::from).unwrap_or_else(|| p.style.clone()), p: pp, runs: vec![Run { t: String::new(), a: Attr { p: a.p, cs: a.cs, ..Default::default() } }], ..Para::default() }
}

fn story_of_para(doc: &mut Doc, p: Para) -> u32 {
    let id = doc.id();
    doc.stories.insert(id, Story { blocks: vec![Block::para(p)] });
    id
}

/// Vorlage für neue Zellen.
struct Tmpl {
    para: Para,
    props: CellProps,
}

fn tmpl_of(doc: &Doc, c: &Cell, style: Option<&str>) -> Tmpl {
    let para = doc.story(c.story).blocks.iter().find_map(Block::as_para).map(|p| blank_like(p, style)).unwrap_or_else(|| Para::new(style.unwrap_or("Tabelleninhalt")));
    let mut props = c.p.clone();
    props.formula.clear();
    Tmpl { para, props }
}

fn make_cell(doc: &mut Doc, t: &Tmpl, covered: bool) -> Cell {
    Cell { story: story_of_para(doc, t.para.clone()), cs: 1, rs: 1, covered, p: t.props.clone() }
}

fn valid(t: &Table) -> bool {
    !t.cols.is_empty() && !t.rows.is_empty() && t.rows.iter().all(|r| r.cells.len() == t.cols.len())
}

/// Bearbeitet eine Kopie der Tabelle und schreibt sie zurück (nur bei gültigem Raster).
fn edit<R>(doc: &mut Doc, s: u32, b: usize, f: impl FnOnce(&mut Doc, &mut Table) -> R) -> Option<R> {
    let mut t = doc.table(s, b)?.clone();
    if !valid(&t) {
        return None;
    }
    let r = f(doc, &mut t);
    if doc.table(s, b).is_some_and(|x| *x != t) {
        if let Some(x) = doc.table_mut(s, b) {
            *x = t;
        }
    }
    Some(r)
}

fn table_names(doc: &Doc) -> BTreeSet<String> {
    let mut v = BTreeSet::new();
    for st in doc.stories.values() {
        for blk in &st.blocks {
            if let Block::Table(t) = blk {
                v.insert(t.p.name.clone());
            }
        }
    }
    v
}

/// Freier Name „Tabelle1“, „Tabelle2“ …
fn next_table_name(doc: &Doc) -> String {
    let names = table_names(doc);
    (1..).map(|i| format!("Tabelle{i}")).find(|n| !names.contains(n)).unwrap_or_default()
}

fn story_empty(doc: &Doc, s: u32) -> bool {
    let st = doc.story(s);
    st.blocks.len() == 1 && st.blocks[0].as_para().is_some_and(Para::is_empty)
}

/// Raster-Ursprung einer Zelle (siehe [`Table::origin`]).
fn g_origin(g: &[Vec<Cell>], r: usize, c: usize) -> (usize, usize) {
    let cov = |r: usize, c: usize| g.get(r).and_then(|row| row.get(c));
    if !cov(r, c).is_some_and(|x| x.covered) {
        return (r, c);
    }
    for rr in (0..=r).rev() {
        for cc in (0..=c).rev() {
            if let Some(x) = cov(rr, cc) {
                if !x.covered && rr + x.rs as usize > r && cc + x.cs as usize > c {
                    return (rr, cc);
                }
            }
        }
    }
    (r, c)
}

fn take_grid(t: &mut Table) -> Vec<Vec<Cell>> {
    t.rows.iter_mut().map(|r| std::mem::take(&mut r.cells)).collect()
}

fn put_grid(t: &mut Table, g: Vec<Vec<Cell>>) {
    for (r, cells) in t.rows.iter_mut().zip(g) {
        r.cells = cells;
    }
}

/// Vertauscht Zeilen und Spalten (samt Spannen); so dient dieselbe Raster-Logik für Zeilen und Spalten.
fn transpose(g: Vec<Vec<Cell>>) -> Vec<Vec<Cell>> {
    let nr = g.len();
    let nc = g.first().map_or(0, Vec::len);
    let mut out: Vec<Vec<Cell>> = (0..nc).map(|_| Vec::with_capacity(nr)).collect();
    for row in g {
        for (c, mut x) in row.into_iter().enumerate() {
            std::mem::swap(&mut x.cs, &mut x.rs);
            if let Some(o) = out.get_mut(c) {
                o.push(x);
            }
        }
    }
    out
}

/// Fügt `n` Zeilen vor Zeile `at` ein. Zellen, die über die Einfügestelle reichen, wachsen (`rs += n`), ihre neuen
/// Rasterplätze sind überdeckt. `mk(spalte, überdeckt)` liefert die neuen Zellen.
fn grid_insert(g: &mut Vec<Vec<Cell>>, at: usize, n: usize, mk: &mut dyn FnMut(usize, bool) -> Cell) {
    let nrows = g.len();
    if nrows == 0 || n == 0 {
        return;
    }
    let at = at.min(nrows);
    let ncols = g[0].len();
    let mut cov = vec![false; ncols];
    let mut span = BTreeSet::new();
    if at > 0 && at < nrows {
        for c in 0..ncols {
            if g[at].get(c).is_some_and(|x| x.covered) {
                let (or, oc) = g_origin(g, at, c);
                if or < at && g.get(or).and_then(|r| r.get(oc)).is_some_and(|x| !x.covered) {
                    span.insert((or, oc));
                    cov[c] = true;
                }
            }
        }
    }
    for k in 0..n {
        let row: Vec<Cell> = (0..ncols).map(|c| mk(c, cov[c])).collect();
        g.insert(at + k, row);
    }
    for (or, oc) in span {
        if let Some(x) = g.get_mut(or).and_then(|r| r.get_mut(oc)) {
            x.rs = x.rs.saturating_add(n as u16);
        }
    }
}

/// Löscht die Rasterzeilen `r0..=r1` (nicht alle). Zellen darüber schrumpfen; Zellen, die in die gelöschten Zeilen
/// beginnen und darunter weitergehen, rücken (mit Inhalt) in die erste Zeile danach.
fn grid_delete(g: &mut Vec<Vec<Cell>>, r0: usize, r1: usize) {
    let nr = g.len();
    if nr == 0 || r0 > r1 || r1 >= nr {
        return;
    }
    let mut shrink = Vec::new();
    let mut shift = Vec::new();
    for r in 0..nr {
        for (c, x) in g[r].iter().enumerate() {
            if x.covered {
                continue;
            }
            let end = r + (x.rs.max(1)) as usize;
            if r < r0 {
                if end > r0 {
                    shrink.push((r, c, end.min(r1 + 1) - r0));
                }
            } else if r <= r1 && end > r1 + 1 {
                shift.push((r, c));
            }
        }
    }
    for (r, c, k) in shrink {
        g[r][c].rs = g[r][c].rs.saturating_sub(k as u16).max(1);
    }
    for (r, c) in shift {
        let mut cell = g[r][c].clone();
        let end = r + cell.rs as usize;
        cell.rs = end.saturating_sub(r1 + 1).max(1) as u16;
        cell.covered = false;
        if let Some(slot) = g.get_mut(r1 + 1).and_then(|row| row.get_mut(c)) {
            *slot = cell;
        }
    }
    g.drain(r0..=r1);
}

/// Teilt die Zelle `(rr, cc)` (unverbunden) in `n` Zeilen: fügt `n-1` Rasterzeilen darunter ein; alle anderen Zellen
/// der Zeile wachsen mit, sodass optisch nur diese Zelle geteilt ist. `mk(überdeckt)` liefert neue Zellen.
fn grid_split(g: &mut Vec<Vec<Cell>>, rr: usize, cc: usize, n: usize, mk: &mut dyn FnMut(bool) -> Cell) {
    let nrows = g.len();
    if rr >= nrows || n < 2 {
        return;
    }
    let ncols = g[0].len();
    let n1 = n - 1;
    let mut bump = BTreeSet::new();
    for c in 0..ncols {
        if c == cc {
            continue;
        }
        let (or, oc) = g_origin(g, rr, c);
        if let Some(x) = g.get(or).and_then(|r| r.get(oc)) {
            if or + x.rs.max(1) as usize - 1 == rr {
                bump.insert((or, oc));
            }
        }
    }
    grid_insert(g, rr + 1, n1, &mut |c, _| mk(c != cc));
    for (or, oc) in bump {
        if let Some(x) = g.get_mut(or).and_then(|r| r.get_mut(oc)) {
            x.rs = x.rs.saturating_add(n1 as u16);
        }
    }
}

/// Normalisiertes, begrenztes und auf ganze verbundene Zellen erweitertes Rechteck.
fn rect(t: &Table, r0: usize, c0: usize, r1: usize, c1: usize) -> Option<(usize, usize, usize, usize)> {
    let (nr, nc) = (t.nrows(), t.ncols());
    if nr == 0 || nc == 0 {
        return None;
    }
    let (mut r0, mut r1) = (r0.min(r1), r0.max(r1));
    let (mut c0, mut c1) = (c0.min(c1), c0.max(c1));
    if r0 >= nr || c0 >= nc {
        return None;
    }
    r1 = r1.min(nr - 1);
    c1 = c1.min(nc - 1);
    loop {
        let (a0, b0, a1, b1) = (r0, c0, r1, c1);
        for r in a0..=a1 {
            for c in b0..=b1 {
                let (or, oc) = t.origin(r, c);
                if let Some(x) = t.cell(or, oc) {
                    r0 = r0.min(or);
                    c0 = c0.min(oc);
                    r1 = r1.max((or + x.rs.max(1) as usize - 1).min(nr - 1));
                    c1 = c1.max((oc + x.cs.max(1) as usize - 1).min(nc - 1));
                }
            }
        }
        if (a0, b0, a1, b1) == (r0, c0, r1, c1) {
            break;
        }
    }
    Some((r0, c0, r1, c1))
}

// ---------------------------------------------------------------- Einfügen und Löschen

/// Baut eine leere Tabelle mit eigenen Zellen-Stories.
fn make_table(doc: &mut Doc, rows: usize, cols: usize, o: &TableOpts) -> Table {
    let rows = rows.clamp(1, 10000);
    let cols = cols.clamp(1, 100);
    let w = if o.width.is_finite() && o.width > 1.0 { o.width } else { 481.9 };
    let mut cp = CellProps::default();
    if !o.borders {
        cp.l = Border::NONE;
        cp.r = Border::NONE;
        cp.t = Border::NONE;
        cp.b = Border::NONE;
    }
    let mut trs = Vec::with_capacity(rows);
    for r in 0..rows {
        let style = if o.header && r == 0 { "Tabellenüberschrift" } else { "Tabelleninhalt" };
        let cells = (0..cols).map(|_| Cell { story: doc.new_story(style), p: cp.clone(), ..Default::default() }).collect();
        trs.push(Row { cells, ..Default::default() });
    }
    let p = TableProps { name: next_table_name(doc), header_rows: u8::from(o.header), ..Default::default() };
    Table { p, cols: vec![w / cols as f32; cols], rows: trs, ..Default::default() }
}

/// Setzt die Tabelle an `pos` in die Story (teilt den Absatz) und liefert ihren Blockindex.
fn place_table(doc: &mut Doc, pos: Pos, mut t: Table) -> usize {
    let pos = doc.clamp(pos);
    let st = doc.story_mut(pos.s);
    let idx = match st.blocks.get(pos.b) {
        Some(Block::Table(_)) => {
            if pos.o == 0 {
                pos.b
            } else {
                pos.b + 1
            }
        }
        Some(Block::Para(p)) => {
            t.sec = p.sec;
            if pos.o == 0 {
                pos.b
            } else if pos.o >= p.len() {
                pos.b + 1
            } else {
                let tail = st.para_mut(pos.b).map(|p| p.split_off(pos.o));
                if let Some(tail) = tail {
                    st.blocks.insert(pos.b + 1, Block::para(tail));
                }
                pos.b + 1
            }
        }
        None => st.blocks.len(),
    };
    st.blocks.insert(idx.min(st.blocks.len()), Block::table(t));
    st.fix();
    idx
}

fn first_cell_pos(doc: &Doc, s: u32, b: usize) -> Pos {
    match doc.table(s, b).and_then(|t| t.cell(0, 0)) {
        Some(c) => Pos::new(c.story, 0, 0),
        None => near_para(doc, s, b),
    }
}

/// Fügt eine Tabelle ein: teilt den Absatz bei `pos` wenn nötig; danach bleibt ein Absatz. Rückgabe: Anfang der
/// ersten Zelle.
pub fn insert_table(doc: &mut Doc, pos: Pos, rows: usize, cols: usize, o: &TableOpts) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let t = make_table(doc, rows, cols, o);
    let b = place_table(doc, pos, t);
    let s = doc.clamp(pos).s;
    if !o.style.is_empty() {
        apply_style(doc, s, b, &o.style);
        if !o.borders {
            let (nr, nc) = doc.table(s, b).map_or((1, 1), |t| (t.nrows(), t.ncols()));
            set_borders(doc, s, b, 0, 0, nr.saturating_sub(1), nc.saturating_sub(1), BorderSet::None, Border::NONE);
        }
    }
    first_cell_pos(doc, s, b)
}

/// Löscht die Tabelle; Rückgabe: Cursorposition an ihrer Stelle.
pub fn delete_table(doc: &mut Doc, story: u32, b: usize) -> Pos {
    if doc.table(story, b).is_none() {
        return doc.clamp(Pos::new(story, b, 0));
    }
    let st = doc.story_mut(story);
    st.blocks.remove(b);
    st.fix();
    doc.gc();
    near_para(doc, story, b)
}

/// Fügt `n` Zeilen vor/hinter der Zeile der Zelle ein (hinter einer verbundenen Zelle: hinter ihrer letzten Zeile).
pub fn insert_rows(doc: &mut Doc, cp: &CellPos, n: usize, after: bool) {
    let n = n.min(1000);
    if n == 0 {
        return;
    }
    let cp = *cp;
    edit(doc, cp.story, cp.b, |doc, t| {
        let (nr, nc) = (t.nrows(), t.ncols());
        let (or, oc) = t.origin(cp.r.min(nr - 1), cp.c.min(nc - 1));
        let rs = t.cell(or, oc).map_or(1, |x| x.rs.max(1) as usize);
        let at = if after { (or + rs).min(nr) } else { or };
        let ref_r = if after { at.saturating_sub(1) } else { at.min(nr - 1) };
        let hr = t.p.header_rows as usize;
        let in_header = at < hr;
        let style = if ref_r < hr && !in_header { Some("Tabelleninhalt") } else { None };
        let tm: Vec<Tmpl> = (0..nc)
            .map(|c| {
                let (a, b) = t.origin(ref_r, c);
                tmpl_of(doc, t.cell(a, b).unwrap_or(&Cell::default()), style)
            })
            .collect();
        let rr = t.rows[ref_r].clone();
        let mut g = take_grid(t);
        grid_insert(&mut g, at, n, &mut |c, cov| make_cell(doc, &tm[c], cov));
        for _ in 0..n {
            t.rows.insert(at, Row { h: rr.h, cells: Vec::new(), no_split: rr.no_split, bg: rr.bg });
        }
        put_grid(t, g);
        if in_header {
            t.p.header_rows = (hr + n).min(255) as u8;
        }
    });
}

/// Fügt `n` Spalten vor/hinter der Spalte der Zelle ein. Die Gesamtbreite bleibt: alle Spalten geben anteilig ab.
pub fn insert_cols(doc: &mut Doc, cp: &CellPos, n: usize, after: bool) {
    let n = n.min(100);
    if n == 0 {
        return;
    }
    let cp = *cp;
    edit(doc, cp.story, cp.b, |doc, t| {
        let (nr, nc) = (t.nrows(), t.ncols());
        let (or, oc) = t.origin(cp.r.min(nr - 1), cp.c.min(nc - 1));
        let cs = t.cell(or, oc).map_or(1, |x| x.cs.max(1) as usize);
        let at = if after { (oc + cs).min(nc) } else { oc };
        let ref_c = if after { at.saturating_sub(1) } else { at.min(nc - 1) };
        let tm: Vec<Tmpl> = (0..nr)
            .map(|r| {
                let (a, b) = t.origin(r, ref_c);
                tmpl_of(doc, t.cell(a, b).unwrap_or(&Cell::default()), None)
            })
            .collect();
        let mut g = transpose(take_grid(t));
        grid_insert(&mut g, at, n, &mut |r, cov| make_cell(doc, &tm[r], cov));
        put_grid(t, transpose(g));
        let total: f32 = t.cols.iter().sum();
        let total = if total > 0.0 { total } else { 50.0 * nc as f32 };
        let nn = (nc + n) as f32;
        let scale = nc as f32 / nn;
        for c in &mut t.cols {
            *c = if *c > 0.0 { *c * scale } else { total / nn };
        }
        for _ in 0..n {
            t.cols.insert(at, total / nn);
        }
    });
}

fn cursor_in_cell(doc: &Doc, s: u32, b: usize, r: usize, c: usize) -> Pos {
    let Some(t) = doc.table(s, b) else { return near_para(doc, s, b) };
    if t.nrows() == 0 || t.ncols() == 0 {
        return near_para(doc, s, b);
    }
    let (or, oc) = t.origin(r.min(t.nrows() - 1), c.min(t.ncols() - 1));
    match t.cell(or, oc) {
        Some(x) => Pos::new(x.story, 0, 0),
        None => near_para(doc, s, b),
    }
}

/// Löscht die Zeilen `r0..=r1`; die letzte Zeile weg → Tabelle weg. Rückgabe: gültige Cursorposition.
pub fn delete_rows(doc: &mut Doc, story: u32, b: usize, r0: usize, r1: usize) -> Pos {
    let Some(t) = doc.table(story, b) else { return doc.clamp(Pos::new(story, b, 0)) };
    let n = t.nrows();
    let (r0, r1) = (r0.min(r1), r0.max(r1));
    if n == 0 || r0 >= n || !valid(t) {
        return cursor_in_cell(doc, story, b, 0, 0);
    }
    let r1 = r1.min(n - 1);
    if r0 == 0 && r1 == n - 1 {
        return delete_table(doc, story, b);
    }
    edit(doc, story, b, |_, t| {
        let mut g = take_grid(t);
        grid_delete(&mut g, r0, r1);
        t.rows.drain(r0..=r1);
        put_grid(t, g);
        let hr = t.p.header_rows as usize;
        let over = hr.min(r1 + 1).saturating_sub(r0);
        t.p.header_rows = (hr - over) as u8;
    });
    doc.gc();
    cursor_in_cell(doc, story, b, r0, 0)
}

/// Löscht die Spalten `c0..=c1`; die letzte Spalte weg → Tabelle weg. Rückgabe: gültige Cursorposition.
pub fn delete_cols(doc: &mut Doc, story: u32, b: usize, c0: usize, c1: usize) -> Pos {
    let Some(t) = doc.table(story, b) else { return doc.clamp(Pos::new(story, b, 0)) };
    let n = t.ncols();
    let (c0, c1) = (c0.min(c1), c0.max(c1));
    if n == 0 || c0 >= n || !valid(t) {
        return cursor_in_cell(doc, story, b, 0, 0);
    }
    let c1 = c1.min(n - 1);
    if c0 == 0 && c1 == n - 1 {
        return delete_table(doc, story, b);
    }
    edit(doc, story, b, |_, t| {
        let mut g = transpose(take_grid(t));
        grid_delete(&mut g, c0, c1);
        t.cols.drain(c0..=c1);
        put_grid(t, transpose(g));
    });
    doc.gc();
    cursor_in_cell(doc, story, b, 0, c0)
}

// ---------------------------------------------------------------- Verbinden und Teilen

/// Verbindet die Zellen im Bereich (vorher auf ganze verbundene Zellen erweitert). Die Inhalte der überdeckten Zellen
/// werden an die Ursprungszelle angehängt. `false`, wenn nur eine Zelle betroffen ist.
pub fn merge_cells(doc: &mut Doc, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize) -> bool {
    edit(doc, story, b, |doc, t| {
        let Some((r0, c0, r1, c1)) = rect(t, r0, c0, r1, c1) else { return false };
        if r0 == r1 && c0 == c1 {
            return false;
        }
        let dst = t.rows[r0].cells[c0].story;
        for r in r0..=r1 {
            for c in c0..=c1 {
                if (r, c) == (r0, c0) {
                    continue;
                }
                let src = t.rows[r].cells[c].story;
                if src == dst || t.rows[r].cells[c].covered || story_empty(doc, src) {
                    continue;
                }
                let blocks = doc.stories.get_mut(&src).map(|s| std::mem::take(&mut s.blocks)).unwrap_or_default();
                if let Some(s) = doc.stories.get_mut(&src) {
                    s.blocks = vec![Block::para(Para::new("Tabelleninhalt"))];
                }
                let dst_empty = story_empty(doc, dst);
                let d = doc.story_mut(dst);
                if dst_empty {
                    d.blocks = blocks;
                } else {
                    d.blocks.extend(blocks);
                }
                d.fix();
            }
        }
        for r in r0..=r1 {
            for c in c0..=c1 {
                if let Some(x) = t.cell_mut(r, c) {
                    if (r, c) == (r0, c0) {
                        x.cs = (c1 - c0 + 1) as u16;
                        x.rs = (r1 - r0 + 1) as u16;
                        x.covered = false;
                    } else {
                        x.cs = 1;
                        x.rs = 1;
                        x.covered = true;
                    }
                }
            }
        }
        true
    })
    .unwrap_or(false)
}

/// Löst die verbundene Zelle auf; die frei gewordenen Zellen übernehmen Hintergrund und Linien. `false`, wenn die
/// Zelle nicht verbunden ist.
pub fn unmerge(doc: &mut Doc, cp: &CellPos) -> bool {
    edit(doc, cp.story, cp.b, |_, t| {
        let (or, oc) = t.origin(cp.r.min(t.nrows() - 1), cp.c.min(t.ncols() - 1));
        let Some(x) = t.cell(or, oc).cloned() else { return false };
        if x.cs <= 1 && x.rs <= 1 {
            return false;
        }
        let mut props = x.p.clone();
        props.formula.clear();
        for r in or..(or + x.rs as usize).min(t.nrows()) {
            for c in oc..(oc + x.cs as usize).min(t.ncols()) {
                if let Some(y) = t.cell_mut(r, c) {
                    y.cs = 1;
                    y.rs = 1;
                    y.covered = false;
                    if (r, c) != (or, oc) {
                        y.p = props.clone();
                    }
                }
            }
        }
        true
    })
    .unwrap_or(false)
}

/// Teilt eine Zelle in `n` Teile. `horizontal` = nebeneinander (neue Spalten, „Horizontal“),
/// sonst untereinander (neue Zeilen). Eine verbundene Zelle wird nur aufgelöst. Die Spannen aller anderen Zellen
/// wachsen mit, sodass optisch nur diese Zelle geteilt ist.
pub fn split_cell(doc: &mut Doc, cp: &CellPos, n: usize, horizontal: bool) -> bool {
    let cp = *cp;
    let merged = doc.table(cp.story, cp.b).is_some_and(|t| t.cell(cp.r, cp.c).is_some_and(|x| x.cs > 1 || x.rs > 1));
    if merged {
        return unmerge(doc, &cp);
    }
    let n = n.min(100);
    if n < 2 {
        return false;
    }
    edit(doc, cp.story, cp.b, |doc, t| {
        if cp.r >= t.nrows() || cp.c >= t.ncols() || t.cell(cp.r, cp.c).is_some_and(|x| x.covered) {
            return false;
        }
        let tm = tmpl_of(doc, &t.rows[cp.r].cells[cp.c], None);
        let mut g = take_grid(t);
        if horizontal {
            let mut gt = transpose(g);
            grid_split(&mut gt, cp.c, cp.r, n, &mut |cov| make_cell(doc, &tm, cov));
            g = transpose(gt);
            let w = t.cols[cp.c] / n as f32;
            t.cols[cp.c] = w;
            for _ in 1..n {
                t.cols.insert(cp.c + 1, w);
            }
        } else {
            grid_split(&mut g, cp.r, cp.c, n, &mut |cov| make_cell(doc, &tm, cov));
            let mut row = t.rows[cp.r].clone();
            row.cells = Vec::new();
            row.h = match row.h {
                RowHeight::Auto => RowHeight::Auto,
                RowHeight::AtLeast(h) => RowHeight::AtLeast(h / n as f32),
                RowHeight::Fixed(h) => RowHeight::Fixed(h / n as f32),
            };
            t.rows[cp.r].h = row.h;
            for _ in 1..n {
                t.rows.insert(cp.r + 1, row.clone());
            }
        }
        put_grid(t, g);
        true
    })
    .unwrap_or(false)
}

// ---------------------------------------------------------------- Breiten und Höhen

fn lines_sum(t: &Table) -> f32 {
    t.cols.iter().sum()
}

/// Verschiebt die Grenze zwischen Spalte `edge-1` und `edge` um `dx`; Nachbarspalten bleiben ≥ 14 pt.
/// `edge == 0` bzw. die letzte Kante ändern die Tabellenbreite (Ausrichtung wird fest, `margin_l` angepasst).
pub fn move_col_edge(doc: &mut Doc, story: u32, b: usize, edge: usize, dx: f32) {
    if !dx.is_finite() {
        return;
    }
    edit(doc, story, b, |_, t| {
        let n = t.ncols();
        if edge > n {
            return;
        }
        if edge == 0 {
            let base = if matches!(t.p.align, TableAlign::FromLeft | TableAlign::Manual) { t.p.margin_l } else { 0.0 };
            let hi = t.cols[0] - MIN_COL;
            let lo = -base;
            let d = if lo > hi { 0.0 } else { dx.max(lo).min(hi) };
            t.cols[0] -= d;
            t.p.margin_l = (base + d).max(0.0);
            t.p.align = TableAlign::FromLeft;
        } else if edge == n {
            let d = dx.max(MIN_COL - t.cols[n - 1]);
            t.cols[n - 1] += d;
            match t.p.align {
                TableAlign::Auto => t.p.align = TableAlign::Left,
                TableAlign::Manual => t.p.align = TableAlign::FromLeft,
                _ => {}
            }
        } else {
            let (l, r) = (edge - 1, edge);
            let lo = MIN_COL - t.cols[l];
            let hi = t.cols[r] - MIN_COL;
            let d = if lo > hi { 0.0 } else { dx.max(lo).min(hi) };
            t.cols[l] += d;
            t.cols[r] -= d;
        }
    });
}

/// Setzt die Breite einer Spalte; der Unterschied geht zu Lasten der nächsten (bei der letzten: der vorigen) Spalte,
/// die Gesamtbreite bleibt. Bei einer einzigen Spalte ändert sich die Tabellenbreite.
pub fn set_col_width(doc: &mut Doc, story: u32, b: usize, c: usize, w: f32) {
    if !w.is_finite() {
        return;
    }
    edit(doc, story, b, |_, t| {
        let n = t.ncols();
        if c >= n {
            return;
        }
        let w = w.max(MIN_COL);
        let nb = if c + 1 < n {
            Some(c + 1)
        } else if c > 0 {
            Some(c - 1)
        } else {
            None
        };
        match nb {
            None => {
                t.cols[c] = w;
                if t.p.align == TableAlign::Auto {
                    t.p.align = TableAlign::Left;
                }
            }
            Some(nb) => {
                let mut d = w - t.cols[c];
                if d > 0.0 {
                    d = d.min((t.cols[nb] - MIN_COL).max(0.0));
                }
                t.cols[c] += d;
                t.cols[nb] -= d;
            }
        }
    });
}

/// Macht die Spalten `c0..=c1` gleich breit (Summe bleibt).
pub fn distribute_cols(doc: &mut Doc, story: u32, b: usize, c0: usize, c1: usize) {
    edit(doc, story, b, |_, t| {
        let n = t.ncols();
        let (c0, c1) = (c0.min(c1), c0.max(c1));
        if c0 >= n {
            return;
        }
        let c1 = c1.min(n - 1);
        let sum: f32 = t.cols[c0..=c1].iter().sum();
        let w = sum / (c1 - c0 + 1) as f32;
        for x in &mut t.cols[c0..=c1] {
            *x = w;
        }
    });
}

/// Geschätzte Breite des längsten Textstücks einer Zelle (pt).
fn text_width(doc: &Doc, s: u32) -> f32 {
    let mut best = 0.0f32;
    for p in doc.story(s).blocks.iter().filter_map(Block::as_para) {
        let mut cur = 0.0f32;
        for r in &p.runs {
            if r.a.inl.is_some() {
                continue;
            }
            let f = doc.styles.char_fmt(&p.style, &r.a);
            let k = FontKey::new(&f.font, f.bold, f.italic);
            let mut seg = String::new();
            for ch in r.t.chars() {
                if ch == LINE_BREAK {
                    cur += fonts::width(k, &seg, f.size);
                    best = best.max(cur);
                    cur = 0.0;
                    seg.clear();
                } else {
                    seg.push(ch);
                }
            }
            cur += fonts::width(k, &seg, f.size);
        }
        best = best.max(cur);
    }
    best
}

/// Optimale Spaltenbreiten nach der längsten Textzeile (zuzüglich Innenabstand); ist die Summe größer als `avail`,
/// werden alle Spalten verhältnismäßig verkleinert.
pub fn optimal_cols(doc: &mut Doc, story: u32, b: usize, avail: f32) {
    edit(doc, story, b, |doc, t| {
        let n = t.ncols();
        let mut w = vec![MIN_COL; n];
        for row in &t.rows {
            for (c, x) in row.cells.iter().enumerate() {
                if x.covered || x.cs > 1 {
                    continue;
                }
                let need = text_width(doc, x.story) + x.p.pad[0] + x.p.pad[1] + x.p.l.w.max(x.p.r.w) + 1.0;
                w[c] = w[c].max(need);
            }
        }
        let sum: f32 = w.iter().sum();
        if avail.is_finite() && avail > MIN_COL * n as f32 && sum > avail {
            let k = avail / sum;
            for x in &mut w {
                *x = (*x * k).max(MIN_COL);
            }
        }
        t.cols = w;
        if t.p.align == TableAlign::Auto && lines_sum(t) + 0.5 < avail {
            t.p.align = TableAlign::Left;
        }
    });
}

/// Setzt die Höhe einer Zeile.
pub fn set_row_height(doc: &mut Doc, story: u32, b: usize, r: usize, h: RowHeight) {
    edit(doc, story, b, |_, t| {
        if let Some(row) = t.rows.get_mut(r) {
            row.h = h;
        }
    });
}

/// Macht die Zeilen `r0..=r1` gleich hoch (größte vorgegebene Höhe; ohne Vorgabe bleibt alles automatisch).
pub fn distribute_rows(doc: &mut Doc, story: u32, b: usize, r0: usize, r1: usize) {
    edit(doc, story, b, |_, t| {
        let n = t.nrows();
        let (r0, r1) = (r0.min(r1), r0.max(r1));
        if r0 >= n {
            return;
        }
        let r1 = r1.min(n - 1);
        let mut best: Option<RowHeight> = None;
        let val = |h: &RowHeight| match h {
            RowHeight::Auto => 0.0,
            RowHeight::AtLeast(v) | RowHeight::Fixed(v) => *v,
        };
        for row in &t.rows[r0..=r1] {
            if val(&row.h) > best.as_ref().map_or(0.0, val) {
                best = Some(row.h);
            }
        }
        if let Some(h) = best {
            for row in &mut t.rows[r0..=r1] {
                row.h = h;
            }
        }
    });
}

// ---------------------------------------------------------------- Inhalt von Zellbereichen

/// Voller Inhaltsbereich jeder nicht überdeckten Zelle im Bereich (zeilenweise); damit wendet die Oberfläche
/// Formatierung auf Zellbereiche an.
pub fn cell_ranges(doc: &Doc, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize) -> Vec<(Pos, Pos)> {
    let Some(t) = doc.table(story, b) else { return Vec::new() };
    let Some((r0, c0, r1, c1)) = rect(t, r0, c0, r1, c1) else { return Vec::new() };
    let mut v = Vec::new();
    for r in r0..=r1 {
        for c in c0..=c1 {
            if let Some(x) = t.cell(r, c) {
                if !x.covered {
                    v.push((Pos::new(x.story, 0, 0), doc.end(x.story)));
                }
            }
        }
    }
    v
}

/// Reiner Text einer Story: Absätze durch Zeilenumbruch getrennt, eingebettete Elemente weggelassen.
fn story_text(doc: &Doc, s: u32) -> String {
    doc.story(s).plain().replace(OBJ, "")
}

/// Text einer Zelle (Absätze durch Zeilenumbruch getrennt).
pub fn cell_text(doc: &Doc, cp: &CellPos) -> String {
    match doc.table(cp.story, cp.b).and_then(|t| t.cell(cp.r, cp.c)) {
        Some(x) => story_text(doc, x.story),
        None => String::new(),
    }
}

/// Leert die Zellen im Bereich (Absatzformatierung der Zelle bleibt).
pub fn clear_cells(doc: &mut Doc, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize) {
    let Some(t) = doc.table(story, b) else { return };
    let Some((r0, c0, r1, c1)) = rect(t, r0, c0, r1, c1) else { return };
    let mut stories = Vec::new();
    for r in r0..=r1 {
        for c in c0..=c1 {
            if let Some(x) = t.cell(r, c) {
                stories.push(x.story);
            }
        }
    }
    for s in stories {
        let blank = doc.story(s).blocks.iter().find_map(Block::as_para).map(|p| blank_like(p, None)).unwrap_or_else(|| Para::new("Tabelleninhalt"));
        doc.stories.insert(s, Story { blocks: vec![Block::para(blank)] });
    }
    doc.gc();
}

// ---------------------------------------------------------------- Zellformat

/// Ändert die Eigenschaften der nicht überdeckten Zellen im Bereich.
#[allow(clippy::too_many_arguments)]
pub fn set_cell_props(doc: &mut Doc, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize, f: &dyn Fn(&mut CellProps)) {
    edit(doc, story, b, |_, t| {
        let Some((r0, c0, r1, c1)) = rect(t, r0, c0, r1, c1) else { return };
        for r in r0..=r1 {
            for c in c0..=c1 {
                if let Some(x) = t.cell_mut(r, c) {
                    if !x.covered {
                        f(&mut x.p);
                    }
                }
            }
        }
    });
}

/// Welche Linien gesetzt werden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderSet {
    /// Alle Linien im Bereich entfernen.
    None,
    /// Außenrahmen.
    Box,
    /// Außen und innen.
    All,
    /// Alle inneren Linien.
    Inner,
    InnerH,
    InnerV,
    Left,
    Right,
    Top,
    Bottom,
}

/// Waagerechte Linie über Zeile `rl` für die Spalten `c0..=c1` (setzt beide Nachbarzellen).
fn hline(t: &mut Table, rl: usize, c0: usize, c1: usize, line: Border) {
    for c in c0..=c1 {
        if rl > 0 {
            let (or, oc) = t.origin(rl - 1, c);
            if let Some(x) = t.cell_mut(or, oc) {
                if or + x.rs.max(1) as usize == rl {
                    x.p.b = line;
                }
            }
        }
        if rl < t.nrows() {
            let (or, oc) = t.origin(rl, c);
            if let Some(x) = t.cell_mut(or, oc) {
                if or == rl {
                    x.p.t = line;
                }
            }
        }
    }
}

/// Senkrechte Linie links von Spalte `cl` für die Zeilen `r0..=r1`.
fn vline(t: &mut Table, cl: usize, r0: usize, r1: usize, line: Border) {
    for r in r0..=r1 {
        if cl > 0 {
            let (or, oc) = t.origin(r, cl - 1);
            if let Some(x) = t.cell_mut(or, oc) {
                if oc + x.cs.max(1) as usize == cl {
                    x.p.r = line;
                }
            }
        }
        if cl < t.ncols() {
            let (or, oc) = t.origin(r, cl);
            if let Some(x) = t.cell_mut(or, oc) {
                if oc == cl {
                    x.p.l = line;
                }
            }
        }
    }
}

/// Setzt Linien im Zellbereich (`which`); `BorderSet::None` entfernt alle. Die angrenzende Zelle außerhalb des
/// Bereichs bekommt die gemeinsame Linie ebenfalls.
#[allow(clippy::too_many_arguments)]
pub fn set_borders(doc: &mut Doc, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize, which: BorderSet, line: Border) {
    edit(doc, story, b, |_, t| {
        let Some((r0, c0, r1, c1)) = rect(t, r0, c0, r1, c1) else { return };
        let line = if which == BorderSet::None { Border::NONE } else { line };
        let (outer, inner_h, inner_v) = match which {
            BorderSet::None | BorderSet::All => (true, true, true),
            BorderSet::Box => (true, false, false),
            BorderSet::Inner => (false, true, true),
            BorderSet::InnerH => (false, true, false),
            BorderSet::InnerV => (false, false, true),
            _ => (false, false, false),
        };
        let top = outer || which == BorderSet::Top;
        let bottom = outer || which == BorderSet::Bottom;
        let left = outer || which == BorderSet::Left;
        let right = outer || which == BorderSet::Right;
        if top {
            hline(t, r0, c0, c1, line);
        }
        if bottom {
            hline(t, r1 + 1, c0, c1, line);
        }
        if left {
            vline(t, c0, r0, r1, line);
        }
        if right {
            vline(t, c1 + 1, r0, r1, line);
        }
        if inner_h {
            for rl in r0 + 1..=r1 {
                hline(t, rl, c0, c1, line);
            }
        }
        if inner_v {
            for cl in c0 + 1..=c1 {
                vline(t, cl, r0, r1, line);
            }
        }
    });
}

fn overlay(f: &mut CellFmt, x: &CellFmt) {
    if x.bg != 0 {
        f.bg = x.bg;
    }
    if x.color != 0 {
        f.color = x.color;
    }
    f.bold |= x.bold;
    f.italic |= x.italic;
    if x.align.is_some() {
        f.align = x.align;
    }
    if x.t.is_some() {
        f.t = x.t;
    }
    if x.b.is_some() {
        f.b = x.b;
    }
    if x.l.is_some() {
        f.l = x.l;
    }
    if x.r.is_some() {
        f.r = x.r;
    }
}

/// Format, das eine Tabellenvorlage der Zelle `(r, c)` mit Ausdehnung bis `(er, ec)` zuweist.
fn style_fmt(ts: &TableStyle, (r, c): (usize, usize), (er, ec): (usize, usize), (nr, nc): (usize, usize), hr: usize) -> CellFmt {
    let mut f = ts.body.clone();
    if r < hr {
        overlay(&mut f, &ts.head);
        return f;
    }
    if let Some(x) = &ts.even {
        if (r - hr) % 2 == 1 {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.first_col {
        if c == 0 {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.last_col {
        if ec + 1 == nc {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.foot {
        if er + 1 == nr && nr - hr >= 2 {
            overlay(&mut f, x);
        }
    }
    f
}

/// Wendet eine Tabellenvorlage an: Hintergrund und Linien in den Zellen, fett/kursiv/Farbe/Ausrichtung als direkte
/// Formatierung der Zellabsätze (Reste der vorigen Vorlage werden zurückgenommen). Setzt `TableProps::style`.
pub fn apply_style(doc: &mut Doc, story: u32, b: usize, name: &str) {
    let Some(ts) = doc.styles.table_style(name).cloned() else { return };
    edit(doc, story, b, |doc, t| {
        let old = doc.styles.table_style(&t.p.style).cloned();
        let hr = t.p.header_rows as usize;
        let dims = (t.nrows(), t.ncols());
        for r in 0..dims.0 {
            for c in 0..dims.1 {
                let Some(x) = t.cell(r, c) else { continue };
                if x.covered {
                    continue;
                }
                let end = (r + x.rs.max(1) as usize - 1, c + x.cs.max(1) as usize - 1);
                let f = style_fmt(&ts, (r, c), end, dims, hr);
                let of = old.as_ref().map(|o| style_fmt(o, (r, c), end, dims, hr));
                let story_id = x.story;
                if let Some(x) = t.cell_mut(r, c) {
                    x.p.bg = f.bg;
                    if let Some(v) = f.t {
                        x.p.t = v;
                    }
                    if let Some(v) = f.b {
                        x.p.b = v;
                    }
                    if let Some(v) = f.l {
                        x.p.l = v;
                    }
                    if let Some(v) = f.r {
                        x.p.r = v;
                    }
                }
                format_cell_paras(doc, story_id, &f, of.as_ref());
            }
        }
        t.p.style = name.to_string();
    });
}

fn format_cell_paras(doc: &mut Doc, s: u32, f: &CellFmt, old: Option<&CellFmt>) {
    let Some(st) = doc.stories.get_mut(&s) else { return };
    for i in 0..st.blocks.len() {
        let Some(p) = st.para_mut(i) else { continue };
        if f.align.is_some() {
            p.p.align = f.align;
        } else if old.is_some_and(|o| o.align.is_some()) {
            p.p.align = None;
        }
        for r in &mut p.runs {
            if f.bold {
                r.a.p.bold = Some(true);
            } else if old.is_some_and(|o| o.bold) {
                r.a.p.bold = None;
            }
            if f.italic {
                r.a.p.italic = Some(true);
            } else if old.is_some_and(|o| o.italic) {
                r.a.p.italic = None;
            }
            if f.color != 0 {
                r.a.p.color = Some(f.color);
            } else if old.is_some_and(|o| o.color != 0) {
                r.a.p.color = None;
            }
        }
        p.normalize();
    }
}

// ---------------------------------------------------------------- Sortieren, Text ↔ Tabelle, Teilen/Verbinden

/// Sortiert die Zeilen nach Spalte `col` (stabil). `numeric`: nach Zahlenwert (Zeilen ohne Zahl ans Ende);
/// `skip_header`: Überschriftzeilen (mindestens die erste) bleiben oben. Tabellen mit verbundenen Zellen im
/// Sortierbereich bleiben unverändert.
pub fn sort_rows(doc: &mut Doc, story: u32, b: usize, col: usize, desc: bool, numeric: bool, skip_header: bool) {
    edit(doc, story, b, |doc, t| {
        if col >= t.ncols() {
            return;
        }
        let start = if skip_header { (t.p.header_rows as usize).max(1) } else { 0 };
        if start + 1 >= t.nrows() {
            return;
        }
        if t.rows[start..].iter().any(|r| r.cells.iter().any(|x| x.covered || x.cs > 1 || x.rs > 1)) {
            return;
        }
        let mut keyed: Vec<(Option<f64>, String, Row)> = t.rows.drain(start..).map(|r| {
            let text = story_text(doc, r.cells[col].story);
            (number_of(&text), text.to_lowercase(), r)
        }).collect();
        keyed.sort_by(|a, b| {
            let o = if numeric {
                match (a.0, b.0) {
                    (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                    (None, None) => std::cmp::Ordering::Equal,
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (Some(_), None) => return std::cmp::Ordering::Less,
                }
            } else {
                a.1.cmp(&b.1)
            };
            if desc {
                o.reverse()
            } else {
                o
            }
        });
        t.rows.extend(keyed.into_iter().map(|k| k.2));
    });
}

/// Wandelt die Tabelle in Absätze um (eine Zeile = ein Absatz, Zellen durch `sep` getrennt; mehrere Absätze einer
/// Zelle durch Leerzeichen). Rückgabe: Anfang des ersten Absatzes.
pub fn table_to_text(doc: &mut Doc, story: u32, b: usize, sep: &str) -> Pos {
    let Some(t) = doc.table(story, b).cloned() else { return doc.clamp(Pos::new(story, b, 0)) };
    let mut paras = Vec::new();
    for row in &t.rows {
        let mut runs: Vec<Run> = Vec::new();
        let mut first = true;
        for c in &row.cells {
            if c.covered {
                continue;
            }
            if !first {
                runs.push(Run::plain(sep));
            }
            first = false;
            let mut fp = true;
            for p in doc.story(c.story).blocks.iter().filter_map(Block::as_para) {
                if !fp {
                    runs.push(Run::plain(" "));
                }
                fp = false;
                runs.extend(p.runs.iter().cloned());
            }
        }
        if runs.is_empty() {
            runs.push(Run::default());
        }
        let mut p = Para { style: "Standard".into(), runs, sec: t.sec, ..Para::default() };
        p.normalize();
        paras.push(Block::para(p));
    }
    let st = doc.story_mut(story);
    st.blocks.splice(b..b + 1, paras);
    st.fix();
    doc.gc();
    Pos::new(story, b, 0)
}

/// Wandelt die Absätze von `a.b` bis `b.b` (gleiche Story, ohne Tabellen) in eine Tabelle um: `sep` trennt die
/// Zellen. Rückgabe: Anfang der ersten Zelle (bei ungültiger Eingabe `a`).
pub fn text_to_table(doc: &mut Doc, a: Pos, b: Pos, sep: char, o: &TableOpts) -> Pos {
    if a.s != b.s || !doc.stories.contains_key(&a.s) {
        return a;
    }
    let (a, b) = ordered(doc.clamp(a), doc.clamp(b));
    let paras: Vec<Para> = doc.story(a.s).blocks[a.b..=b.b].iter().filter_map(|x| x.as_para().cloned()).collect();
    if paras.len() != b.b - a.b + 1 {
        return a;
    }
    let mut rows: Vec<Vec<Vec<Run>>> = Vec::new();
    for p in &paras {
        let mut cells = Vec::new();
        let mut start = 0;
        let chars: Vec<char> = p.text().chars().collect();
        for i in 0..=chars.len() {
            if i == chars.len() || chars[i] == sep {
                cells.push(p.slice(start, i).runs);
                start = i + 1;
            }
        }
        rows.push(cells);
    }
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let mut t = make_table(doc, rows.len(), ncols, o);
    t.sec = paras.first().map_or(0, |p| p.sec);
    for (r, cells) in rows.into_iter().enumerate() {
        for (c, runs) in cells.into_iter().enumerate() {
            if let Some(x) = t.cell(r, c) {
                if let Some(st) = doc.stories.get_mut(&x.story) {
                    if let Some(p) = st.para_mut(0) {
                        p.runs = runs;
                        p.normalize();
                    }
                }
            }
        }
    }
    let s = a.s;
    let st = doc.story_mut(s);
    st.blocks.splice(a.b..=b.b, [Block::table(t)]);
    st.fix();
    if !o.style.is_empty() {
        apply_style(doc, s, a.b, &o.style);
        if !o.borders {
            let (nr, nc) = doc.table(s, a.b).map_or((1, 1), |t| (t.nrows(), t.ncols()));
            set_borders(doc, s, a.b, 0, 0, nr.saturating_sub(1), nc.saturating_sub(1), BorderSet::None, Border::NONE);
        }
    }
    doc.gc();
    first_cell_pos(doc, s, a.b)
}

/// Teilt die Tabelle über der Zeile der Zelle in zwei Tabellen mit leerem Absatz dazwischen. `false` bei der ersten
/// Zeile oder wenn verbundene Zellen über die Trennlinie reichen.
pub fn split_table(doc: &mut Doc, cp: &CellPos) -> bool {
    let Some(t) = doc.table(cp.story, cp.b) else { return false };
    if !valid(t) || cp.r == 0 || cp.r >= t.nrows() {
        return false;
    }
    if t.rows[cp.r].cells.iter().enumerate().any(|(c, x)| x.covered && t.origin(cp.r, c).0 < cp.r) {
        return false;
    }
    let mut t1 = t.clone();
    let rest = t1.rows.split_off(cp.r);
    let mut t2 = Table { p: t1.p.clone(), cols: t1.cols.clone(), rows: rest, sec: t1.sec, id: 0 };
    t2.p.header_rows = 0;
    t1.p.header_rows = t1.p.header_rows.min(cp.r.min(255) as u8);
    if !t1.p.name.is_empty() {
        t2.p.name = next_table_name(doc);
    }
    let sec = t1.sec;
    let st = doc.story_mut(cp.story);
    st.blocks[cp.b] = Block::table(t1);
    st.blocks.insert(cp.b + 1, Block::table(t2));
    st.blocks.insert(cp.b + 1, Block::para(Para { sec, ..Para::default() }));
    st.fix();
    true
}

/// Verbindet die Tabelle mit der folgenden, wenn nur ein leerer Absatz dazwischen steht und die Spaltenzahl gleich ist.
pub fn merge_tables(doc: &mut Doc, story: u32, b: usize) -> bool {
    let st = doc.story(story);
    let (Some(t1), Some(mid), Some(t2)) = (st.table(b), st.para(b + 1), st.table(b + 2)) else { return false };
    if !mid.is_empty() || t1.ncols() != t2.ncols() || !valid(t1) || !valid(t2) {
        return false;
    }
    let rows = t2.rows.clone();
    let st = doc.story_mut(story);
    st.blocks.drain(b + 1..=b + 2);
    if let Some(t) = st.table_mut(b) {
        t.rows.extend(rows);
    }
    st.fix();
    true
}

// ---------------------------------------------------------------- Formeln

/// Erste Zahl in einem Text („1.234,50 €“ → 1234,5; „-3,5“ → −3,5).
pub fn number_of(text: &str) -> Option<f64> {
    let ch: Vec<char> = text.chars().collect();
    let start = ch.iter().position(|c| c.is_ascii_digit())?;
    let mut end = start;
    while end < ch.len() && (ch[end].is_ascii_digit() || ((ch[end] == '.' || ch[end] == ',') && ch.get(end + 1).is_some_and(|c| c.is_ascii_digit()))) {
        end += 1;
    }
    let tok: String = ch[start..end].iter().collect();
    let v = parse_num(&tok, true)?;
    let neg = start > 0 && matches!(ch[start - 1], '-' | '−');
    Some(if neg { -v } else { v })
}

/// Zahl aus Ziffern mit `.`/`,`: das letzte Trennzeichen ist das Dezimalzeichen, wenn beide vorkommen; ein einzelnes
/// `,` ist dezimal, mehrere sind Tausendertrenner; ein einzelner `.` ist dezimal (bei `dot3` und genau drei Ziffern
/// danach hinter 1–3 Ziffern ohne führende Null: Tausendertrenner).
fn parse_num(tok: &str, dot3: bool) -> Option<f64> {
    let dots = tok.matches('.').count();
    let commas = tok.matches(',').count();
    let (int_part, frac): (String, String) = if dots > 0 && commas > 0 {
        let i = tok.rfind(['.', ',']).unwrap_or(0);
        (tok[..i].replace(['.', ','], ""), tok[i + 1..].to_string())
    } else if commas > 0 {
        if commas == 1 {
            let i = tok.find(',').unwrap_or(0);
            (tok[..i].to_string(), tok[i + 1..].to_string())
        } else {
            (tok.replace(',', ""), String::new())
        }
    } else if dots == 1 {
        let i = tok.find('.').unwrap_or(0);
        let (l, r) = (&tok[..i], &tok[i + 1..]);
        if dot3 && r.len() == 3 && (1..=3).contains(&l.len()) && !l.starts_with('0') {
            (format!("{l}{r}"), String::new())
        } else {
            (l.to_string(), r.to_string())
        }
    } else if dots > 1 {
        (tok.replace('.', ""), String::new())
    } else {
        (tok.to_string(), String::new())
    };
    let s = if frac.is_empty() { int_part } else { format!("{int_part}.{frac}") };
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Deutsch formatiert: Komma, bis `dec` Nachkommastellen, ohne überflüssige Nullen.
fn fmt_de(v: f64, dec: usize) -> String {
    let mut s = format!("{v:.dec$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".into();
    }
    s.replace('.', ",")
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Ref(String),
    Op(char),
    Lp,
    Rp,
    Sep,
    Pct,
}

fn is_ref(s: &str) -> bool {
    parse_ref(s).is_some()
}

/// „A1“ → (Zeile 0, Spalte 0).
fn parse_ref(s: &str) -> Option<(usize, usize)> {
    let s = s.trim();
    let letters: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let digits = &s[letters.len()..];
    if letters.is_empty() || letters.len() > 3 || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut c = 0usize;
    for ch in letters.chars() {
        c = c * 26 + (ch.to_ascii_uppercase() as u8 - b'A') as usize + 1;
    }
    let r: usize = digits.parse().ok()?;
    if r == 0 {
        return None;
    }
    Some((r - 1, c - 1))
}

fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let ch: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < ch.len() {
        let c = ch[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let st = i;
            while i < ch.len() && (ch[i].is_ascii_digit() || ((ch[i] == '.' || ch[i] == ',') && ch.get(i + 1).is_some_and(|x| x.is_ascii_digit()))) {
                i += 1;
            }
            let tok: String = ch[st..i].iter().collect();
            out.push(Tok::Num(parse_num(&tok, false).ok_or("Zahl fehlerhaft")?));
        } else if c == '<' {
            let end = ch[i..].iter().position(|&x| x == '>').ok_or("„>“ fehlt")?;
            let inner: String = ch[i + 1..i + end].iter().collect();
            out.push(Tok::Ref(inner));
            i += end + 1;
        } else if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_') {
                i += 1;
            }
            let w: String = ch[st..i].iter().collect();
            let mut j = i;
            while j < ch.len() && ch[j].is_whitespace() {
                j += 1;
            }
            let call = ch.get(j) == Some(&'(');
            if !call && is_ref(&w) {
                if ch.get(i) == Some(&':') {
                    let st2 = i + 1;
                    let mut k = st2;
                    while k < ch.len() && ch[k].is_alphanumeric() {
                        k += 1;
                    }
                    let w2: String = ch[st2..k].iter().collect();
                    if !is_ref(&w2) {
                        return Err("Bereich fehlerhaft".into());
                    }
                    out.push(Tok::Ref(format!("{w}:{w2}")));
                    i = k;
                } else {
                    out.push(Tok::Ref(w));
                }
            } else {
                out.push(Tok::Ident(w.to_lowercase()));
            }
        } else {
            i += 1;
            match c {
                '+' | '-' | '*' | '/' | '^' => out.push(Tok::Op(c)),
                '−' => out.push(Tok::Op('-')),
                '×' | '·' => out.push(Tok::Op('*')),
                '÷' => out.push(Tok::Op('/')),
                '(' => out.push(Tok::Lp),
                ')' => out.push(Tok::Rp),
                ';' | '|' | ',' => out.push(Tok::Sep),
                '%' => out.push(Tok::Pct),
                _ => return Err(format!("Unbekanntes Zeichen „{c}“")),
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
enum V {
    N(f64),
    L(Vec<f64>),
}

impl V {
    fn num(&self) -> f64 {
        match self {
            V::N(x) => *x,
            V::L(v) => v.iter().sum(),
        }
    }
}

/// Auswertungsumgebung: Tabelle, bereits berechnete Zellen, Zellen in Arbeit (gegen Zirkelbezüge).
struct Ev<'a> {
    doc: &'a Doc,
    s: u32,
    b: usize,
    cache: RefCell<HashMap<(usize, usize), Option<f64>>>,
    stack: RefCell<Vec<(usize, usize)>>,
}

struct P<'e, 'a> {
    ev: &'e Ev<'a>,
    toks: Vec<Tok>,
    i: usize,
}

impl Ev<'_> {
    fn run(&self, expr: &str) -> Result<f64, String> {
        let e = expr.trim().trim_start_matches('=');
        let toks = tokenize(e)?;
        if toks.is_empty() {
            return Err("Ausdruck leer".into());
        }
        let mut p = P { ev: self, toks, i: 0 };
        let v = p.expr()?.num();
        if p.i < p.toks.len() {
            return Err("Unerwartetes Zeichen".into());
        }
        if v.is_finite() {
            Ok(v)
        } else {
            Err("Ergebnis ungültig".into())
        }
    }

    /// Zahlenwert einer Zelle (`None` = keine Zahl).
    fn cell_value(&self, r: usize, c: usize) -> Result<Option<f64>, String> {
        let t = self.doc.table(self.s, self.b).ok_or("Keine Tabelle")?;
        t.cell(r, c).ok_or("Zelle nicht vorhanden")?;
        let (r, c) = t.origin(r, c);
        let cell = t.cell(r, c).ok_or("Zelle nicht vorhanden")?;
        if let Some(v) = self.cache.borrow().get(&(r, c)) {
            return Ok(*v);
        }
        if self.stack.borrow().contains(&(r, c)) {
            return Err("Zirkelbezug".into());
        }
        self.stack.borrow_mut().push((r, c));
        let v = if cell.p.formula.starts_with('=') {
            self.run(&cell.p.formula).ok()
        } else {
            let mut text = String::new();
            for (i, p) in self.doc.story(cell.story).blocks.iter().filter_map(Block::as_para).enumerate() {
                if i > 0 {
                    text.push(' ');
                }
                for run in &p.runs {
                    match &run.a.inl {
                        Some(Inline::Field(Field::Formula { expr, .. })) => {
                            if let Ok(x) = self.run(expr) {
                                text.push_str(&fmt_de(x, 6));
                            }
                        }
                        Some(_) => {}
                        None => text.push_str(&run.t),
                    }
                }
            }
            number_of(&text)
        };
        self.stack.borrow_mut().pop();
        self.cache.borrow_mut().insert((r, c), v);
        Ok(v)
    }

    fn reference(&self, s: &str) -> Result<V, String> {
        if let Some((a, b)) = s.split_once(':') {
            let (r0, c0) = parse_ref(a).ok_or("Zellbezug fehlerhaft")?;
            let (r1, c1) = parse_ref(b).ok_or("Zellbezug fehlerhaft")?;
            let mut v = Vec::new();
            for r in r0.min(r1)..=r0.max(r1) {
                for c in c0.min(c1)..=c0.max(c1) {
                    if let Some(x) = self.cell_value(r, c)? {
                        v.push(x);
                    }
                }
            }
            Ok(V::L(v))
        } else {
            let (r, c) = parse_ref(s).ok_or("Zellbezug fehlerhaft")?;
            Ok(V::N(self.cell_value(r, c)?.unwrap_or(0.0)))
        }
    }
}

fn is_func(n: &str) -> bool {
    matches!(n, "sum" | "summe" | "mean" | "average" | "mittelwert" | "min" | "max" | "count" | "anzahl" | "product" | "produkt" | "round" | "runden" | "abs" | "sqrt" | "wurzel")
}

fn call(name: &str, args: Vec<V>) -> Result<V, String> {
    let flat: Vec<f64> = args.iter().flat_map(|a| match a {
        V::N(x) => vec![*x],
        V::L(v) => v.clone(),
    }).collect();
    let one = || args.first().map(V::num).ok_or_else(|| "Argument fehlt".to_string());
    Ok(V::N(match name {
        "sum" | "summe" => flat.iter().sum(),
        "mean" | "average" | "mittelwert" => {
            if flat.is_empty() {
                return Err("Keine Werte".into());
            }
            flat.iter().sum::<f64>() / flat.len() as f64
        }
        "min" => flat.iter().cloned().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x)))).ok_or("Keine Werte")?,
        "max" => flat.iter().cloned().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x)))).ok_or("Keine Werte")?,
        "count" | "anzahl" => flat.len() as f64,
        "product" | "produkt" => flat.iter().product(),
        "round" | "runden" => {
            let d = args.get(1).map(V::num).unwrap_or(0.0).round().clamp(0.0, 12.0);
            let k = 10f64.powi(d as i32);
            (one()? * k).round() / k
        }
        "abs" => one()?.abs(),
        "sqrt" | "wurzel" => {
            let x = one()?;
            if x < 0.0 {
                return Err("Wurzel aus negativer Zahl".into());
            }
            x.sqrt()
        }
        _ => return Err(format!("Unbekannte Funktion „{name}“")),
    }))
}

impl P<'_, '_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }
    fn expr(&mut self) -> Result<V, String> {
        let first = self.term()?;
        if !matches!(self.peek(), Some(Tok::Op('+' | '-'))) {
            return Ok(first);
        }
        let mut v = first.num();
        while let Some(Tok::Op(c @ ('+' | '-'))) = self.peek().cloned() {
            self.i += 1;
            let r = self.term()?.num();
            v = if c == '+' { v + r } else { v - r };
        }
        Ok(V::N(v))
    }
    fn term(&mut self) -> Result<V, String> {
        let mut v = self.unary()?;
        while let Some(Tok::Op(c @ ('*' | '/'))) = self.peek().cloned() {
            self.i += 1;
            let r = self.unary()?.num();
            let l = v.num();
            if c == '/' && r == 0.0 {
                return Err("Division durch Null".into());
            }
            v = V::N(if c == '*' { l * r } else { l / r });
        }
        Ok(v)
    }
    fn unary(&mut self) -> Result<V, String> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.i += 1;
                Ok(V::N(-self.unary()?.num()))
            }
            Some(Tok::Op('+')) => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }
    fn power(&mut self) -> Result<V, String> {
        let base = self.postfix()?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.i += 1;
            let e = self.unary()?.num();
            let r = base.num().powf(e);
            if !r.is_finite() {
                return Err("Potenz ungültig".into());
            }
            return Ok(V::N(r));
        }
        Ok(base)
    }
    fn postfix(&mut self) -> Result<V, String> {
        let mut v = self.primary()?;
        while let Some(Tok::Pct) = self.peek() {
            self.i += 1;
            v = V::N(v.num() / 100.0);
        }
        Ok(v)
    }
    fn primary(&mut self) -> Result<V, String> {
        let t = self.peek().cloned().ok_or("Ausdruck unvollständig")?;
        self.i += 1;
        match t {
            Tok::Num(x) => Ok(V::N(x)),
            Tok::Lp => {
                let v = self.expr()?;
                match self.peek() {
                    Some(Tok::Rp) => {
                        self.i += 1;
                        Ok(v)
                    }
                    _ => Err("„)“ fehlt".into()),
                }
            }
            Tok::Ref(s) => self.ev.reference(&s),
            Tok::Ident(name) => {
                if !is_func(&name) {
                    return Err(format!("Unbekannte Funktion „{name}“"));
                }
                if let Some(Tok::Lp) = self.peek() {
                    self.i += 1;
                    let mut args = Vec::new();
                    if let Some(Tok::Rp) = self.peek() {
                        self.i += 1;
                    } else {
                        loop {
                            args.push(self.expr()?);
                            match self.peek() {
                                Some(Tok::Sep) => self.i += 1,
                                Some(Tok::Rp) => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err("„)“ fehlt".into()),
                            }
                        }
                    }
                    call(&name, args)
                } else {
                    let a = self.postfix()?;
                    call(&name, vec![a])
                }
            }
            _ => Err("Unerwartetes Zeichen".into()),
        }
    }
}

/// Wertet einen Ausdruck aus: `+ - * / ^ ( )`, Zahlen mit Komma oder Punkt, Prozent, Zellbezüge `<A1>` und Bereiche
/// `<A1:C3>` der Tabelle `(story, b)`, Funktionen `sum mean average min max count product round abs sqrt` (auch
/// `summe mittelwert anzahl produkt runden wurzel`). Argumente trennt `;`. Ein Zellwert ist die erste Zahl im Zelltext.
pub fn eval(doc: &Doc, story: u32, b: usize, expr: &str) -> Result<f64, String> {
    let ev = Ev { doc, s: story, b, cache: RefCell::new(HashMap::new()), stack: RefCell::new(Vec::new()) };
    ev.run(expr)
}

/// Ergebnis einer Formel („=sum(<A1:B2>)“, „=<C3>*1,19“) als Text; `pos` = Position des Formelfelds (legt die
/// Tabelle für Zellbezüge fest). Fehler als „** Ausdruck fehlerhaft **“.
pub fn formula_text(doc: &Doc, pos: Pos, expr: &str) -> String {
    let (s, b) = match doc.owner(pos.s) {
        Owner::Cell { story, b, .. } => (story, b),
        _ => (u32::MAX, 0),
    };
    match eval(doc, s, b, expr) {
        Ok(v) => fmt_de(v, 2),
        Err(_) => "** Ausdruck fehlerhaft **".into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Prüft alle Invarianten des Dokuments (Story-Regeln, Rasterregeln, Zellen-Stories, keine Waisen).
    pub(crate) fn check(doc: &Doc) {
        let mut owned = BTreeSet::new();
        for st in doc.stories.values() {
            assert!(!st.blocks.is_empty());
            assert!(st.blocks.last().is_some_and(|b| b.as_para().is_some()), "Story endet mit Absatz");
            for w in st.blocks.windows(2) {
                assert!(!(w[0].is_table() && w[1].is_table()), "keine zwei Tabellen hintereinander");
            }
            for blk in &st.blocks {
                match blk {
                    Block::Table(t) => {
                        grid_check(t);
                        for row in &t.rows {
                            for c in &row.cells {
                                assert!(doc.stories.contains_key(&c.story), "Zelle ohne Story");
                                assert!(owned.insert(c.story), "Zell-Story doppelt vergeben");
                            }
                        }
                    }
                    Block::Para(p) => {
                        assert!(!p.runs.is_empty());
                        for r in &p.runs {
                            if r.a.inl.is_some() {
                                assert_eq!(r.t, OBJ.to_string());
                            }
                            match &r.a.inl {
                                Some(Inline::Frame(id)) => assert!(doc.frames.contains_key(id), "Rahmenanker ohne Rahmen"),
                                Some(Inline::Note(id)) => assert!(doc.notes.contains_key(id), "Notenanker ohne Note"),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        assert!(!doc.clone().gc(), "verwaiste Stories/Rahmen/Noten");
    }

    fn grid_check(t: &Table) {
        let (nr, nc) = (t.nrows(), t.ncols());
        assert!(nr > 0 && nc > 0);
        let mut cover = vec![vec![0u32; nc]; nr];
        for row in &t.rows {
            assert_eq!(row.cells.len(), nc, "jede Zeile hat cols.len() Zellen");
        }
        for r in 0..nr {
            for c in 0..nc {
                let x = t.cell(r, c).unwrap();
                if x.covered {
                    assert!(x.cs == 1 && x.rs == 1, "überdeckte Zelle ohne Spanne");
                    continue;
                }
                assert!(x.cs >= 1 && x.rs >= 1);
                assert!(r + x.rs as usize <= nr && c + x.cs as usize <= nc, "Spanne läuft über den Rand");
                for rr in r..r + x.rs as usize {
                    for cc in c..c + x.cs as usize {
                        cover[rr][cc] += 1;
                        if (rr, cc) != (r, c) {
                            assert!(t.cell(rr, cc).unwrap().covered, "innerhalb der Spanne muss überdeckt sein");
                        }
                    }
                }
            }
        }
        for r in 0..nr {
            for c in 0..nc {
                assert_eq!(cover[r][c], 1, "Zelle ({r},{c}) hat nicht genau einen Ursprung");
            }
        }
    }

    fn mk(rows: usize, cols: usize) -> Doc {
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), rows, cols, &TableOpts { header: false, ..Default::default() });
        check(&d);
        d
    }

    fn put(d: &mut Doc, r: usize, c: usize, t: &str) {
        let s = d.table(BODY, 0).unwrap().cell(r, c).unwrap().story;
        d.story_mut(s).para_mut(0).unwrap().insert(0, t, &Attr::default());
    }

    fn get(d: &Doc, r: usize, c: usize) -> String {
        cell_text(d, &CellPos { story: BODY, b: 0, r, c })
    }

    fn cp(r: usize, c: usize) -> CellPos {
        CellPos { story: BODY, b: 0, r, c }
    }

    fn t0(d: &Doc) -> &Table {
        d.table(BODY, 0).unwrap()
    }

    /// Füllt jede Zelle mit ihrem Namen („A1“ …).
    fn name_cells(d: &mut Doc) {
        let (nr, nc) = (t0(d).nrows(), t0(d).ncols());
        for r in 0..nr {
            for c in 0..nc {
                put(d, r, c, &Table::cell_name(r, c));
            }
        }
    }

    #[test]
    fn tabelle_einfuegen_teilt_absatz() {
        let mut d = Doc::new();
        d.story_mut(BODY).para_mut(0).unwrap().insert(0, "Hallo Welt", &Attr::default());
        let p = insert_table(&mut d, Pos::body(0, 5), 2, 3, &TableOpts { header: true, width: 300.0, ..Default::default() });
        check(&d);
        let st = d.body();
        assert_eq!(st.len(), 3);
        assert_eq!(st.para(0).unwrap().text(), "Hallo");
        assert_eq!(st.para(2).unwrap().text(), " Welt");
        let t = st.table(1).unwrap();
        assert_eq!((t.nrows(), t.ncols(), t.p.header_rows), (2, 3, 1));
        assert!((t.width() - 300.0).abs() < 0.01 && t.cols.iter().all(|w| (*w - 100.0).abs() < 0.01));
        assert_eq!(t.p.name, "Tabelle1");
        assert_eq!(p, Pos::new(t.cell(0, 0).unwrap().story, 0, 0));
        assert_eq!(d.story(t.cell(0, 0).unwrap().story).para(0).unwrap().style, "Tabellenüberschrift");
        assert_eq!(d.story(t.cell(1, 0).unwrap().story).para(0).unwrap().style, "Tabelleninhalt");
        insert_table(&mut d, Pos::body(2, 0), 1, 1, &TableOpts::default());
        check(&d);
        let names: Vec<String> = d.body().blocks.iter().filter_map(|b| b.as_table()).map(|t| t.p.name.clone()).collect();
        assert_eq!(names, vec!["Tabelle1", "Tabelle2"]);
    }

    #[test]
    fn tabelle_einfuegen_anfang_ende_und_ungueltig() {
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), 1, 1, &TableOpts::default());
        assert!(d.body().table(0).is_some());
        assert!(d.body().para(1).is_some());
        check(&d);
        // direkt vor/hinter der Tabelle: dazwischen entsteht ein Absatz
        insert_table(&mut d, Pos::body(0, 1), 1, 1, &TableOpts::default());
        check(&d);
        insert_table(&mut d, Pos::body(0, 0), 1, 1, &TableOpts::default());
        check(&d);
        // unbekannte Story, absurde Größen
        let n = d.stories.len();
        let p = insert_table(&mut d, Pos::new(999, 0, 0), 2, 2, &TableOpts::default());
        assert_eq!(p, Pos::new(999, 0, 0));
        assert_eq!(d.stories.len(), n);
        insert_table(&mut d, Pos::body(99, 99), 0, 0, &TableOpts { width: f32::NAN, ..Default::default() });
        check(&d);
        // mit Vorlage und ohne Linien
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), 3, 2, &TableOpts { header: true, style: "Elegant".into(), borders: false, ..Default::default() });
        check(&d);
        let t = d.body().table(0).unwrap();
        assert_eq!(t.p.style, "Elegant");
        assert_eq!(t.cell(0, 0).unwrap().p.bg, 0xFF1F3864);
        assert!(!t.cell(1, 1).unwrap().p.l.visible() && !t.cell(0, 0).unwrap().p.t.visible());
    }

    #[test]
    fn tabelle_in_zelle_und_ids() {
        let mut d = mk(1, 1);
        let cs = d.table(BODY, 0).unwrap().cell(0, 0).unwrap().story;
        insert_table(&mut d, Pos::new(cs, 0, 0), 2, 2, &TableOpts::default());
        check(&d);
        let inner = d.story(cs).table(0).unwrap().cell(1, 1).unwrap().story;
        assert_eq!(cell_pos(&d, inner), Some(CellPos { story: cs, b: 0, r: 1, c: 1 }));
        assert_eq!(cell_pos(&d, cs), Some(cp(0, 0)));
        assert_eq!(cell_pos(&d, BODY), None);
    }

    #[test]
    fn verbinden_und_aufloesen() {
        let mut d = mk(3, 3);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 1, 1));
        check(&d);
        let t = t0(&d);
        assert_eq!((t.cell(0, 0).unwrap().cs, t.cell(0, 0).unwrap().rs), (2, 2));
        assert!(t.cell(0, 1).unwrap().covered && t.cell(1, 0).unwrap().covered && t.cell(1, 1).unwrap().covered);
        // Inhalte angehängt, überdeckte Zellen leer
        assert_eq!(get(&d, 0, 0), "A1\nB1\nA2\nB2");
        assert_eq!(get(&d, 0, 1), "");
        // Bereich schneidet die verbundene Zelle: wird erweitert
        assert!(merge_cells(&mut d, BODY, 0, 1, 1, 2, 2));
        check(&d);
        let t = t0(&d);
        assert_eq!((t.cell(0, 0).unwrap().cs, t.cell(0, 0).unwrap().rs), (3, 3));
        assert!(get(&d, 0, 0).starts_with("A1\nB1\nA2\nB2\n"));
        // nur eine Zelle: nichts zu tun
        let mut d2 = mk(2, 2);
        assert!(!merge_cells(&mut d2, BODY, 0, 1, 1, 1, 1));
        assert!(!merge_cells(&mut d2, BODY, 0, 5, 5, 6, 6));
        // vertauschte Ecken
        assert!(merge_cells(&mut d2, BODY, 0, 1, 1, 0, 0));
        check(&d2);
        assert!(unmerge(&mut d2, &cp(1, 1)));
        check(&d2);
        assert!(t0(&d2).rows.iter().all(|r| r.cells.iter().all(|c| !c.covered && c.cs == 1 && c.rs == 1)));
        assert!(!unmerge(&mut d2, &cp(0, 0)));
        // Auflösen über eine überdeckte Zelle
        let mut d3 = mk(2, 3);
        assert!(merge_cells(&mut d3, BODY, 0, 0, 0, 1, 2));
        assert!(unmerge(&mut d3, &cp(1, 2)));
        check(&d3);
    }

    #[test]
    fn zellen_teilen() {
        // nebeneinander
        let mut d = mk(2, 2);
        name_cells(&mut d);
        assert!(split_cell(&mut d, &cp(0, 0), 3, true));
        check(&d);
        let t = t0(&d);
        assert_eq!((t.nrows(), t.ncols()), (2, 4));
        assert_eq!((t.cell(1, 0).unwrap().cs, t.cell(1, 0).unwrap().covered), (3, false));
        assert!(t.cell(1, 1).unwrap().covered && t.cell(1, 2).unwrap().covered);
        assert!((t.width() - 481.9).abs() < 0.1);
        assert_eq!(get(&d, 0, 0), "A1");
        assert_eq!(get(&d, 0, 3), "B1");
        assert_eq!(get(&d, 1, 0), "A2");
        // untereinander
        let mut d = mk(2, 2);
        name_cells(&mut d);
        assert!(split_cell(&mut d, &cp(1, 1), 2, false));
        check(&d);
        let t = t0(&d);
        assert_eq!((t.nrows(), t.ncols()), (3, 2));
        assert_eq!(t.cell(1, 0).unwrap().rs, 2);
        assert_eq!(get(&d, 2, 1), "");
        assert_eq!(get(&d, 1, 1), "B2");
        // Nachbar mit Zeilenspanne wächst mit
        let mut d = mk(2, 2);
        assert!(merge_cells(&mut d, BODY, 0, 0, 1, 1, 1));
        assert!(split_cell(&mut d, &cp(0, 0), 2, false));
        check(&d);
        assert_eq!(t0(&d).cell(0, 1).unwrap().rs, 3);
        // Nachbarzeile mit Spalte: neue Spalte teilt nur eine Zeile
        let mut d = mk(3, 2);
        assert!(merge_cells(&mut d, BODY, 0, 0, 1, 1, 1));
        assert!(split_cell(&mut d, &cp(0, 0), 2, true));
        check(&d);
        let t = t0(&d);
        assert_eq!((t.cell(0, 2).unwrap().rs, t.cell(1, 0).unwrap().cs, t.cell(2, 0).unwrap().cs), (2, 2, 2));
        // verbundene Zelle: erst auflösen
        let mut d = mk(2, 2);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 0, 1));
        assert!(split_cell(&mut d, &cp(0, 0), 5, true));
        check(&d);
        assert_eq!(t0(&d).ncols(), 2);
        assert!(!split_cell(&mut d, &cp(0, 0), 1, true));
        assert!(!split_cell(&mut d, &cp(9, 9), 2, true));
        // Zeilenhöhe wird geteilt
        let mut d = mk(1, 1);
        set_row_height(&mut d, BODY, 0, 0, RowHeight::Fixed(40.0));
        assert!(split_cell(&mut d, &cp(0, 0), 2, false));
        assert_eq!((t0(&d).rows[0].h, t0(&d).rows[1].h), (RowHeight::Fixed(20.0), RowHeight::Fixed(20.0)));
        check(&d);
    }

    #[test]
    fn zeilen_einfuegen_in_verbundener_tabelle() {
        let mut d = mk(3, 2);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 1, 0));
        // nach der Zeile 0 in Spalte 1: kreuzt die verbundene Zelle
        insert_rows(&mut d, &cp(0, 1), 1, true);
        check(&d);
        let t = t0(&d);
        assert_eq!((t.nrows(), t.cell(0, 0).unwrap().rs), (4, 3));
        assert!(t.cell(1, 0).unwrap().covered && !t.cell(1, 1).unwrap().covered);
        assert_eq!(get(&d, 2, 1), "B2");
        // hinter der verbundenen Zelle selbst
        insert_rows(&mut d, &cp(0, 0), 2, true);
        check(&d);
        let t = t0(&d);
        assert_eq!((t.nrows(), t.cell(0, 0).unwrap().rs), (6, 3));
        assert!(!t.cell(3, 0).unwrap().covered);
        // vor Zeile 0
        insert_rows(&mut d, &cp(0, 0), 1, false);
        check(&d);
        assert_eq!(t0(&d).nrows(), 7);
        assert_eq!(t0(&d).cell(1, 0).unwrap().rs, 3);
        // außerhalb des Rasters, n = 0
        insert_rows(&mut d, &cp(99, 99), 1, true);
        insert_rows(&mut d, &cp(0, 0), 0, true);
        check(&d);
        assert_eq!(t0(&d).nrows(), 8);
    }

    #[test]
    fn zeilen_einfuegen_kopfzeile_und_formatvorlage() {
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), 2, 2, &TableOpts::default());
        let c = CellPos { story: BODY, b: 0, r: 0, c: 0 };
        insert_rows(&mut d, &c, 1, true);
        check(&d);
        let t = d.body().table(0).unwrap();
        assert_eq!(t.p.header_rows, 1);
        assert_eq!(d.story(t.cell(1, 0).unwrap().story).para(0).unwrap().style, "Tabelleninhalt");
        insert_rows(&mut d, &c, 1, false);
        let t = d.body().table(0).unwrap();
        assert_eq!(t.p.header_rows, 2);
        assert_eq!(d.story(t.cell(0, 1).unwrap().story).para(0).unwrap().style, "Tabellenüberschrift");
        check(&d);
    }

    #[test]
    fn zeilen_loeschen_in_verbundener_tabelle() {
        // Zelle beginnt in der gelöschten Zeile und reicht darunter: rückt nach
        let mut d = mk(4, 2);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 1, 0, 2, 0));
        assert!(get(&d, 1, 0).contains("A2"));
        let p = delete_rows(&mut d, BODY, 0, 1, 1);
        check(&d);
        let t = t0(&d);
        assert_eq!(t.nrows(), 3);
        assert_eq!((t.cell(1, 0).unwrap().rs, t.cell(1, 0).unwrap().covered), (1, false));
        assert!(get(&d, 1, 0).contains("A2") && get(&d, 1, 0).contains("A3"));
        assert_eq!(get(&d, 1, 1), "B3");
        assert_eq!(cell_pos(&d, p.s), Some(cp(1, 0)));
        // Zeile innerhalb der Spanne löschen: Spanne schrumpft
        let mut d = mk(4, 2);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 2, 0));
        delete_rows(&mut d, BODY, 0, 1, 1);
        check(&d);
        assert_eq!(t0(&d).cell(0, 0).unwrap().rs, 2);
        // Spanne komplett gelöscht
        let mut d = mk(4, 2);
        assert!(merge_cells(&mut d, BODY, 0, 1, 0, 2, 1));
        delete_rows(&mut d, BODY, 0, 1, 2);
        check(&d);
        assert_eq!(t0(&d).nrows(), 2);
        assert!(t0(&d).rows.iter().all(|r| r.cells.iter().all(|c| !c.covered && c.rs == 1)));
        // Bereich über den Rand, vertauschte Reihenfolge
        let mut d = mk(5, 2);
        delete_rows(&mut d, BODY, 0, 9, 3);
        check(&d);
        assert_eq!(t0(&d).nrows(), 3);
        // letzte Zeile weg → Tabelle weg
        let mut d = mk(2, 2);
        let p = delete_rows(&mut d, BODY, 0, 0, 1);
        check(&d);
        assert!(d.body().table(0).is_none());
        assert_eq!(d.stories.len(), 1);
        assert_eq!(d.clamp(p), p);
        // Kopfzeilen zählen mit
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), 4, 1, &TableOpts::default());
        delete_rows(&mut d, BODY, 0, 0, 0);
        assert_eq!(d.body().table(0).unwrap().p.header_rows, 0);
        check(&d);
    }

    #[test]
    fn spalten_einfuegen_und_loeschen_in_verbundener_tabelle() {
        let mut d = mk(2, 3);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 0, 1));
        let w0 = t0(&d).width();
        // vor Spalte 1 (Zeile 1): kreuzt die verbundene Zelle
        insert_cols(&mut d, &cp(1, 1), 1, false);
        check(&d);
        let t = t0(&d);
        assert_eq!((t.ncols(), t.cell(0, 0).unwrap().cs), (4, 3));
        assert!(t.cell(0, 1).unwrap().covered && !t.cell(1, 1).unwrap().covered);
        assert!((t.width() - w0).abs() < 0.01, "Gesamtbreite bleibt");
        assert!(t.cols.iter().all(|w| (*w - w0 / 4.0).abs() < 0.01));
        assert_eq!(get(&d, 1, 2), "B2");
        // hinter der verbundenen Zelle
        insert_cols(&mut d, &cp(0, 0), 2, true);
        check(&d);
        let t = t0(&d);
        assert_eq!((t.ncols(), t.cell(0, 0).unwrap().cs), (6, 3));
        assert!((t.width() - w0).abs() < 0.01);
        // löschen: Zelle schrumpft bzw. rückt nach
        delete_cols(&mut d, BODY, 0, 1, 1);
        check(&d);
        assert_eq!(t0(&d).cell(0, 0).unwrap().cs, 2);
        delete_cols(&mut d, BODY, 0, 0, 0);
        check(&d);
        let t = t0(&d);
        assert_eq!((t.ncols(), t.cell(0, 0).unwrap().cs, t.cell(0, 0).unwrap().covered), (4, 1, false));
        assert!(get(&d, 0, 0).contains("A1"));
        // über den Rand und alles
        let p = delete_cols(&mut d, BODY, 0, 3, 99);
        check(&d);
        assert_eq!(t0(&d).ncols(), 3);
        assert!(cell_pos(&d, p.s).is_some());
        delete_cols(&mut d, BODY, 0, 0, 99);
        check(&d);
        assert!(d.body().table(0).is_none());
    }

    #[test]
    fn eingefuegte_zellen_erben_format() {
        let mut d = mk(2, 2);
        set_cell_props(&mut d, BODY, 0, 0, 0, 1, 0, &|p| p.bg = 0xFFFF0000);
        let s = t0(&d).cell(0, 0).unwrap().story;
        d.story_mut(s).para_mut(0).unwrap().p.align = Some(Align::Center);
        put(&mut d, 0, 0, "x");
        insert_cols(&mut d, &cp(0, 0), 1, true);
        check(&d);
        let t = t0(&d);
        assert_eq!(t.cell(0, 1).unwrap().p.bg, 0xFFFF0000);
        assert_eq!(d.story(t.cell(0, 1).unwrap().story).para(0).unwrap().p.align, Some(Align::Center));
        assert_eq!(get(&d, 0, 1), "");
    }

    #[test]
    fn spaltenbreiten() {
        let mut d = mk(2, 3);
        let w = t0(&d).width();
        move_col_edge(&mut d, BODY, 0, 1, 20.0);
        let t = t0(&d);
        assert!((t.cols[0] - (w / 3.0 + 20.0)).abs() < 0.01 && (t.cols[1] - (w / 3.0 - 20.0)).abs() < 0.01);
        assert!((t.width() - w).abs() < 0.01);
        // Mindestbreite 14 pt
        move_col_edge(&mut d, BODY, 0, 1, -1000.0);
        assert!((t0(&d).cols[0] - 14.0).abs() < 0.01);
        move_col_edge(&mut d, BODY, 0, 2, 1000.0);
        assert!((t0(&d).cols[2] - 14.0).abs() < 0.01);
        assert!((t0(&d).width() - w).abs() < 0.01);
        // rechte Kante: Tabellenbreite ändert sich, Ausrichtung wird fest
        let mut d = mk(1, 2);
        move_col_edge(&mut d, BODY, 0, 2, -50.0);
        let t = t0(&d);
        assert_eq!(t.p.align, TableAlign::Left);
        assert!((t.width() - (481.9 - 50.0)).abs() < 0.01);
        // linke Kante: Rand wächst, erste Spalte schrumpft
        move_col_edge(&mut d, BODY, 0, 0, 30.0);
        let t = t0(&d);
        assert_eq!((t.p.align, t.p.margin_l), (TableAlign::FromLeft, 30.0));
        assert!((t.cols[0] - (240.95 - 30.0)).abs() < 0.01);
        move_col_edge(&mut d, BODY, 0, 0, -500.0);
        assert_eq!(t0(&d).p.margin_l, 0.0);
        // ungültig
        move_col_edge(&mut d, BODY, 0, 9, 5.0);
        move_col_edge(&mut d, BODY, 0, 1, f32::NAN);
        move_col_edge(&mut d, BODY, 7, 1, 5.0);
        check(&d);
        // feste Breite einer Spalte
        let mut d = mk(1, 3);
        let w = t0(&d).width();
        set_col_width(&mut d, BODY, 0, 0, 200.0);
        assert!((t0(&d).cols[0] - 200.0).abs() < 0.01 && (t0(&d).width() - w).abs() < 0.01);
        set_col_width(&mut d, BODY, 0, 2, 100.0);
        assert!((t0(&d).cols[2] - 100.0).abs() < 0.01 && (t0(&d).width() - w).abs() < 0.01);
        set_col_width(&mut d, BODY, 0, 0, 5000.0);
        assert!(t0(&d).cols[1] >= 14.0 - 0.01 && (t0(&d).width() - w).abs() < 0.01);
        set_col_width(&mut d, BODY, 0, 5, 1.0);
        // gleich breit
        distribute_cols(&mut d, BODY, 0, 2, 0);
        assert!(t0(&d).cols.iter().all(|c| (*c - w / 3.0).abs() < 0.01));
        distribute_cols(&mut d, BODY, 0, 1, 9);
        check(&d);
    }

    #[test]
    fn optimale_spaltenbreite_und_zeilenhoehe() {
        let mut d = mk(2, 2);
        put(&mut d, 0, 0, "Kurz");
        put(&mut d, 1, 0, "Ein ziemlich langer Text in der Zelle");
        put(&mut d, 0, 1, "x");
        optimal_cols(&mut d, BODY, 0, 600.0);
        let t = t0(&d);
        assert!(t.cols[0] > 100.0 && t.cols[1] < 30.0 && t.cols[1] >= 14.0, "{:?}", t.cols);
        assert_eq!(t.p.align, TableAlign::Left);
        optimal_cols(&mut d, BODY, 0, 80.0);
        assert!(t0(&d).width() <= 80.0 + 14.0);
        check(&d);
        // Zeilenhöhe
        let mut d = mk(3, 1);
        set_row_height(&mut d, BODY, 0, 0, RowHeight::AtLeast(30.0));
        set_row_height(&mut d, BODY, 0, 2, RowHeight::AtLeast(50.0));
        distribute_rows(&mut d, BODY, 0, 0, 2);
        assert!(t0(&d).rows.iter().all(|r| r.h == RowHeight::AtLeast(50.0)));
        set_row_height(&mut d, BODY, 0, 9, RowHeight::Auto);
        distribute_rows(&mut d, BODY, 0, 8, 9);
        let mut d = mk(2, 1);
        distribute_rows(&mut d, BODY, 0, 0, 1);
        assert!(t0(&d).rows.iter().all(|r| r.h == RowHeight::Auto));
    }

    #[test]
    fn zellbereiche_leeren_und_texte() {
        let mut d = mk(3, 3);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 0, 1));
        let r = cell_ranges(&d, BODY, 0, 0, 0, 1, 1);
        assert_eq!(r.len(), 3, "A1+B1 verbunden, A2, B2");
        for (a, b) in &r {
            assert_eq!(a.s, b.s);
            assert_eq!(*a, Pos::new(a.s, 0, 0));
        }
        // Bereich schneidet verbundene Zelle: wird erweitert
        assert_eq!(cell_ranges(&d, BODY, 0, 0, 1, 0, 1).len(), 1);
        assert_eq!(cell_ranges(&d, BODY, 9, 0, 0, 0, 0).len(), 0);
        assert_eq!(cell_ranges(&d, 77, 0, 0, 0, 0, 0).len(), 0);
        clear_cells(&mut d, BODY, 0, 1, 0, 2, 1);
        check(&d);
        assert_eq!(get(&d, 1, 0), "");
        assert_eq!(get(&d, 2, 2), "C3");
        assert_eq!(get(&d, 0, 0), "A1\nB1");
        clear_cells(&mut d, BODY, 0, 0, 0, 99, 99);
        check(&d);
        assert!((0..3).all(|r| (0..3).all(|c| get(&d, r, c).is_empty())));
        assert_eq!(cell_text(&d, &cp(9, 9)), "");
    }

    #[test]
    fn zellformat_und_linien() {
        let mut d = mk(3, 3);
        set_cell_props(&mut d, BODY, 0, 0, 0, 1, 1, &|p| p.bg = 0xFF00FF00);
        let t = t0(&d);
        assert_eq!(t.cell(1, 1).unwrap().p.bg, 0xFF00FF00);
        assert_eq!(t.cell(2, 2).unwrap().p.bg, 0);
        let red = Border::solid(2.0, 0xFFFF0000);
        set_borders(&mut d, BODY, 0, 0, 0, 0, 0, BorderSet::None, red);
        let t = t0(&d);
        assert!(!t.cell(0, 0).unwrap().p.t.visible());
        // Nachbarzelle bekommt die gemeinsame Linie ebenfalls
        assert!(!t.cell(0, 1).unwrap().p.l.visible() && !t.cell(1, 0).unwrap().p.t.visible());
        set_borders(&mut d, BODY, 0, 1, 1, 2, 2, BorderSet::Box, red);
        let t = t0(&d);
        assert_eq!(t.cell(1, 1).unwrap().p.l, red);
        assert_eq!(t.cell(1, 1).unwrap().p.t, red);
        assert_eq!(t.cell(2, 2).unwrap().p.r, red);
        assert_eq!(t.cell(2, 2).unwrap().p.b, red);
        assert_eq!(t.cell(1, 0).unwrap().p.r, red, "Nachbar links");
        assert_ne!(t.cell(1, 1).unwrap().p.r, red, "innen unverändert");
        let blue = Border::solid(1.0, 0xFF0000FF);
        set_borders(&mut d, BODY, 0, 0, 0, 2, 2, BorderSet::InnerH, blue);
        let t = t0(&d);
        assert_eq!((t.cell(0, 1).unwrap().p.b, t.cell(1, 1).unwrap().p.t), (blue, blue));
        set_borders(&mut d, BODY, 0, 0, 0, 2, 2, BorderSet::Left, red);
        assert_eq!(t0(&d).cell(2, 0).unwrap().p.l, red);
        assert_ne!(t0(&d).cell(0, 1).unwrap().p.l, red);
        set_borders(&mut d, BODY, 0, 0, 0, 2, 2, BorderSet::All, red);
        assert!(t0(&d).rows.iter().all(|r| r.cells.iter().all(|c| c.p.l == red && c.p.t == red && c.p.r == red && c.p.b == red)));
        // verbundene Zelle: Außenkante liegt am Rand der Spanne
        let mut d = mk(2, 3);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 0, 1));
        set_borders(&mut d, BODY, 0, 0, 0, 0, 0, BorderSet::Right, red);
        assert_eq!(t0(&d).cell(0, 0).unwrap().p.r, red, "rechte Kante der verbundenen Zelle");
        assert_eq!(t0(&d).cell(0, 2).unwrap().p.l, red);
        set_borders(&mut d, BODY, 0, 0, 0, 1, 2, BorderSet::Inner, red);
        check(&d);
        set_cell_props(&mut d, BODY, 0, 5, 5, 9, 9, &|p| p.bg = 1);
        set_borders(&mut d, BODY, 0, 5, 5, 9, 9, BorderSet::All, red);
        set_borders(&mut d, BODY, 3, 0, 0, 1, 1, BorderSet::All, red);
        check(&d);
    }

    #[test]
    fn tabellenvorlage_anwenden() {
        let mut d = Doc::new();
        insert_table(&mut d, Pos::body(0, 0), 4, 2, &TableOpts::default());
        apply_style(&mut d, BODY, 0, "Elegant");
        check(&d);
        let t = d.body().table(0).unwrap();
        assert_eq!(t.p.style, "Elegant");
        assert_eq!(t.cell(0, 0).unwrap().p.bg, 0xFF1F3864);
        assert_eq!(t.cell(1, 0).unwrap().p.bg, 0);
        assert_eq!(t.cell(2, 1).unwrap().p.bg, 0xFFE9EDF4, "jede zweite Zeile");
        let hp = d.story(t.cell(0, 0).unwrap().story).para(0).unwrap();
        assert_eq!(hp.runs[0].a.p.color, Some(0xFFFFFFFF));
        assert_eq!(hp.runs[0].a.p.bold, Some(true));
        assert_eq!(hp.p.align, Some(Align::Center));
        // Vorlage wechseln nimmt Reste zurück
        apply_style(&mut d, BODY, 0, "Standard");
        let t = d.body().table(0).unwrap();
        assert_eq!(t.cell(0, 0).unwrap().p.bg, 0);
        assert_eq!(t.cell(2, 1).unwrap().p.bg, 0);
        let hp = d.story(t.cell(0, 0).unwrap().story).para(0).unwrap();
        assert_eq!(hp.runs[0].a.p.color, None);
        apply_style(&mut d, BODY, 0, "Gibt es nicht");
        assert_eq!(d.body().table(0).unwrap().p.style, "Standard");
        // Fußzeile und erste Spalte
        apply_style(&mut d, BODY, 0, "Finanzen");
        let t = d.body().table(0).unwrap();
        let first = d.story(t.cell(1, 0).unwrap().story).para(0).unwrap();
        assert_eq!(first.runs[0].a.p.bold, Some(true));
        assert_eq!(t.cell(3, 1).unwrap().p.t, Border::solid(1.0, 0xFF000000));
        check(&d);
    }

    #[test]
    fn sortieren() {
        let mut d = mk(5, 2);
        for (r, v) in ["Name", "b", "10", "A", "2"].iter().enumerate() {
            put(&mut d, r, 0, v);
            put(&mut d, r, 1, &format!("z{r}"));
        }
        sort_rows(&mut d, BODY, 0, 0, false, false, true);
        check(&d);
        let col: Vec<String> = (0..5).map(|r| get(&d, r, 0)).collect();
        assert_eq!(col, ["Name", "10", "2", "A", "b"]);
        assert_eq!(get(&d, 1, 1), "z2", "Zeile wandert mit");
        sort_rows(&mut d, BODY, 0, 0, false, true, true);
        let col: Vec<String> = (0..5).map(|r| get(&d, r, 0)).collect();
        assert_eq!(col, ["Name", "2", "10", "A", "b"], "Zahlen zuerst, Text am Ende (stabil)");
        sort_rows(&mut d, BODY, 0, 0, true, true, true);
        let col: Vec<String> = (0..5).map(|r| get(&d, r, 0)).collect();
        assert_eq!(col, ["Name", "10", "2", "A", "b"]);
        // ohne Kopf
        sort_rows(&mut d, BODY, 0, 0, false, false, false);
        assert_eq!(get(&d, 0, 0), "10");
        // verbundene Zellen: unverändert
        let mut d = mk(3, 2);
        put(&mut d, 1, 0, "b");
        put(&mut d, 2, 0, "a");
        assert!(merge_cells(&mut d, BODY, 0, 1, 1, 2, 1));
        sort_rows(&mut d, BODY, 0, 0, false, false, false);
        assert_eq!(get(&d, 1, 0), "b");
        sort_rows(&mut d, BODY, 0, 9, false, false, false);
        sort_rows(&mut d, BODY, 4, 0, false, false, false);
        check(&d);
    }

    #[test]
    fn tabelle_zu_text_und_zurueck() {
        let mut d = mk(2, 3);
        name_cells(&mut d);
        assert!(merge_cells(&mut d, BODY, 0, 1, 1, 1, 2));
        let p = table_to_text(&mut d, BODY, 0, "\t");
        check(&d);
        assert_eq!(p, Pos::body(0, 0));
        assert!(d.body().table(0).is_none());
        assert_eq!(d.body().para(0).unwrap().text(), "A1\tB1\tC1");
        assert_eq!(d.body().para(1).unwrap().text(), "A2\tB2 C2");
        assert_eq!(d.stories.len(), 1, "Zellen-Stories sind weg");
        // zurück
        let q = text_to_table(&mut d, Pos::body(0, 3), Pos::body(1, 0), '\t', &TableOpts { header: false, ..Default::default() });
        check(&d);
        let t = d.body().table(0).unwrap();
        assert_eq!((t.nrows(), t.ncols()), (2, 3));
        assert_eq!(cell_pos(&d, q.s), Some(cp(0, 0)));
        assert_eq!(get(&d, 0, 1), "B1");
        assert_eq!(get(&d, 1, 1), "B2 C2");
        // Absätze mit unterschiedlich vielen Teilen, Kopf, andere Trennzeichen, Formatierung bleibt
        let mut d = Doc::new();
        let p = d.story_mut(BODY).para_mut(0).unwrap();
        p.insert(0, "Name;Alter", &Attr::default());
        p.runs[0].a.p.bold = Some(true);
        d.story_mut(BODY).blocks.push(Block::para(Para::with_text("Standard", "Anna;30;x")));
        d.story_mut(BODY).blocks.push(Block::para(Para::with_text("Standard", "")));
        d.story_mut(BODY).blocks.push(Block::para(Para::with_text("Standard", "danach")));
        text_to_table(&mut d, Pos::body(0, 0), Pos::body(2, 0), ';', &TableOpts::default());
        check(&d);
        let t = d.body().table(0).unwrap();
        assert_eq!((t.nrows(), t.ncols(), t.p.header_rows), (3, 3, 1));
        assert_eq!(get(&d, 0, 0), "Name");
        assert_eq!(get(&d, 1, 2), "x");
        assert_eq!(get(&d, 2, 0), "");
        assert_eq!(d.story(t.cell(0, 0).unwrap().story).para(0).unwrap().runs[0].a.p.bold, Some(true));
        assert_eq!(d.body().para(1).unwrap().text(), "danach");
        // ungültig: Tabelle im Bereich, andere Story
        let mut d = mk(1, 1);
        let before = d.clone();
        text_to_table(&mut d, Pos::body(0, 0), Pos::body(1, 0), ',', &TableOpts::default());
        assert_eq!(d, before);
        text_to_table(&mut d, Pos::body(0, 0), Pos::new(5, 0, 0), ',', &TableOpts::default());
        assert_eq!(d, before);
        table_to_text(&mut d, 9, 9, ",");
        assert_eq!(d, before);
    }

    #[test]
    fn tabelle_teilen_und_verbinden() {
        let mut d = mk(4, 2);
        name_cells(&mut d);
        assert!(!split_table(&mut d, &cp(0, 0)));
        assert!(split_table(&mut d, &cp(2, 1)));
        check(&d);
        assert_eq!(d.body().len(), 4, "Tabelle, Absatz, Tabelle, Absatz");
        assert_eq!(d.body().table(0).unwrap().nrows(), 2);
        assert_eq!(d.body().table(2).unwrap().nrows(), 2);
        assert_eq!(d.body().table(0).unwrap().p.name, "Tabelle1");
        assert_ne!(d.body().table(2).unwrap().p.name, "Tabelle1");
        assert!(d.body().para(1).unwrap().is_empty());
        assert!(merge_tables(&mut d, BODY, 0));
        check(&d);
        assert_eq!(d.body().len(), 2);
        assert_eq!(d.body().table(0).unwrap().nrows(), 4);
        assert_eq!(get(&d, 3, 1), "B4");
        assert!(!merge_tables(&mut d, BODY, 0));
        // Spannen über der Trennlinie verhindern das Teilen
        let mut d = mk(3, 2);
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 1, 0));
        assert!(!split_table(&mut d, &cp(1, 1)));
        assert!(split_table(&mut d, &cp(2, 0)));
        check(&d);
        // verschiedene Spaltenzahl, Text zwischen den Tabellen
        let mut d = mk(2, 2);
        insert_table(&mut d, Pos::body(1, 0), 2, 3, &TableOpts::default());
        check(&d);
        assert_eq!(d.body().len(), 4, "Tabelle, Absatz, Tabelle, Absatz");
        assert!(!merge_tables(&mut d, BODY, 0));
        d.story_mut(BODY).para_mut(1).unwrap().insert(0, "x", &Attr::default());
        assert!(!merge_tables(&mut d, BODY, 0));
        assert!(!split_table(&mut d, &CellPos { story: BODY, b: 7, r: 1, c: 0 }));
    }

    fn eval1(expr: &str) -> Result<f64, String> {
        eval(&Doc::new(), BODY, 0, expr)
    }

    #[test]
    fn zahlen_aus_text() {
        assert_eq!(number_of("1.234,50 €"), Some(1234.5));
        assert_eq!(number_of("Summe: 12"), Some(12.0));
        assert_eq!(number_of("-3,5"), Some(-3.5));
        assert_eq!(number_of("3.14"), Some(3.14));
        assert_eq!(number_of("1.234"), Some(1234.0));
        assert_eq!(number_of("0.123"), Some(0.123));
        assert_eq!(number_of("1,234,567"), Some(1234567.0));
        assert_eq!(number_of("1.234.567,8"), Some(1234567.8));
        assert_eq!(number_of("1,234.5"), Some(1234.5));
        assert_eq!(number_of("abc"), None);
        assert_eq!(number_of(""), None);
        assert_eq!(number_of("5."), Some(5.0));
        assert_eq!(number_of("a 7 b 8"), Some(7.0));
        assert_eq!(number_of("50 %"), Some(50.0));
    }

    #[test]
    fn formeln_ausdruecke() {
        assert_eq!(eval1("=1+2*3"), Ok(7.0));
        assert_eq!(eval1("(1+2)*3"), Ok(9.0));
        assert_eq!(eval1("2^3^2"), Ok(512.0));
        assert_eq!(eval1("-2^2"), Ok(-4.0));
        assert_eq!(eval1("2*-3"), Ok(-6.0));
        assert_eq!(eval1("10/4"), Ok(2.5));
        assert_eq!(eval1("1,5+1.5"), Ok(3.0));
        assert_eq!(eval1("50%"), Ok(0.5));
        assert_eq!(eval1("200*19%"), Ok(38.0));
        assert_eq!(eval1("1.234,5 + 1"), Ok(1235.5));
        assert_eq!(eval1("round(2,567;2)"), Ok(2.57));
        assert_eq!(eval1("runden(1234,5678;1)"), Ok(1234.6));
        assert_eq!(eval1("round(2.5)"), Ok(3.0));
        assert_eq!(eval1("abs(-4)+sqrt(16)"), Ok(8.0));
        assert_eq!(eval1("wurzel(9)"), Ok(3.0));
        assert_eq!(eval1("sum(1;2;3)"), Ok(6.0));
        assert_eq!(eval1("summe(1, 2, 3)"), Ok(6.0));
        assert_eq!(eval1("mean(1;2;6)"), Ok(3.0));
        assert_eq!(eval1("mittelwert(2;4)"), Ok(3.0));
        assert_eq!(eval1("min(3;1;2)+max(3;1;2)"), Ok(4.0));
        assert_eq!(eval1("count(1;2;3)"), Ok(3.0));
        assert_eq!(eval1("anzahl(1;2)"), Ok(2.0));
        assert_eq!(eval1("product(2;3;4)"), Ok(24.0));
        assert_eq!(eval1("produkt(2;5)"), Ok(10.0));
        assert_eq!(eval1("sum 1+1"), Ok(2.0));
        assert_eq!(eval1("  = 3 × 4 ÷ 6 "), Ok(2.0));
        assert_eq!(eval1("3 − 1"), Ok(2.0));
        for bad in ["", "=", "1+", "(1", "1)", "1/0", "foo(1)", "1 2", "sqrt(-1)", "<A1>", "§", "round()", "min()", "mean()", "2^", "*3", "<A1", "sum(1;"] {
            assert!(eval1(bad).is_err(), "{bad:?} muss Fehler sein");
        }
        assert!(eval1("10^400").is_err());
        assert!(eval1("0^-1").is_err());
        // keine Abstürze bei Müll
        for junk in ["(((((", "))))", "<<<>>>", "<:>", "<A1:>", "sum(sum(sum(", "1e", "..", ",,", "%%", "-", "+-+-1", "a1:b"] {
            let _ = eval1(junk);
        }
    }

    #[test]
    fn formeln_mit_zellbezuegen() {
        let mut d = mk(4, 3);
        for (r, c, t) in [(0, 0, "10"), (1, 0, "20,5"), (2, 0, "1.000,50 €"), (0, 1, "x"), (1, 1, "4"), (2, 1, "")] {
            put(&mut d, r, c, t);
        }
        let e = |d: &Doc, x: &str| eval(d, BODY, 0, x);
        assert_eq!(e(&d, "<A1>+<A2>"), Ok(30.5));
        assert_eq!(e(&d, "=sum(<A1:A3>)"), Ok(1031.0));
        assert_eq!(e(&d, "sum <A1:A3>"), Ok(1031.0));
        assert_eq!(e(&d, "summe(<A1:B3>)"), Ok(1035.0));
        assert_eq!(e(&d, "count(<A1:B3>)"), Ok(4.0), "nur Zellen mit Zahl");
        assert_eq!(e(&d, "mean(<A1:A2>)"), Ok(15.25));
        assert_eq!(e(&d, "max(<A1:B3>)-min(<A1:B3>)"), Ok(996.5));
        assert_eq!(e(&d, "<B1>+1"), Ok(1.0), "Text zählt 0");
        assert_eq!(e(&d, "<B3>*2"), Ok(0.0), "leere Zelle");
        assert_eq!(e(&d, "<a1>*2"), Ok(20.0));
        assert_eq!(e(&d, "A1+A2"), Ok(30.5), "auch ohne Spitzklammern");
        assert_eq!(e(&d, "sum(A1:A2)"), Ok(30.5));
        assert_eq!(e(&d, "sum(<A1:A2>;<B2>)"), Ok(34.5));
        assert_eq!(e(&d, "<C4>"), Ok(0.0));
        assert!((e(&d, "<A3>*1,19").unwrap() - 1190.595).abs() < 1e-9);
        assert!(e(&d, "<A5>").is_err(), "Zelle nicht vorhanden");
        assert!(e(&d, "<D1>").is_err());
        assert!(e(&d, "<A0>").is_err());
        assert!(e(&d, "<A1:A9>").is_err());
        assert!(eval(&d, BODY, 9, "<A1>").is_err(), "keine Tabelle");
        assert_eq!(eval(&d, BODY, 9, "1+1"), Ok(2.0));
        // vertauschter Bereich
        assert_eq!(e(&d, "sum(<A3:A1>)"), Ok(1031.0));
        // verbundene Zelle: Wert der Ursprungszelle
        assert!(merge_cells(&mut d, BODY, 0, 0, 0, 1, 0));
        assert_eq!(e(&d, "<A2>"), e(&d, "<A1>"), "A2 ist überdeckt und zeigt den Ursprung");
    }

    #[test]
    fn formelfelder_in_zellen() {
        let mut d = mk(3, 2);
        put(&mut d, 0, 0, "5");
        put(&mut d, 1, 0, "7");
        // Formelfeld in B3
        let s = t0(&d).cell(2, 1).unwrap().story;
        d.story_mut(s).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::Formula { expr: "=sum(<A1:A2>)".into(), fmt: String::new() }), &Attr::default());
        check(&d);
        let pos = Pos::new(s, 0, 0);
        assert_eq!(formula_text(&d, pos, "=sum(<A1:A2>)"), "12");
        assert_eq!(formula_text(&d, pos, "=<A1>/3"), "1,67");
        assert_eq!(formula_text(&d, pos, "=<A1>*1,5"), "7,5");
        assert_eq!(formula_text(&d, pos, "=<A1>-<A2>"), "-2");
        assert_eq!(formula_text(&d, pos, "=1/3*0"), "0");
        assert_eq!(formula_text(&d, pos, "=-0.001"), "0");
        assert_eq!(formula_text(&d, pos, "=100"), "100");
        assert_eq!(formula_text(&d, pos, "=1/0"), "** Ausdruck fehlerhaft **");
        assert_eq!(formula_text(&d, pos, "=gibtsnicht(1)"), "** Ausdruck fehlerhaft **");
        // Bezug auf die Formelzelle selbst: weder Absturz noch Endlosschleife
        assert_eq!(formula_text(&d, pos, "=sum(<A1:B3>)"), "24", "die Formelzelle selbst zählt mit ihrem Ergebnis");
        // außerhalb von Tabellen: Zellbezüge sind Fehler, Rechnen geht
        assert_eq!(formula_text(&d, Pos::body(0, 0), "=<A1>"), "** Ausdruck fehlerhaft **");
        assert_eq!(formula_text(&d, Pos::body(0, 0), "=2*3"), "6");
        assert_eq!(formula_text(&d, Pos::new(999, 0, 0), "=2*3"), "6");
        // Formel in anderer Zelle wird mitgerechnet
        let s2 = t0(&d).cell(0, 1).unwrap().story;
        d.story_mut(s2).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::Formula { expr: "=<A1>*2".into(), fmt: String::new() }), &Attr::default());
        assert_eq!(formula_text(&d, pos, "=<B1>+1"), "11");
        // Zellformel über CellProps
        if let Some(c) = d.table_mut(BODY, 0).and_then(|t| t.cell_mut(1, 1)) {
            c.p.formula = "=<A1>+<A2>".into();
        }
        assert_eq!(formula_text(&d, pos, "=<B2>"), "12");
        // Zirkel: A1 = B1, B1 = A1
        if let Some(t) = d.table_mut(BODY, 0) {
            t.cell_mut(0, 0).unwrap().p.formula = "=<B1>".into();
            t.cell_mut(0, 1).unwrap().p.formula = "=<A1>".into();
        }
        let _ = formula_text(&d, pos, "=<A1>+<B1>");
    }

    #[test]
    fn unsinnige_eingaben_stuerzen_nicht() {
        let mut d = mk(2, 2);
        let bad = CellPos { story: 77, b: 5, r: 9, c: 9 };
        insert_rows(&mut d, &bad, 1, true);
        insert_cols(&mut d, &bad, 1, false);
        assert!(!unmerge(&mut d, &bad));
        assert!(!split_cell(&mut d, &bad, 2, true));
        assert!(!split_table(&mut d, &bad));
        assert_eq!(cell_text(&d, &bad), "");
        delete_rows(&mut d, 77, 5, 0, 1);
        delete_cols(&mut d, 77, 5, 0, 1);
        delete_table(&mut d, 77, 5);
        delete_table(&mut d, BODY, 5);
        merge_cells(&mut d, 77, 0, 0, 0, 1, 1);
        distribute_cols(&mut d, 77, 0, 0, 1);
        optimal_cols(&mut d, 77, 0, 100.0);
        apply_style(&mut d, 77, 0, "Elegant");
        sort_rows(&mut d, 77, 0, 0, false, false, false);
        clear_cells(&mut d, 77, 0, 0, 0, 1, 1);
        // kaputtes Raster (Zeilen unterschiedlich lang) wird nicht angefasst
        let mut d = mk(2, 2);
        d.table_mut(BODY, 0).unwrap().rows[1].cells.pop();
        let before = d.clone();
        insert_rows(&mut d, &cp(0, 0), 1, true);
        insert_cols(&mut d, &cp(0, 0), 1, true);
        delete_rows(&mut d, BODY, 0, 0, 0);
        delete_cols(&mut d, BODY, 0, 0, 0);
        merge_cells(&mut d, BODY, 0, 0, 0, 1, 1);
        move_col_edge(&mut d, BODY, 0, 1, 5.0);
        assert_eq!(d, before);
        // viele Zeilen/Spalten auf einmal
        let mut d = mk(1, 1);
        insert_rows(&mut d, &cp(0, 0), 5000, true);
        insert_cols(&mut d, &cp(0, 0), 5000, true);
        check(&d);
        assert_eq!((t0(&d).nrows(), t0(&d).ncols()), (1001, 101));
    }

    #[test]
    fn tabellen_in_tabellen_und_gc() {
        let mut d = mk(2, 2);
        let cs = t0(&d).cell(0, 0).unwrap().story;
        insert_table(&mut d, Pos::new(cs, 0, 0), 2, 2, &TableOpts::default());
        check(&d);
        assert_eq!(d.stories.len(), 1 + 4 + 4);
        delete_table(&mut d, BODY, 0);
        check(&d);
        assert_eq!(d.stories.len(), 1);
    }

    #[test]
    fn tabelle_mit_bereich_behaelt_sec() {
        let mut d = Doc::new();
        let sid = d.id();
        d.sections.insert(sid, Section::default());
        d.story_mut(BODY).para_mut(0).unwrap().sec = sid;
        insert_table(&mut d, Pos::body(0, 0), 3, 1, &TableOpts::default());
        assert_eq!(d.body().table(0).unwrap().sec, sid);
        split_table(&mut d, &cp(1, 0));
        assert_eq!(d.body().para(1).unwrap().sec, sid);
        assert_eq!(d.body().table(2).unwrap().sec, sid);
        check(&d);
    }
}
