//! Fenster: zweite Ansicht desselben Dokuments (geteilt nebeneinander) und die Fensterliste der geöffneten
//! Textdokumente.
//!
//! Das Dokument selbst (`Writer::d`, Verlauf, Suchen, Seitenleiste) gibt es nur einmal. Eine Ansicht ist alles, was
//! zur Darstellung gehört: Schreibmarke, Auswahl, Rollstand, Maßstab, Satz. Die inaktive Ansicht liegt in [`Pane`];
//! [`swap`] tauscht sie mit der aktiven. So wirken Leisten, Menüs und Tastatur immer auf die Ansicht, in die zuletzt
//! geklickt wurde.

use super::ops::CellSel;
use super::{canvas, Geo, Writer, ZoomMode};
use crate::app::Shared;
use egui::{Rect, UiBuilder};
use owndraw_core::ownwrite::{Attr, Layout, Pos};

/// Die Darstellung der inaktiven Ansicht.
pub struct Pane {
    cur: Pos,
    anchor: Pos,
    origin: Pos,
    cells: Option<CellSel>,
    frame: Option<u32>,
    frame_extra: Vec<u32>,
    goal_x: Option<f32>,
    pend: Option<Attr>,
    lay: Layout,
    lay_rev: u64,
    geo: Geo,
    canvas: canvas::State,
    zoom: f32,
    zoom_mode: ZoomMode,
    page_view: i32,
    page_cols: u32,
    folds: Vec<usize>,
    reveal: bool,
    goto_page: Option<usize>,
}

impl Pane {
    /// Neue Ansicht mit dem Stand der aktuellen.
    fn from(w: &Writer) -> Pane {
        Pane {
            cur: w.cur,
            anchor: w.anchor,
            origin: w.origin,
            cells: None,
            frame: None,
            frame_extra: Vec::new(),
            goal_x: None,
            pend: None,
            lay: Layout::default(),
            lay_rev: 0,
            geo: Geo::default(),
            canvas: Default::default(),
            zoom: w.view.zoom,
            zoom_mode: w.view.zoom_mode,
            page_view: w.view.page_view,
            page_cols: w.view.page_cols,
            folds: w.folds.clone(),
            reveal: false,
            goto_page: None,
        }
    }
}

/// Tauscht die aktive Ansicht mit der in `w.pane`.
pub fn swap(w: &mut Writer) {
    let Some(p) = w.pane.as_mut() else { return };
    std::mem::swap(&mut w.cur, &mut p.cur);
    std::mem::swap(&mut w.anchor, &mut p.anchor);
    std::mem::swap(&mut w.origin, &mut p.origin);
    std::mem::swap(&mut w.cells, &mut p.cells);
    std::mem::swap(&mut w.frame, &mut p.frame);
    std::mem::swap(&mut w.frame_extra, &mut p.frame_extra);
    std::mem::swap(&mut w.goal_x, &mut p.goal_x);
    std::mem::swap(&mut w.pend, &mut p.pend);
    std::mem::swap(&mut w.lay, &mut p.lay);
    std::mem::swap(&mut w.lay_rev, &mut p.lay_rev);
    std::mem::swap(&mut w.geo, &mut p.geo);
    std::mem::swap(&mut w.canvas, &mut p.canvas);
    std::mem::swap(&mut w.view.zoom, &mut p.zoom);
    std::mem::swap(&mut w.view.zoom_mode, &mut p.zoom_mode);
    std::mem::swap(&mut w.view.page_view, &mut p.page_view);
    std::mem::swap(&mut w.view.page_cols, &mut p.page_cols);
    std::mem::swap(&mut w.folds, &mut p.folds);
    std::mem::swap(&mut w.reveal, &mut p.reveal);
    std::mem::swap(&mut w.goto_page, &mut p.goto_page);
}

/// Öffnet die zweite Ansicht (Fenster ▸ Neues Fenster).
pub fn open_pane(w: &mut Writer) {
    if w.pane.is_none() {
        w.pane = Some(Box::new(Pane::from(w)));
        w.pane_flip = false;
    }
}

/// Schließt die zweite Ansicht; die aktive bleibt.
pub fn close_pane(w: &mut Writer) {
    w.pane = None;
    w.pane_flip = false;
}

/// Die beiden Hälften des Dokumentbereichs: (aktive, inaktive).
pub fn halves(full: Rect, flip: bool) -> (Rect, Rect) {
    let gap = 6.0;
    let half = ((full.width() - gap) / 2.0).max(1.0);
    let left = Rect::from_min_size(full.min, egui::vec2(half, full.height()));
    let right = Rect::from_min_size(egui::pos2(full.min.x + half + gap, full.min.y), egui::vec2(half, full.height()));
    if flip {
        (right, left)
    } else {
        (left, right)
    }
}

/// Dokumentbereich: eine Ansicht oder – mit zweiter Ansicht – zwei nebeneinander.
pub fn central(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    if w.pane.is_none() {
        canvas::show(w, ui, sh);
        return;
    }
    let flip = w.pane_flip;
    let (act, pas) = halves(ui.max_rect(), flip);
    let (s_act, s_pas) = if flip { ("w-pane-r", "w-pane-l") } else { ("w-pane-l", "w-pane-r") };
    ui.scope_builder(UiBuilder::new().id_salt(s_act).max_rect(act), |ui| {
        ui.set_clip_rect(act.intersect(ui.clip_rect()));
        canvas::show(w, ui, sh);
    });
    let focus = w.doc_focus;
    swap(w);
    ui.scope_builder(UiBuilder::new().id_salt(s_pas).max_rect(pas), |ui| {
        ui.set_clip_rect(pas.intersect(ui.clip_rect()));
        canvas::show(w, ui, sh);
    });
    let clicked = ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| pas.contains(p)));
    if !clicked {
        swap(w);
        w.doc_focus = focus;
    } else {
        // die angeklickte Ansicht wird aktiv und behält ihren Platz
        w.pane_flip = !flip;
        w.relayout();
    }
    // Trennlinie
    let p = crate::style::pal();
    let mid = if flip { pas.max.x + 3.0 } else { act.max.x + 3.0 };
    ui.painter().vline(mid, ui.max_rect().y_range(), egui::Stroke::new(1.0, crate::style::c(p.line)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haelften_teilen_den_platz() {
        let full = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(206.0, 100.0));
        let (a, p) = halves(full, false);
        assert_eq!((a.width(), p.width()), (100.0, 100.0));
        assert!(a.max.x < p.min.x && a.min.x == 10.0);
        let (a2, p2) = halves(full, true);
        assert_eq!((a2, p2), (p, a));
    }

    #[test]
    fn ansichten_tauschen_schreibmarke_und_massstab() {
        let mut w = Writer::open(super::super::demo::sample(true), None);
        w.view.zoom = 1.5;
        let start = w.cur;
        open_pane(&mut w);
        assert!(w.pane.is_some());
        let later = Pos::new(start.s, start.b, 3);
        w.set_cur(later, false);
        w.view.zoom = 0.5;
        swap(&mut w);
        // die andere Ansicht hat den alten Stand
        assert_eq!(w.cur, start);
        assert_eq!(w.view.zoom, 1.5);
        swap(&mut w);
        assert_eq!(w.cur, later);
        assert_eq!(w.view.zoom, 0.5);
        close_pane(&mut w);
        assert!(w.pane.is_none());
        // Tauschen ohne zweite Ansicht tut nichts
        swap(&mut w);
        assert_eq!(w.cur, later);
    }
}
