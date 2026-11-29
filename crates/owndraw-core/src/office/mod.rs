//! Altes Textmodell (OwnDraw 4.51–4.53). Wird nur noch gebraucht, um alte Textdokumente zu lesen: Die neue
//! OwnWrite liegt in [`crate::ownwrite`], die Übernahme alter Dateien in `crate::ownwrite::io::legacy`.

pub mod fields;
pub mod fonts;
pub use crate::ownwrite::lang;
pub mod layout;
pub mod model;
pub mod objects;

pub use layout::{layout, Layout};
pub use model::{Align, CStyle, Img, Kind, PageSpec, Para, Pos, Run, TextDoc, VAlign};

/// Silbentrennung für den Satz (Trennstellen als Zeichenindex).
pub(crate) fn lang_hyph(w: &str) -> Vec<usize> {
    lang::hyphenate(w)
}
