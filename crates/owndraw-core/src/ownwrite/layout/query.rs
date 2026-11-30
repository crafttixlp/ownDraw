//! Abfragen auf dem fertigen Satz: Cursor, Treffer, Auswahlflächen, Zeile hoch/runter.

use super::*;

/// Cursor-Geometrie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub page: usize,
    pub x: f32,
    /// Oberkante und Höhe der Zeile.
    pub y: f32,
    pub h: f32,
}

/// Ergebnis eines Treffertests.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Nächstgelegene Textposition.
    pub pos: Pos,
    /// Fläche, in der der Punkt liegt (`None` = Seitenrand außerhalb aller Flächen).
    pub region: Option<RegionKind>,
    /// Oberster Rahmen unter dem Punkt.
    pub frame: Option<u32>,
    /// Der Punkt liegt genau auf Text (nicht daneben/darunter).
    pub on_text: bool,
}

/// Spalten- oder Zeilengrenze einer Tabelle unter dem Zeiger.
#[derive(Clone, Debug, PartialEq)]
pub struct GridEdge {
    pub story: u32,
    pub b: usize,
    /// Index der Spaltengrenze (0 = linke Außenkante) bzw. Zeile, deren Unterkante gemeint ist.
    pub col: Option<usize>,
    pub row: Option<usize>,
}

impl Layout {
    /// Cursor für eine Position. Am Zeilenumbruch gehört die Position zur folgenden Zeile.
    pub fn caret(&self, pos: Pos) -> Option<Caret> {
        let lines = self.lines_of(pos.s, pos.b);
        if lines.is_empty() {
            // Tabelle als Auswahlgrenze: linke/rechte Kante des Rasters
            for (pi, p) in self.pages.iter().enumerate() {
                if let Some(g) = p.grids.iter().find(|g| g.story == pos.s && g.b == pos.b) {
                    let r = g.rect();
                    return Some(Caret { page: pi, x: if pos.o == 0 { r.x } else { r.right() }, y: r.y, h: r.h });
                }
            }
            return None;
        }
        let mut best = None;
        for (pi, l) in &lines {
            if pos.o >= l.start && pos.o <= l.end {
                best = Some((*pi, *l));
                if pos.o < l.end || l.last {
                    break;
                }
            }
        }
        let (pi, l) = best.or_else(|| lines.last().map(|(p, l)| (*p, *l)))?;
        let i = pos.o.saturating_sub(l.start).min(l.xs.len().saturating_sub(1));
        Some(Caret { page: pi, x: l.xs.get(i).copied().unwrap_or(l.x), y: l.y, h: l.h })
    }

    /// Zeile (Seite, Index in `items`), in der die Schreibmarke für `pos` steht (wie [`Self::caret`]).
    pub fn line_ref(&self, pos: Pos) -> Option<(usize, usize)> {
        let refs = self.index.get(&(pos.s, pos.b))?;
        let mut best = None;
        for &(pi, ii) in refs {
            let Some(Item::Line(l)) = self.pages.get(pi as usize).and_then(|p| p.items.get(ii as usize)) else { continue };
            if pos.o >= l.start && pos.o <= l.end {
                best = Some((pi as usize, ii as usize));
                if pos.o < l.end || l.last {
                    break;
                }
            }
        }
        best.or_else(|| refs.last().map(|&(p, i)| (p as usize, i as usize)))
    }

    /// Gedrehter Bereich (senkrechter Text), in dem die Schreibmarke für `pos` steht: Seite und Bereich. Die Werte von
    /// [`Self::caret`] gelten dann ungedreht und sind mit [`RotZone::fwd`] auf die Seite zu bringen.
    pub fn caret_zone(&self, pos: Pos) -> Option<(usize, RotZone)> {
        let (pi, ii) = self.line_ref(pos)?;
        self.pages.get(pi)?.rot_at(ii).map(|z| (pi, z.clone()))
    }

    /// Läuft die Zeile mit `pos` rechts nach links (Absatzrichtung)? Erkennbar an der Lage der Schreibmarken.
    pub fn line_rtl(&self, pos: Pos) -> bool {
        let Some((pi, ii)) = self.line_ref(pos) else { return false };
        match self.pages.get(pi).and_then(|p| p.items.get(ii)) {
            Some(Item::Line(l)) => {
                let (a, b) = (l.xs.first().copied().unwrap_or(l.x), l.xs.last().copied().unwrap_or(l.x));
                if l.end > l.start {
                    b < a - 0.01
                } else {
                    // leere Zeile: Schreibmarke am rechten Rand
                    a > l.x + l.w * 0.5 + 0.01
                }
            }
            _ => false,
        }
    }

