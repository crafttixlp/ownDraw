//! Kopfzeile mit Menüleiste, Kontextmenü und Befehlssuche.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::Writer;
use crate::app::Shared;

/// Zustand der Menüleiste.
#[derive(Default)]
pub struct State {}

/// Kopfzeile (Zurück, Name, Menüs, Speicherstand) als oberste Leiste.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, ui, sh);
}

/// Inhalt des Kontextmenüs der Dokumentansicht (Rechtsklick, langes Drücken).
pub fn context(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, ui, sh);
}

/// Befehlssuche (wenn `w.palette` gesetzt ist).
pub fn palette(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    let _ = (w, ctx, sh);
}
