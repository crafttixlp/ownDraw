//! Lineale (oben, optional links): Seitenränder, Einzüge, Tabulatoren, Spaltenbreiten.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::Writer;
use crate::app::Shared;

/// Zustand der Lineale.
#[derive(Default)]
pub struct State {}

/// Lineale als Leisten oben und (wenn `w.view.ruler_v`) links.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, ui, sh);
}
