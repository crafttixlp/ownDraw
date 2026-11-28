//! Tabellen: einfügen, Zeilen/Spalten, verbinden/teilen, Breiten, Sortieren, Text↔Tabelle, Tabellenvorlagen, Formeln.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::model::{Doc, Pos};

/// Ergebnis einer Formel („=sum(<A1:B2>)“, „=<C3>*1,19“) als Text; `pos` = Position des Formelfelds (legt die
/// Tabelle für Zellbezüge fest). Fehler als „** Ausdruck fehlerhaft **“.
pub fn formula_text(doc: &Doc, pos: Pos, expr: &str) -> String {
    let _ = (doc, pos, expr);
    String::new()
}
