//! Dialoge: Suchen und Ersetzen, Wörter zählen, Eigenschaften, Rechtschreibung, Schutz, Versionen, Änderungen, Tastenkürzel, Speichern unter, Export, Vorlagen, Serienbrief, Umschlag, Etiketten.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    let _ = (c, w, sh);
    None
}
