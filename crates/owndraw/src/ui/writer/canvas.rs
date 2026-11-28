//! Dokumentansicht: Seiten zeichnen, Schreibmarke, Auswahl, Zeiger (Maus, Finger, Stift), Tastatur- und IME-Eingabe.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::Writer;
use crate::app::Shared;
use egui::{FontFamily, FontId};
use owndraw_core::writer::fonts::FontKey;

/// Zustand der Dokumentansicht.
#[derive(Default)]
pub struct State {
    /// Oberste sichtbare Seite (0-basiert); liest die Statusleiste und „Nächste/Vorherige Seite“.
    pub top_page: usize,
}

/// Meldet die Dokumentschriften bei egui an (einmal; wirksam ab dem nächsten Bild).
pub fn ensure_fonts(ctx: &egui::Context) {
    let want = FontFamily::Name(FontKey::default().id().into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&want)) {
        return;
    }
    for k in FontKey::all() {
        ctx.add_font(egui::epaint::text::FontInsert::new(
            &k.id(),
            egui::FontData::from_static(k.data()),
            vec![egui::epaint::text::InsertFontFamily { family: FontFamily::Name(k.id().into()), priority: egui::epaint::text::FontPriority::Highest }],
        ));
    }
}

/// egui-Schrift zu einer Dokumentschrift.
pub fn font_id(k: FontKey, size: f32) -> FontId {
    FontId::new(size.max(1.0), FontFamily::Name(k.id().into()))
}

/// Zeichnet die Dokumentansicht in den übrigen Platz und verarbeitet die Eingabe.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let _ = sh;
    let pages = w.layout().pages.len();
    ui.label(format!("{} – {pages} Seite(n)", w.name()));
}
