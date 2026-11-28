//! Icons der Textverarbeitung, direkt mit dem egui-Zeichner gemalt.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::cmd::Icon;
use egui::{Color32, Painter, Rect};

/// Malt das Icon mittig in `rect` (quadratisch, üblich 18–24 pt) in der Farbe `col`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, col: Color32) {
    let _ = (p, rect, icon, col);
}
