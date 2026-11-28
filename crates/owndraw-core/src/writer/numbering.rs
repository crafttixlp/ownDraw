//! Zählungen im Dokument: Listennummern, Kapitelnummern, Nummernkreise (Beschriftungen), Fuß-/Endnotenzeichen.
//!
//! PLATZHALTER-Rümpfe: Schnittstelle steht fest (der Satz nutzt sie), die Zählung wird noch ausgefüllt.

use super::model::*;
use super::props::{ListLevel, NumKind};

/// Nummer/Aufzählungszeichen eines Listenabsatzes.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLabel {
    /// Fertiger Text samt Präfix/Suffix („1.“, „•“, „2.1“); leer bei „ohne Nummer“.
    pub text: String,
    /// Die geltende Ebene der Listenvorlage (Einzüge, Zeichenvorlage …).
    pub level: ListLevel,
    /// Name der Listenvorlage.
    pub style: String,
}

/// Alle Zählungen eines Dokuments, einmal je Satzlauf berechnet.
#[derive(Clone, Debug, Default)]
pub struct Numbers {}

impl Numbers {
    /// Zählt das ganze Dokument durch (Haupttext in Lesereihenfolge samt Tabellenzellen und Rahmen).
    pub fn new(doc: &Doc) -> Numbers {
        let _ = doc;
        Numbers {}
    }
    /// Listennummer des Absatzes (`None`, wenn er in keiner Liste steht).
    pub fn label(&self, s: u32, b: usize) -> Option<&ListLabel> {
        let _ = (s, b);
        None
    }
    /// Kapitelnummer einer Überschrift („2.1“), falls die Kapitelnummerierung an ist; sonst `None`.
    pub fn chapter(&self, s: u32, b: usize) -> Option<&str> {
        let _ = (s, b);
        None
    }
    /// Wert des Nummernkreis-Felds ([`Field::Seq`]) an dieser Position.
    pub fn seq(&self, pos: Pos) -> u32 {
        let _ = pos;
        1
    }
    /// Angezeigtes Zeichen einer Fuß-/Endnote („1“, „iv“, eigenes Zeichen).
    pub fn note(&self, id: u32) -> String {
        let _ = id;
        "1".into()
    }
    /// Letzte Überschrift bis Gliederungsebene `level` vor bzw. an Block `b` des Haupttexts: (Block, Nummer, Text).
    pub fn heading_before(&self, b: usize, level: u8) -> Option<(usize, String, String)> {
        let _ = (b, level);
        None
    }
}

/// Formatiert eine Zahl in der Zählweise („3“, „C“, „iii“ …); Aufzählungszeichen liefern das Zeichen.
pub fn format_num(kind: &NumKind, n: u32) -> String {
    match kind {
        NumKind::None => String::new(),
        NumKind::Bullet(c) => c.to_string(),
        _ => n.to_string(),
    }
}
