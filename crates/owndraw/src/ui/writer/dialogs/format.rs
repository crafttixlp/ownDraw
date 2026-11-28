//! Dialoge: Zeichen, Absatz, Aufzählung und Nummerierung, Formatvorlagen, Kapitel-/Zeilennummerierung, Sprache, AutoKorrektur, AutoText.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    let _ = (c, w, sh);
    None
}
