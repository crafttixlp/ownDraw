//! Seitenleiste „Formatvorlagen“: Absatz-, Zeichen-, Rahmen-, Seiten-, Listen- und Tabellenvorlagen: anwenden, anlegen, ändern.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::super::Writer;
use crate::app::Shared;

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {
    /// Ziel für „Vorlage bearbeiten“/„Neue Vorlage“: Die Seitenleiste setzt es, der Dialog nimmt es heraus.
    pub target: Option<(owndraw_core::writer::styleops::StyleKind, String)>,
}

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = (w, sh);
    ui.label("Formatvorlagen");
}
