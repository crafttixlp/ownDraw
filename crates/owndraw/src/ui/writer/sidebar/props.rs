//! Seitenleiste „Eigenschaften“: Zeichen, Absatz, Tabelle, Bild/Rahmen – je nachdem, wo die Schreibmarke steht.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::super::Writer;
use crate::app::Shared;

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {}

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, sh);
    ui.label("Eigenschaften");
}
