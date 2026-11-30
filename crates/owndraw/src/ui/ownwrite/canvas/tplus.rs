//! „Plus“-Griff am Tabellenrand: Fährt der Zeiger über die Linie einer Spaltengrenze am oberen oder einer Zeilengrenze
//! am linken Tabellenrand, erscheint ein kleines Plus. Ein Klick fügt dort eine Spalte bzw. Zeile ein.

use super::super::{Edit, Writer};
use crate::style::{c, pal};
use egui::{pos2, vec2, Pos2, Stroke};
use owndraw_core::ownwrite::table;

/// Ein Griff am Tabellenrand (Seitenmaße in pt).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plus {
    pub page: usize,
    pub story: u32,
    pub b: usize,
    /// `true` = Spalte einfügen (Griff oben), sonst Zeile (Griff links).
    pub col: bool,
    /// Index der Spalte/Zeile rechts bzw. unterhalb der Grenze (bei der Zeilen-/Spaltenzahl: am Ende).
    pub at: usize,
    /// Mitte des Griffs auf der Seite.
    pub c: (f32, f32),
    /// Länge der Einfügelinie: von … bis auf der Seite (x bzw. y).
    pub span: (f32, f32),
    /// Lage der Linie (y beim Spalten-, x beim Zeilengriff).
    pub line: f32,
}

/// Griff unter dem Punkt (`x`, `y` auf Seite `page` in pt), `k` = Bildschirmpunkte je pt. Die innerste Tabelle gewinnt.
pub fn find(w: &Writer, page: usize, x: f32, y: f32, k: f32) -> Option<Plus> {
    let k = k.max(0.1);
    let (tol, off) = (8.0 / k, 8.0 / k);
    let pg = w.lay().pages.get(page)?;
    let mut best: Option<(u16, Plus)> = None;
    for g in &pg.grids {
        let r = g.rect();
        if !(r.w > 1.0 && r.h > 1.0) {
            continue;
        }
        let mut cand: Option<Plus> = None;
        // Spaltengrenzen oberhalb der Tabelle (Griff liegt knapp über der Kante)
        for (j, &cx) in g.xs.iter().enumerate() {
            let ctr = (cx, r.y - off);
            if (x - ctr.0).abs() <= tol && (y - ctr.1).abs() <= tol {
                cand = Some(Plus { page, story: g.story, b: g.b, col: true, at: j, c: ctr, span: (r.y, r.y + r.h), line: cx });
            }
        }
        // Zeilengrenzen links der Tabelle
        let mut edges: Vec<(usize, f32)> = g.rows.iter().map(|(i, top, _)| (*i, *top)).collect();
        if let Some((i, _, bottom)) = g.rows.last() {
            edges.push((*i + 1, *bottom));
        }
        for (at, ey) in edges {
            let ctr = (r.x - off, ey);
            if (x - ctr.0).abs() <= tol && (y - ctr.1).abs() <= tol {
                cand = Some(Plus { page, story: g.story, b: g.b, col: false, at, c: ctr, span: (r.x, r.x + r.w), line: ey });
            }
        }
        if let Some(p) = cand {
            if best.as_ref().is_none_or(|(d, _)| g.depth >= *d) {
                best = Some((g.depth, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Fügt Spalte oder Zeile an der Grenze des Griffs ein (ein Rückgängig-Schritt). Rückgabe: ob etwas eingefügt wurde.
pub fn apply(w: &mut Writer, p: Plus, now: f64) -> bool {
    w.begin(Edit::Other, now);
    let ok = if p.col { table::insert_col_at(&mut w.d, p.story, p.b, p.at) } else { table::insert_row_at(&mut w.d, p.story, p.b, p.at) };
    w.changed(now);
    ok
}

/// Zeichnet den Griff unter dem Zeiger (falls einer da ist) samt Einfügelinie.
pub fn paint(w: &Writer, ui: &egui::Ui, hover: Option<Pos2>) {
    let Some(hp) = hover else { return };
    if w.geo.pages.is_empty() {
        return;
    }
    let (pg, x, y) = w.geo.to_page(hp);
    let Some(p) = find(w, pg, x, y, w.geo.k) else { return };
    let Some(page) = w.geo.pages.get(p.page) else { return };
    let k = w.geo.k;
    let sc = |x: f32, y: f32| pos2(page.min.x + x * k, page.min.y + y * k);
    let pt = ui.painter_at(ui.clip_rect());
    let acc = c(pal().accent);
    // Einfügelinie
    let (a, b) = if p.col { (sc(p.line, p.span.0), sc(p.line, p.span.1)) } else { (sc(p.span.0, p.line), sc(p.span.1, p.line)) };
    pt.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.5, acc), 4.0, 3.0));
    // Griff
    let ctr = sc(p.c.0, p.c.1);
    let r = 7.0;
    pt.circle(ctr, r, acc, Stroke::new(1.0, egui::Color32::WHITE));
    let arm = vec2(r * 0.5, 0.0);
    pt.line_segment([ctr - arm, ctr + arm], Stroke::new(1.6, egui::Color32::WHITE));
    pt.line_segment([ctr - arm.yx(), ctr + arm.yx()], Stroke::new(1.6, egui::Color32::WHITE));
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
}
