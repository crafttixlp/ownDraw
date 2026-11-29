//! Alle Dialoge der Textverarbeitung, nach Themen in Gruppen. Jede Gruppe hat `open(c, w, sh)`, das den Dialog
//! zu einem Befehl liefert (oder `None`, wenn der Befehl nicht zu ihr gehört oder gerade nicht passt).
//!
//! Ein Dialog ist ein Wert, der [`Dialog`] erfüllt: Er hält seine Eingaben (Kopie der Werte beim Öffnen), zeichnet
//! sich mit `widgets::Dlg` und schreibt bei „OK“ über `w.apply(..)`/`w.set_para(..)` usw. ins Dokument.

pub mod format;
pub mod insert;
pub mod object;
pub mod page;
pub mod table;
pub mod tools;

use super::{Cmd, Dialog, Writer};
use crate::app::Shared;

/// Dialog zu einem Befehl.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    if let Some(d) = format::open(c, w, sh) {
        return Some(d);
    }
    if let Some(d) = page::open(c, w, sh) {
        return Some(d);
    }
    if let Some(d) = table::open(c, w, sh) {
        return Some(d);
    }
    if let Some(d) = object::open(c, w, sh) {
        return Some(d);
    }
    if let Some(d) = insert::open(c, w, sh) {
        return Some(d);
    }
    tools::open(c, w, sh)
}
