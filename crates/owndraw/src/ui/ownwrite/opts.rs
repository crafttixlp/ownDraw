//! Persönliche Einstellungen von OwnWrite („OwnWrite-Optionen“, angepasste Leisten und Tastenkürzel).
//! Sie liegen in `settings.extra["ownwrite_opts"]` und gelten für alle Dokumente.

use crate::app::Shared;
use serde::{Deserialize, Serialize};

const KEY: &str = "ownwrite_opts";

/// Schrift einer Grundvorlage (leerer Name = Vorgabe des Programms).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BaseFont {
    pub name: String,
    pub size: f32,
}

/// Benutzerdaten für Absender, Briefe, Visitenkarten, Kommentare und Änderungen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub name: String,
    pub company: String,
    pub street: String,
    pub city: String,
    pub phone: String,
    pub email: String,
}

impl User {
    /// Absenderzeile („Firma, Straße, PLZ Ort“).
    pub fn sender_line(&self) -> String {
        [self.name.as_str(), self.company.as_str(), self.street.as_str(), self.city.as_str()].iter().filter(|s| !s.trim().is_empty()).map(|s| s.trim()).collect::<Vec<_>>().join(", ")
    }
    /// Mehrzeilige Adresse für den Briefkopf.
    pub fn address_lines(&self) -> Vec<String> {
        [self.name.as_str(), self.company.as_str(), self.street.as_str(), self.city.as_str()].iter().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect()
    }
}

/// Namen der fünf Grundschriften in der Reihenfolge von [`Opts::fonts`] und die Absatzvorlagen, die sie betreffen.
pub const BASE_FONTS: [(&str, &[&str]); 5] = [
    ("Standard", &["Standard", "Textkörper"]),
    ("Überschrift", &["Überschrift", "Überschrift 1", "Überschrift 2", "Überschrift 3", "Überschrift 4", "Überschrift 5", "Titel", "Untertitel"]),
    ("Liste", &["Liste"]),
    ("Beschriftung", &["Beschriftung"]),
    ("Verzeichnis", &["Verzeichnis", "Verzeichnis 1", "Verzeichnis 2", "Verzeichnis 3"]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opts {
    // ---- Ansicht ----
    /// Einheit der Lineale und Maßfelder: 0 cm, 1 mm, 2 Zoll, 3 pt.
    pub unit: u8,
    /// Hilfslinien beim Verschieben von Objekten.
    pub guides: bool,
    pub direct_cursor: bool,
    pub word_complete: bool,
    // ---- Formatierungshilfen: welche Zeichen angezeigt werden ----
    pub mk_spaces: bool,
    pub mk_tabs: bool,
    pub mk_paras: bool,
    pub mk_breaks: bool,
    // ---- Grundschriften ----
    pub fonts: Vec<BaseFont>,
    // ---- Drucken: 0 alle Seiten, 1 nur ungerade, 2 nur gerade ----
    pub print_pages: u8,
    /// Änderungen als Endfassung drucken.
    pub print_final: bool,
    // ---- Tabelle ----
    pub tbl_header: bool,
    pub tbl_borders: bool,
    pub tbl_numbers: bool,
    // ---- Änderungen und Vergleichen ----
    /// 0 = Farbe je Autor, sonst feste Farbe.
    pub track_color: u32,
    pub compare_chars: bool,
    // ---- Benutzerdaten ----
    pub user: User,
    // ---- Laden und Speichern ----
    /// Standardformat beim „Speichern unter“: 0 OwnDraw, 1 ODT, 2 Word.
    pub save_fmt: u8,
    /// Sekunden bis zum automatischen Speichern nach einer Änderung (0 = sofort).
    pub autosave_secs: u32,
    // ---- Hilfe ----
    pub tip_start: bool,
    pub tip_index: u32,
    // ---- Benutzeroberfläche: 0 Standard, 1 Registerleiste, 2 Kompakt, 3 nur Seitenleiste ----
    pub ui_mode: u8,
    /// Ausgeblendete Knöpfe: „Leiste/Befehlsname“.
    pub hidden_btns: Vec<String>,
    /// Geänderte Tastenkürzel: (Befehlsname, Kürzel; leer = Kürzel entfernt).
    pub keys: Vec<(String, String)>,
    /// Vorlage, die „Neu“ direkt öffnet (leer = Auswahl zeigen).
    pub default_template: String,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            unit: 0,
            guides: true,
            direct_cursor: false,
            word_complete: false,
            mk_spaces: true,
            mk_tabs: true,
            mk_paras: true,
            mk_breaks: true,
            fonts: vec![BaseFont::default(); 5],
            print_pages: 0,
            print_final: false,
            tbl_header: true,
            tbl_borders: true,
            tbl_numbers: false,
            track_color: 0,
            compare_chars: false,
            user: User::default(),
            save_fmt: 0,
            autosave_secs: 0,
            tip_start: true,
            tip_index: 0,
            ui_mode: 0,
            hidden_btns: Vec::new(),
            keys: Vec::new(),
            default_template: String::new(),
        }
    }
}