    /// Schreibmarke optisch nach links (`dir` < 0) oder rechts bewegen, wenn die Zeile gemischte oder
    /// rechts-nach-links-Schrift hat. `None` bei reinem Links-nach-rechts-Text (dann gilt die logische Bewegung) und
    /// am Zeilenrand (dann wechselt die Oberfläche logisch in die Nachbarzeile).
    pub fn visual_move(&self, pos: Pos, dir: i32) -> Option<Pos> {
        let (pi, ii) = self.line_ref(pos)?;
        let Some(Item::Line(l)) = self.pages.get(pi).and_then(|p| p.items.get(ii)) else { return None };
        let mono = l.xs.windows(2).all(|w| w[1] >= w[0] - 0.01);
        if mono && !self.line_rtl(pos) {
            return None;
        }
        let k = pos.o.saturating_sub(l.start).min(l.xs.len().saturating_sub(1));
        let cx = l.xs.get(k).copied()?;
        let mut best: Option<(f32, usize)> = None;
        for (j, x) in l.xs.iter().enumerate() {
            if j == k {
                continue;
            }
            // am Ende einer umbrochenen Zeile nicht hinter das Leerzeichen
            if !l.last && j + l.start == l.end && l.end > l.start {
                continue;
            }
            let d = (x - cx) * dir as f32;
            if d > 0.01 && best.is_none_or(|(bd, bj)| d < bd - 0.001 || ((d - bd).abs() <= 0.001 && j < bj)) {
                best = Some((d, j));
            }
        }
        best.map(|(_, j)| Pos { s: l.story, b: l.b, o: l.start + j })
    }

    /// Seite, auf der eine Position steht.
    pub fn page_of(&self, pos: Pos) -> usize {
        self.caret(pos).map(|c| c.page).unwrap_or(0)
    }

