//! Dokumentstatistik (Wörter, Zeichen, Absätze …) für Dokument und Auswahl.
//!
//! PLATZHALTER – wird ausgefüllt.

use super::model::{Doc, Pos};

/// Zählwerte eines Dokuments oder einer Auswahl.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Seiten (füllt der Aufrufer aus dem Satz).
    pub pages: usize,
    pub paras: usize,
    pub words: usize,
    /// Zeichen mit / ohne Leerzeichen.
    pub chars: usize,
    pub chars_no_spaces: usize,
    pub tables: usize,
    pub images: usize,
    /// Andere Objekte (Formen, Diagramme, Formeln, Zeichnungen, Textrahmen).
    pub objects: usize,
    pub notes: usize,
    pub comments: usize,
}

/// Statistik des ganzen Dokuments (Haupttext samt Tabellen, Rahmen und Noten; ohne Kopf-/Fußzeilen).
pub fn doc_stats(doc: &Doc) -> Stats {
    let _ = doc;
    Stats::default()
}

/// Statistik einer Auswahl `a..b` (gleiche Story).
pub fn range_stats(doc: &Doc, a: Pos, b: Pos) -> Stats {
    let _ = (doc, a, b);
    Stats::default()
}
