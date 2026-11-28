//! Symbolleisten (Standard, Formatierungen, Tabelle, Bild/Rahmen, Zeichnung, Änderungen, Formular) und Suchleiste.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::Writer;
use crate::app::Shared;

/// Zustand der Symbolleisten.
#[derive(Default)]
pub struct State {}

/// Alle sichtbaren Symbolleisten als Leisten oben.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, ui, sh);
}

/// Suchleiste unten (wenn `w.find.open`).
pub fn find_bar(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, ui, sh);
}