    /// Position in einer Zeile für eine x-Koordinate.
    pub fn pos_in_line(l: &Line, x: f32) -> Pos {
        let mut best = (f32::MAX, 0usize);
        for (i, cx) in l.xs.iter().enumerate() {
            let d = (cx - x).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        let mut o = l.start + best.1;
        // Am Ende einer umbrochenen Zeile vor dem abschließenden Leerzeichen/Umbruch bleiben
        if !l.last && o == l.end && l.end > l.start {
            o = l.end - 1;
        }
        Pos { s: l.story, b: l.b, o }
    }

    /// Treffertest: nächstgelegene Textposition zu einem Punkt auf einer Seite.
    pub fn hit(&self, page: usize, x: f32, y: f32) -> Option<Hit> {
        let p = self.pages.get(page)?;
        let frame = p.frames().filter(|f| f.r.contains(x, y)).last().map(|f| f.id);
        let region = p.regions.iter().filter(|r| r.r.contains(x, y)).max_by_key(|r| r.depth).or_else(|| {
            p.regions
                .iter()
                .filter(|r| matches!(r.kind, RegionKind::Body { .. } | RegionKind::Header | RegionKind::Footer | RegionKind::Note(_)))
                .min_by(|a, b| a.r.dist(x, y).total_cmp(&b.r.dist(x, y)))
        });
        let inside = p.regions.iter().any(|r| r.r.contains(x, y));
        // gedrehter Text: Punkt zurückdrehen, nur Zeilen dieses Bereichs
        let zone = p.rots.iter().filter(|z| z.r.expand(1.0).contains(x, y) && region.is_none_or(|r| r.story == z.story)).min_by_key(|z| z.last - z.first).cloned();
        let (x, y) = match &zone {
            Some(z) => z.back(x, y),
            None => (x, y),
        };
        let zr = zone.as_ref().map(|z| (z.first, z.last));
        let pick = |filter: &dyn Fn(&Line) -> bool| -> Option<&Line> {
            let mut best: Option<(f32, &Line)> = None;
            for (ii, it) in p.items.iter().enumerate() {
                let Item::Line(l) = it else { continue };
                if zr.is_some_and(|(a, b)| ii <= a || ii >= b) || !filter(l) {
                    continue;
                }
                let dy = if y < l.y {
                    l.y - y
                } else if y > l.y + l.h {
                    y - (l.y + l.h)
                } else {
                    0.0
                };
                let dx = if x < l.x {
                    l.x - x
                } else if x > l.x + l.w {
                    x - (l.x + l.w)
                } else {
                    0.0
                };
                let d = dy * 4.0 + dx * 0.01;
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, l));
                }
            }
            best.map(|(_, l)| l)
        };
        let line = match region {
            Some(r) if zone.is_some() => pick(&|l: &Line| l.story == r.story).or_else(|| pick(&|_| true)),
            Some(r) => {
                let rr = r.r.expand(0.5);
                pick(&|l: &Line| l.story == r.story && rr.contains(l.x.max(rr.x).min(rr.right()), l.y + l.h * 0.5))
                    .or_else(|| pick(&|l: &Line| rr.contains(l.x.max(rr.x).min(rr.right()), l.y + l.h * 0.5)))
                    .or_else(|| pick(&|l: &Line| l.story == r.story))
            }
            None => None,
        }
        .or_else(|| pick(&|l: &Line| l.root == 0))
        .or_else(|| pick(&|_| true))?;
        let pos = Layout::pos_in_line(line, x);
        let x0 = line.xs.first().copied().unwrap_or(line.x);
        let x1 = line.xs.last().copied().unwrap_or(line.x);
        let on_text = y >= line.y && y <= line.y + line.h && x >= x0.min(x1) && x <= x0.max(x1);
        Some(Hit { pos, region: if inside { region.map(|r| r.kind.clone()) } else { None }, frame, on_text })
    }

    /// Spalten-/Zeilengrenze einer Tabelle nahe dem Punkt (Toleranz `tol` in pt); die innerste Tabelle gewinnt.
    pub fn grid_edge(&self, page: usize, x: f32, y: f32, tol: f32) -> Option<GridEdge> {
        let p = self.pages.get(page)?;
        let mut best: Option<(&TableGrid, GridEdge)> = None;
        for g in &p.grids {
            let r = g.rect();
            if !r.expand(tol).contains(x, y) {
                continue;
            }
            let col = g.xs.iter().position(|cx| (cx - x).abs() <= tol);
            let row = g.rows.iter().find(|(_, _, y1)| (y1 - y).abs() <= tol).map(|(i, _, _)| *i);
            if col.is_none() && row.is_none() {
                continue;
            }
            if best.as_ref().is_none_or(|(bg, _)| g.depth >= bg.depth) {
                best = Some((g, GridEdge { story: g.story, b: g.b, col, row: if col.is_some() { None } else { row } }));
            }
        }
        best.map(|(_, e)| e)
    }

    /// Flächen einer Auswahl `a..b` (gleiche Story, geordnet): je Zeile ein Rechteck (bei gemischter Schreibrichtung
    /// je Lauf eines), Tabellen im Bereich ganz; in gedrehtem Text auf die Seite gedreht.
    pub fn sel_rects(&self, a: Pos, b: Pos) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        if a.s != b.s || (b.b, b.o) < (a.b, a.o) {
            return out;
        }
        for blk in a.b..=b.b {
            let has_lines = self.index.get(&(a.s, blk)).is_some_and(|v| !v.is_empty());
            if !has_lines {
                let (aa, bb) = (if blk == a.b { a } else { Pos { o: 0, b: blk, ..a } }, if blk == b.b { b } else { Pos { o: 1, b: blk, ..a } });
                out.extend(self.sel_rects_plain(aa, bb));
                continue;
            }
            let from = if blk == a.b { a.o } else { 0 };
            let to = if blk == b.b { b.o } else { usize::MAX };
            for &(pi, ii) in self.index.get(&(a.s, blk)).map(|v| v.as_slice()).unwrap_or(&[]) {
                let (pi, ii) = (pi as usize, ii as usize);
                let Some(pg) = self.pages.get(pi) else { continue };
                let Some(Item::Line(l)) = pg.items.get(ii) else { continue };
                let zone = pg.rot_at(ii);
                let mut put = |r: Rect| out.push((pi, zone.map_or(r, |z| z.rect(&r))));
                let s = from.max(l.start);
                let e = to.min(l.end);
                let para_end_in_sel = l.last && to == usize::MAX;
                if s > e || (s == e && !para_end_in_sel) {
                    continue;
                }
                let mono = l.xs.windows(2).all(|w| w[1] >= w[0] - 0.01);
                if mono {
                    let x0 = l.xs.get(s - l.start).copied().unwrap_or(l.x);
                    let mut x1 = l.xs.get(e - l.start).copied().unwrap_or(x0);
                    if para_end_in_sel {
                        x1 += (l.h * 0.3).max(3.0);
                    }
                    put(Rect::new(x0.min(x1), l.y, (x1 - x0).abs(), l.h));
                    continue;
                }
                // gemischte Richtung: Ausdehnung jedes Zeichens aus seinem Textstück und den Schreibmarken
                let mut spans: Vec<(f32, f32)> = Vec::new();
                for i in s..e {
                    let k = i - l.start;
                    let (Some(&xa), Some(&xb)) = (l.xs.get(k), l.xs.get(k + 1)) else { continue };
                    let sg = l.segs.iter().find(|sg| sg.len > 0 && i >= sg.start && i < sg.start + sg.len);
                    let (lo, hi) = match sg {
                        Some(sg) => {
                            let (sx0, sx1) = (sg.x, sg.x + sg.w);
                            let rtl = (xa - sx0).abs() > (xa - sx1).abs();
                            let inside = xb >= sx0 - 0.01 && xb <= sx1 + 0.01 && i + 1 < sg.start + sg.len;
                            let other = if inside { xb } else if rtl { sx0 } else { sx1 };
                            (xa.min(other), xa.max(other))
                        }
                        None => (xa.min(xb), xa.max(xb)),
                    };
                    if hi - lo < l.h * 4.0 || sg.is_some() {
                        spans.push((lo, hi));
                    }
                }
                for (x0, x1) in crate::ownwrite::frames::merge_spans(spans) {
                    put(Rect::new(x0, l.y, x1 - x0, l.h));
                }
                if para_end_in_sel {
                    let xe = l.xs.last().copied().unwrap_or(l.x);
                    let d = (l.h * 0.3).max(3.0);
                    put(Rect::new(if self.line_rtl(Pos { s: l.story, b: l.b, o: l.end }) { xe - d } else { xe }, l.y, d, l.h));
                }
            }
        }
        out
    }

    /// Ältere Fassung für Tabellen als Auswahlgrenze.
    fn sel_rects_plain(&self, a: Pos, b: Pos) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        if a.s != b.s || (b.b, b.o) < (a.b, a.o) {
            return out;
        }
        for blk in a.b..=b.b {
            let lines = self.lines_of(a.s, blk);
            if lines.is_empty() {
                // Tabelle: ganz markiert, wenn sie vollständig im Bereich liegt
                let from = if blk == a.b { a.o } else { 0 };
                let to = if blk == b.b { b.o } else { 1 };
                if from == 0 && to >= 1 {
                    for (pi, p) in self.pages.iter().enumerate() {
                        for g in p.grids.iter().filter(|g| g.story == a.s && g.b == blk) {
                            out.push((pi, g.rect()));
                        }
                    }
                }
                continue;
            }
            let from = if blk == a.b { a.o } else { 0 };
            let to = if blk == b.b { b.o } else { usize::MAX };
            for (pi, l) in lines {
                let s = from.max(l.start);
                let e = to.min(l.end);
                let para_end_in_sel = l.last && to == usize::MAX;
                if s > e || (s == e && !para_end_in_sel) {
                    continue;
                }
                let x0 = l.xs.get(s - l.start).copied().unwrap_or(l.x);
                let mut x1 = l.xs.get(e - l.start).copied().unwrap_or(x0);
                if para_end_in_sel {
                    // Absatzmarke mit markieren
                    x1 += (l.h * 0.3).max(3.0);
                }
                out.push((pi, Rect::new(x0.min(x1), l.y, (x1 - x0).abs(), l.h)));
            }
        }
        out
    }

    /// Anfang und Ende der Zeile, in der `pos` steht.
    pub fn line_bounds(&self, pos: Pos) -> (Pos, Pos) {
        let lines = self.lines_of(pos.s, pos.b);
        let mut cur = None;
        for (_, l) in &lines {
            if pos.o >= l.start && pos.o <= l.end {
                cur = Some(*l);
                if pos.o < l.end || l.last {
                    break;
                }
            }
        }
        match cur {
            Some(l) => {
                let end = if !l.last && l.end > l.start { l.end - 1 } else { l.end };
                (Pos { o: l.start, ..pos }, Pos { o: end, ..pos })
            }
            None => (pos, pos),
        }
    }

    /// Eine Zeile hoch (`dir` < 0) oder runter: Position in der nächsten Zeile desselben Textflusses bei `goal_x`.
    /// `None` am Anfang/Ende des Textflusses.
    pub fn vertical(&self, pos: Pos, goal_x: f32, dir: i32) -> Option<Pos> {
        let c = self.caret(pos)?;
        let cur = self.lines_of(pos.s, pos.b).into_iter().find(|(pi, l)| *pi == c.page && (l.y - c.y).abs() < 0.01 && pos.o >= l.start && pos.o <= l.end).map(|(_, l)| l)?;
        let root = cur.root;
        let (cy0, cy1) = (cur.y, cur.y + cur.h);
        // 1. Geometrisch auf derselben Seite: nächste Zeile darunter/darüber, die x überdeckt
        let page = self.pages.get(c.page)?;
        let mut best: Option<(f32, &Line)> = None;
        for l in page.lines().filter(|l| l.root == root) {
            let ok = if dir > 0 { l.y >= cy1 - 0.5 } else { l.y + l.h <= cy0 + 0.5 };
            if !ok || std::ptr::eq(l, cur) {
                continue;
            }
            let (lx0, lx1) = (l.x.min(l.xs.first().copied().unwrap_or(l.x)), (l.x + l.w).max(l.xs.last().copied().unwrap_or(l.x)));
            let dx = if goal_x < lx0 {
                lx0 - goal_x
            } else if goal_x > lx1 {
                goal_x - lx1
            } else {
                0.0
            };
            let dy = if dir > 0 { l.y - cy1 } else { cy0 - (l.y + l.h) };
            // Zeilen in derselben Spalte bevorzugen: waagerechter Abstand zählt stark
            let d = dy.max(0.0) + dx * 1000.0;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, l));
            }
        }
        if let Some((d, l)) = best {
            if d < 1000.0 * 0.5 {
                return Some(Layout::pos_in_line(l, goal_x));
            }
        }
        // 2. Lesereihenfolge: nächste/vorige Zeile desselben Flusses (auch auf anderen Seiten/Spalten)
        let mut all: Vec<&Line> = Vec::new();
        for p in &self.pages {
            all.extend(p.lines().filter(|l| l.root == root));
        }
        let i = all.iter().position(|l| std::ptr::eq(*l, cur))?;
        let next = if dir > 0 {
            all.get(i + 1..)?.iter().find(|l| (l.y - cur.y).abs() > 0.01 || l.story != cur.story).copied()
        } else {
            all.get(..i)?.iter().rev().find(|l| (l.y - cur.y).abs() > 0.01 || l.story != cur.story).copied()
        };
        next.map(|l| Layout::pos_in_line(l, goal_x))
    }

    /// Fläche (Seite, Rechteck in pt) des Steuerelements an `pos`.
    pub fn control_box(&self, pos: Pos) -> Option<(usize, Rect)> {
        for (pi, p) in self.pages.iter().enumerate() {
            for it in &p.items {
                if let Item::Inline(ib) = it {
                    if ib.pos == pos {
                        return Some((pi, ib.r));
                    }
                }
            }
        }
        None
    }

    /// Steuerelement unter dem Punkt (Seite `page`, x/y in pt): Position und Fläche.
    pub fn control_at(&self, page: usize, x: f32, y: f32) -> Option<(Pos, Rect)> {
        let p = self.pages.get(page)?;
        p.items.iter().rev().find_map(|it| match it {
            Item::Inline(ib) if x >= ib.r.x && x <= ib.r.x + ib.r.w && y >= ib.r.y && y <= ib.r.y + ib.r.h => Some((ib.pos, ib.r)),
            _ => None,
        })
    }

    /// Platzierter Rahmen mit Seite.
    pub fn frame_box(&self, id: u32) -> Option<(usize, &FrameBox)> {
        for (pi, p) in self.pages.iter().enumerate() {
            if let Some(f) = p.frames().find(|f| f.id == id) {
                return Some((pi, f));
            }
        }
        None
    }

    /// Flächen einer Zelle (je Seite eine, falls die Zeile umbricht).
    pub fn cell_rects(&self, story: u32, b: usize, r: usize, c: usize) -> Vec<(usize, Rect)> {
        let mut v = Vec::new();
        for (pi, p) in self.pages.iter().enumerate() {
            for reg in &p.regions {
                if reg.kind == (RegionKind::Cell { story, b, r, c }) {
                    v.push((pi, reg.r));
                }
            }
        }
        v
    }

    /// Raster einer Tabelle je Seite.
    pub fn grids(&self, story: u32, b: usize) -> Vec<(usize, &TableGrid)> {
        let mut v = Vec::new();
        for (pi, p) in self.pages.iter().enumerate() {
            v.extend(p.grids.iter().filter(|g| g.story == story && g.b == b).map(|g| (pi, g)));
        }
        v
    }

    /// Erste Seite (ab 0), auf der ein Block des Haupttexts beginnt.
    pub fn page_of_block(&self, s: u32, b: usize) -> Option<usize> {
        self.lines_of(s, b).first().map(|(p, _)| *p).or_else(|| self.grids(s, b).first().map(|(p, _)| *p))
    }
}
