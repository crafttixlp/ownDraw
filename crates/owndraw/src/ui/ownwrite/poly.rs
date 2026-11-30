//! Polygon, Kurve und „Punkte bearbeiten“: Knoten sammeln, einfügen, verschieben, löschen.

use super::ops::DrawTool;
use super::{Edit, Writer};
use owndraw_core::ownwrite::gfx::{self, PathNode};
use owndraw_core::ownwrite::{frames, Anchor, FrameKind, HAlign, Pos, VAlignF};

impl Writer {
    /// Neuen Knoten (Seite `pg`, Punkt in pt) zum entstehenden Pfad. `true` = beendet (Klick auf den ersten Knoten).
    pub fn poly_click(&mut self, pg: usize, x: f32, y: f32, k: f32, now: f64) -> bool {
        if self.poly.is_empty() {
            self.poly_page = pg;
        } else if pg != self.poly_page {
            return false;
        }
        let near = 8.0 / k.max(0.01);
        if self.poly.len() >= 3 {
            let f = self.poly[0];
            if (f.x - x).hypot(f.y - y) < near {
                self.finish_poly(true, now);
                return true;
            }
        }
        self.poly.push(PathNode::corner(x, y));
        false
    }

    /// Ziehen beim Kurvenwerkzeug: Griff des letzten Knotens.
    pub fn poly_drag(&mut self, x: f32, y: f32) {
        if let Some(n) = self.poly.last_mut() {
            let (dx, dy) = (x - n.x, y - n.y);
            if dx.hypot(dy) > 2.0 {
                n.ox = dx;
                n.oy = dy;
                n.ix = -dx;
                n.iy = -dy;
            }
        }
    }

    /// Entstehenden Pfad als Objekt einfügen.
    pub fn finish_poly(&mut self, closed: bool, now: f64) {
        let nodes = std::mem::take(&mut self.poly);
        self.draw_tool = None;
        if nodes.len() < 2 {
            return;
        }
        let page = self.poly_page;
        let (_, [x0, y0, ..]) = gfx::normalize(&nodes);
        let Some(h) = self.layout().hit(page, nodes[0].x, nodes[0].y) else { return };
        let pos = Pos { o: 0, ..h.pos };
        self.begin(Edit::Other, now);
        let fid = frames::insert_path(&mut self.d, pos, &nodes, closed);
        if fid == 0 {
            self.changed(now);
            return;
        }
        if let Some(f) = self.d.frames.get_mut(&fid) {
            f.anchor = Anchor::Para;
            f.halign = HAlign::From;
            f.valign = VAlignF::From;
            f.x = 0.0;
            f.y = 0.0;
        }
        self.relayout();
        if let Some((_, fb)) = self.layout().frame_box(fid) {
            let r = fb.r;
            if let Some(f) = self.d.frames.get_mut(&fid) {
                f.x = x0 - r.x;
                f.y = y0 - r.y;
            }
        }
        self.changed(now);
        self.select_frame(fid);
    }

    /// Pfad des gewählten Objekts (Knoten, geschlossen).
    fn sel_path(&self) -> Option<(u32, usize)> {
        let (id, n) = self.edit_pts?;
        matches!(self.d.frames.get(&id)?.kind, FrameKind::Path { .. }).then_some((id, n))
    }

    /// Knoten einfügen: in der Strecke nach dem gewählten Knoten.
    pub fn node_insert(&mut self, now: f64) -> bool {
        let Some((id, n)) = self.sel_path() else { return false };
        self.begin(Edit::Other, now);
        let mut ok = false;
        if let Some(f) = self.d.frames.get_mut(&id) {
            if let FrameKind::Path { nodes, closed, .. } = &mut f.kind {
                ok = gfx::insert_node(nodes, n.min(nodes.len().saturating_sub(1)), *closed);
            }
        }
        if ok {
            self.edit_pts = Some((id, n + 1));
        }
        self.changed(now);
        ok
    }

    /// Gewählten Knoten löschen (mindestens zwei bleiben).
    pub fn node_delete(&mut self, now: f64) -> bool {
        let Some((id, n)) = self.sel_path() else { return false };
        self.begin(Edit::Other, now);
        let mut ok = false;
        if let Some(f) = self.d.frames.get_mut(&id) {
            if let FrameKind::Path { nodes, .. } = &mut f.kind {
                ok = gfx::delete_node(nodes, n);
                self.edit_pts = Some((id, n.min(nodes.len().saturating_sub(1))));
            }
        }
        self.changed(now);
        ok
    }

