//! Feldinhalte berechnen (Seitennummer, Datum, Querverweis, Dokumentinfo …).
//!
//! PLATZHALTER-Rümpfe: Schnittstelle steht fest (der Satz nutzt sie).

use super::layout::Cx;
use super::model::*;
use super::numbering::Numbers;

/// Umgebung für die Berechnung eines Felds.
pub struct FieldCx<'a> {
    pub doc: &'a Doc,
    pub nums: &'a Numbers,
    pub cx: &'a Cx,
    /// Position des Felds.
    pub pos: Pos,
    /// Seitennummer (Zahl) und formatierte Seitennummer der Seite, auf der das Feld steht; Seitenzahl gesamt.
    pub page: u32,
    pub page_label: &'a str,
    pub pages: u32,
    /// Formatierte Seitennummer eines Verweisziels (aus dem vorigen Satzdurchlauf; `None` = noch unbekannt).
    pub page_of: &'a dyn Fn(&RefTarget) -> Option<String>,
}

/// Angezeigter Text eines Felds.
pub fn field_text(f: &Field, fx: &FieldCx) -> String {
    match f {
        Field::PageNumber { .. } => fx.page_label.to_string(),
        Field::PageCount => fx.pages.to_string(),
        _ => "…".into(),
    }
}

/// Kurzname des Felds für „Feldnamen anzeigen“ und Dialoge („Seitennummer“, „Datum“ …).
pub fn field_name(f: &Field) -> &'static str {
    match f {
        Field::PageNumber { .. } => "Seitennummer",
        Field::PageCount => "Seitenanzahl",
        Field::Date { .. } => "Datum",
        Field::Time { .. } => "Uhrzeit",
        Field::Info(_) => "Dokumentinfo",
        Field::Stat(_) => "Statistik",
        Field::Chapter { .. } => "Kapitel",
        Field::Ref { .. } => "Querverweis",
        Field::Seq { .. } => "Nummernkreis",
        Field::SetVar { .. } => "Variable setzen",
        Field::GetVar { .. } => "Variable anzeigen",
        Field::Input { .. } => "Eingabefeld",
        Field::Placeholder { .. } => "Platzhalter",
        Field::Merge { .. } => "Seriendruckfeld",
        Field::Cite { .. } => "Literaturverweis",
        Field::Formula { .. } => "Formel",
        Field::Hidden { .. } => "Versteckter Text",
    }
}