impl Opts {
    /// Liest die gespeicherten Optionen (fehlende oder kaputte Werte = Vorgabe).
    pub fn load(sh: &Shared) -> Opts {
        let mut o: Opts = sh.settings.extra.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
        o.fonts.resize(5, BaseFont::default());
        o.unit = o.unit.min(3);
        o.ui_mode = o.ui_mode.min(3);
        o
    }

    /// Speichert die Optionen dauerhaft.
    pub fn save(&self, sh: &mut Shared) {
        if let Ok(v) = serde_json::to_value(self) {
            sh.settings.extra.insert(KEY.into(), v);
            let _ = sh.settings.save(&*sh.platform);
        }
    }

    pub fn unit_of(&self) -> super::widgets::Unit {
        super::widgets::Unit::ALL[self.unit.min(3) as usize]
    }

    /// Ist der Knopf `cmd` auf der Leiste `bar` ausgeblendet?
    pub fn hidden(&self, bar: &str, cmd: &str) -> bool {
        let k = format!("{bar}/{cmd}");
        self.hidden_btns.iter().any(|h| *h == k)
    }

    pub fn set_hidden(&mut self, bar: &str, cmd: &str, hide: bool) {
        let k = format!("{bar}/{cmd}");
        self.hidden_btns.retain(|h| *h != k);
        if hide {
            self.hidden_btns.push(k);
        }
    }

    /// Eigenes Kürzel eines Befehls: `Some("")` = entfernt, `None` = Vorgabe.
    pub fn key_of(&self, cmd: &str) -> Option<&str> {
        self.keys.iter().find(|(n, _)| n == cmd).map(|(_, k)| k.as_str())
    }

    pub fn set_key(&mut self, cmd: &str, keys: Option<&str>) {
        self.keys.retain(|(n, _)| n != cmd);
        if let Some(k) = keys {
            self.keys.push((cmd.to_string(), k.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vorgaben_und_runde() {
        let mut o = Opts::default();
        assert_eq!(o.fonts.len(), 5);
        o.set_hidden("std", "Drucken", true);
        o.set_hidden("std", "Drucken", true);
        assert_eq!(o.hidden_btns.len(), 1);
        assert!(o.hidden("std", "Drucken") && !o.hidden("fmt", "Drucken"));
        o.set_hidden("std", "Drucken", false);
        assert!(o.hidden_btns.is_empty());
        o.set_key("Fett", Some("Strg+Alt+B"));
        o.set_key("Fett", Some("F6"));
        assert_eq!(o.key_of("Fett"), Some("F6"));
        o.set_key("Fett", None);
        assert_eq!(o.key_of("Fett"), None);
        let j = serde_json::to_value(&o).unwrap();
        let back: Opts = serde_json::from_value(j).unwrap();
        assert_eq!(back, o);
        // unbekannte/fehlende Felder
        let b: Opts = serde_json::from_value(serde_json::json!({"unit": 2})).unwrap();
        assert_eq!(b.unit, 2);
        assert!(b.tip_start);
    }

    #[test]
    fn absender() {
        let u = User { name: "Anna Muster".into(), street: "Weg 1".into(), city: "12345 Ort".into(), ..Default::default() };
        assert_eq!(u.sender_line(), "Anna Muster, Weg 1, 12345 Ort");
        assert_eq!(u.address_lines().len(), 3);
    }
}