    /// Gewählten Knoten zwischen Ecke und glatter Kurve umschalten.
    pub fn node_toggle(&mut self, now: f64) -> bool {
        let Some((id, n)) = self.sel_path() else { return false };
        self.begin(Edit::Other, now);
        if let Some(f) = self.d.frames.get_mut(&id) {
            let (fw, fh) = (f.w.max(1.0), f.h.max(1.0));
            if let FrameKind::Path { nodes, closed, .. } = &mut f.kind {
                let len = nodes.len();
                if let Some(nd) = nodes.get(n).copied() {
                    if nd.has_handles() {
                        nodes[n] = PathNode::corner(nd.x, nd.y);
                    } else {
                        // Griff parallel zur Verbindung der Nachbarn
                        let prev = nodes.get(if n == 0 { if *closed { len - 1 } else { 0 } } else { n - 1 }).copied().unwrap_or(nd);
                        let next = nodes.get(if n + 1 >= len { if *closed { 0 } else { n } } else { n + 1 }).copied().unwrap_or(nd);
                        let (dx, dy) = ((next.x - prev.x) / 6.0, (next.y - prev.y) / 6.0);
                        let _ = (fw, fh);
                        nodes[n] = PathNode::smooth(nd.x, nd.y, dx, dy);
                    }
                }
            }
        }
        self.changed(now);
        true
    }

    /// Ziehpunkt `which` (0 = Knoten, 1 = Griff davor, 2 = Griff danach) des Knotens `idx` auf Seitenpunkt `(x, y)`.
    pub fn node_move(&mut self, id: u32, idx: usize, which: u8, x: f32, y: f32) {
        let Some((_, fb)) = self.layout().frame_box(id) else { return };
        let r = fb.r;
        if r.w < 0.01 || r.h < 0.01 {
            return;
        }
        let (fx, fy) = ((x - r.x) / r.w, (y - r.y) / r.h);
        if let Some(f) = self.d.frames.get_mut(&id) {
            if let FrameKind::Path { nodes, .. } = &mut f.kind {
                if let Some(n) = nodes.get_mut(idx) {
                    match which {
                        0 => {
                            n.x = fx;
                            n.y = fy;
                        }
                        1 => {
                            n.ix = fx - n.x;
                            n.iy = fy - n.y;
                        }
                        _ => {
                            n.ox = fx - n.x;
                            n.oy = fy - n.y;
                        }
                    }
                }
            }
        }
    }

    /// Bildschirmlage der Ziehpunkte eines Pfads: je Knoten (Knoten, Griff davor, Griff danach) in Seitenpunkten.
    pub fn node_points(&self, id: u32) -> Option<(usize, Vec<[(f32, f32); 3]>)> {
        let (pi, fb) = self.lay().frame_box(id)?;
        let r = fb.r;
        let f = self.d.frames.get(&id)?;
        let FrameKind::Path { nodes, .. } = &f.kind else { return None };
        Some((pi, nodes.iter().map(|n| [(r.x + n.x * r.w, r.y + n.y * r.h), (r.x + (n.x + n.ix) * r.w, r.y + (n.y + n.iy) * r.h), (r.x + (n.x + n.ox) * r.w, r.y + (n.y + n.oy) * r.h)]).collect()))
    }

    /// Lage des Ziehpunkts der ausgewählten Form: (Seite, Punkt in pt). Gedrehte Formen haben keinen.
    pub fn adj_handle(&self) -> Option<(u32, usize, (f32, f32))> {
        let id = self.sel_frame()?;
        let f = self.d.frames.get(&id)?;
        let FrameKind::Shape { shape: owndraw_core::ownwrite::ShapeKind::Std(s), .. } = &f.kind else { return None };
        if f.rot.abs() > 0.01 {
            return None;
        }
        let (hx, hy) = owndraw_core::ownwrite::shapes::handle_pos(*s, f.adj)?;
        let (pi, fb) = self.lay().frame_box(id)?;
        Some((id, pi, (fb.r.x + hx * fb.r.w, fb.r.y + hy * fb.r.h)))
    }

    /// Ziehpunkt der Form `id` auf Seitenpunkt `x` setzen.
    pub fn adj_set(&mut self, id: u32, x: f32) {
        let Some((_, fb)) = self.layout().frame_box(id) else { return };
        let r = fb.r;
        let fx = (x - r.x) / r.w.max(0.01);
        if let Some(f) = self.d.frames.get_mut(&id) {
            if let FrameKind::Shape { shape: owndraw_core::ownwrite::ShapeKind::Std(s), .. } = &f.kind {
                if let Some(v) = owndraw_core::ownwrite::shapes::handle_value(*s, fx, 0.0) {
                    f.adj = Some(v);
                }
            }
        }
    }

    /// Ist das Polygon-/Kurvenwerkzeug aktiv?
    pub fn poly_tool(&self) -> Option<bool> {
        match self.draw_tool {
            Some(DrawTool::Poly { curve }) => Some(curve),
            _ => None,
        }
    }
}
