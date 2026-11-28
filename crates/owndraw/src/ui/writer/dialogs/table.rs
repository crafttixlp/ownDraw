//! Dialoge: Tabelle einfügen, Zeilen/Spalten, Größe, Zellen teilen, AutoFormat, Umwandeln, Formel, Sortieren, Beschriftung, Tabelleneigenschaften.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    let _ = (c, w, sh);
    None
}
