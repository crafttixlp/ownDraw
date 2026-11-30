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

/// Benutzerdaten – die eine Quelle für Absender-Felder, Briefe, Visitenkarten, Serienbrief-E-Mails, Kommentare und
/// Änderungen (Extras ▸ OwnWrite-Optionen ▸ Benutzerdaten bzw. Extras ▸ Benutzerdaten).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    /// Name (leer = „Vorname Nachname“).
    pub name: String,
    pub first: String,
    pub last: String,
    /// Kürzel.
    pub initials: String,
    pub company: String,
    pub position: String,
    pub street: String,
    /// Postleitzahl (ältere Einstellungen haben sie vorn in `city`, siehe [`User::normalize`]).
    pub zip: String,
    /// Ort.
    pub city: String,
    pub country: String,
    pub phone: String,
    pub email: String,
}

/// Schlüssel der früheren eigenen Ablage der Absender-Daten (vor der Zusammenführung mit den Optionen).
const LEGACY_USER_KEY: &str = "writer_user";

impl User {
    /// Name für Kommentare, Änderungen und Absender: „Name“, sonst „Vorname Nachname“.
    pub fn full_name(&self) -> String {
        let n = self.name.trim();
        if !n.is_empty() {
            return n.to_string();
        }
        [self.first.trim(), self.last.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }
    /// „PLZ Ort“.
    pub fn place_line(&self) -> String {
        [self.zip.trim(), self.city.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }
    /// Ältere Einstellungen: „PLZ Ort“ stand zusammen in `city` – Postleitzahl abtrennen.
    pub fn normalize(&mut self) {
        if self.zip.trim().is_empty() {
            let c = self.city.trim().to_string();
            if let Some((z, rest)) = c.split_once(char::is_whitespace) {
                if z.chars().next().is_some_and(|ch| ch.is_ascii_digit()) && !rest.trim().is_empty() {
                    self.zip = z.to_string();
                    self.city = rest.trim().to_string();
                }
            }
        }
    }
    /// Mehrzeilige Adresse für den Briefkopf.
    pub fn address_lines(&self) -> Vec<String> {
        [self.full_name(), self.company.trim().to_string(), self.street.trim().to_string(), self.place_line()].into_iter().filter(|s| !s.is_empty()).collect()
    }
    /// Werte für das Absender-Feld: (Schlüssel aus `fields::SENDER_PARTS`, Wert), nur ausgefüllte.
    pub fn sender_parts(&self) -> Vec<(String, String)> {
        let name = self.full_name();
        let v: [(&str, &str); 12] = [
            ("name", &name),
            ("vorname", &self.first),
            ("nachname", &self.last),
            ("kuerzel", &self.initials),
            ("firma", &self.company),
            ("position", &self.position),
            ("strasse", &self.street),
            ("plz", &self.zip),
            ("ort", &self.city),
            ("land", &self.country),
            ("telefon", &self.phone),
            ("email", &self.email),
        ];
        v.iter().filter(|(_, x)| !x.trim().is_empty()).map(|(k, x)| (k.to_string(), x.trim().to_string())).collect()
    }
    /// Übernimmt die frühere eigene Ablage (`settings.extra["writer_user"]`, Schlüssel wie im Absender-Feld).
    fn from_legacy(v: &serde_json::Value) -> User {
        let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        User { name: g("name"), first: g("vorname"), last: g("nachname"), initials: g("kuerzel"), company: g("firma"), position: g("position"), street: g("strasse"), zip: g("plz"), city: g("ort"), country: g("land"), phone: g("telefon"), email: g("email") }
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
    /// Wortergänzung: Mindestlänge des getippten Anfangs, Anzahl Vorschläge, Annehmen mit (0 Enter, 1 Tab, 2 beides), Wörter sammeln.
    pub wc_min: u32,
    pub wc_count: u32,
    pub wc_accept: u8,
    pub wc_collect: bool,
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
    /// Gewählter Drucker (leer = Standarddrucker), beidseitig (0 Vorgabe des Druckers, 1 aus, 2 lange, 3 kurze Kante), Farbe (0 Vorgabe, 1 Farbe, 2 Graustufen).
    pub print_printer: String,
    pub print_duplex: u8,
    pub print_color: u8,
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
    /// Abgesicherter Modus: die eigentlichen Einstellungen, solange vorübergehend die Vorgaben gelten (nie gespeichert).
    #[serde(skip)]
    pub safe: Option<Box<Opts>>,
    // ---- Benutzeroberfläche: 0 Standard, 1 Registerleiste, 2 Kompakt, 3 nur Seitenleiste ----
    pub ui_mode: u8,
    /// Ausgeblendete Knöpfe: „Leiste/Befehlsname“.
    pub hidden_btns: Vec<String>,
    /// Geänderte Tastenkürzel: (Befehlsname, Kürzel; leer = Kürzel entfernt).
    pub keys: Vec<(String, String)>,
    /// Vorlage, die „Neu“ direkt öffnet (leer = Auswahl zeigen).
    pub default_template: String,
    /// Anpassung von Leisten, Menüs, Ereignissen und Makros (Extras ▸ Anpassen).
    pub custom: super::custom::Custom,
    // ---- Raster ----
    /// Objekte beim Verschieben am Raster einrasten, Rasterweite (pt), Raster anzeigen.
    pub grid_snap: bool,
    pub grid_size: f32,
    pub grid_show: bool,
    // ---- Anwendungsfarben (0 = Vorgabe) ----
    pub col_bounds: u32,
    pub col_fields: u32,
    pub col_comment: u32,
    // ---- Kompatibilität ----
    pub compat: Compat,
    // ---- Sicherheit ----
    /// Vor dem Speichern warnen, wenn aufgezeichnete Änderungen oder Kommentare enthalten sind.
    pub warn_save: bool,
    /// Beim Speichern persönliche Daten (Autornamen von Kommentaren und Änderungen, Dokumentautor) entfernen.
    pub strip_personal: bool,
    // ---- Barrierefreiheit ----
    /// Beim Speichern und Exportieren die Barrierefreiheit prüfen und Hinweise zeigen.
    pub a11y_check: bool,
    /// Bildschirmtext der Hinweise: auch Warnungen zeigen.
    pub a11y_hints: bool,
    // ---- Sprache ----
    /// Standardsprache neuer Dokumente („de-DE“; leer = Vorgabe).
    pub doc_lang: String,
    /// Gebietsschema für Zahlen und Datum: 0 Deutschland, 1 Schweiz, 2 Österreich, 3 USA.
    pub locale: u8,
}

/// Schalter der Kompatibilität (Verhalten älterer Textverarbeitungen).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compat {
    /// Absatzabstände benachbarter Absätze addieren (aus: der größere gilt).
    pub add_spacing: bool,
    /// Tabulatoren relativ zum linken Absatzeinzug messen (aus: vom Seitenrand).
    pub tabs_relative: bool,
    /// Abstand über dem ersten Absatz einer Seite behalten (aus: entfällt, außer am Dokumentanfang).
    pub top_spacing: bool,
}

impl Default for Compat {
    fn default() -> Self {
        Compat { add_spacing: true, tabs_relative: true, top_spacing: false }
    }
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            unit: 0,
            guides: true,
            direct_cursor: false,
            word_complete: false,
            wc_min: 3,
            wc_count: 1,
            wc_accept: 0,
            wc_collect: true,
            mk_spaces: true,
            mk_tabs: true,
            mk_paras: true,
            mk_breaks: true,
            fonts: vec![BaseFont::default(); 5],
            print_pages: 0,
            print_final: false,
            print_printer: String::new(),
            print_duplex: 0,
            print_color: 0,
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
            custom: Default::default(),
            grid_snap: false,
            grid_size: 14.17,
            grid_show: false,
            col_bounds: 0,
            col_fields: 0,
            col_comment: 0,
            compat: Compat::default(),
            warn_save: false,
            strip_personal: false,
            a11y_check: false,
            a11y_hints: true,
            doc_lang: String::new(),
            locale: 0,
            safe: None,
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
        o.locale = o.locale.min(3);
        o.grid_size = if o.grid_size.is_finite() { o.grid_size.clamp(2.0, 200.0) } else { 14.17 };
        if o.user == User::default() {
            if let Some(v) = sh.settings.extra.get(LEGACY_USER_KEY) {
                o.user = User::from_legacy(v);
            }
        }
        o.user.normalize();
        o
    }

    /// Vorgaben für alle Optionen; Benutzerdaten, Tastenkürzel, Anpassungen der Oberfläche und der Tipp-Zähler bleiben.
    pub fn reset(&self) -> Opts {
        Opts { user: self.user.clone(), keys: self.keys.clone(), custom: self.custom.clone(), hidden_btns: self.hidden_btns.clone(), tip_index: self.tip_index, ui_mode: self.ui_mode, ..Opts::default() }
    }

    /// Speichert die Optionen dauerhaft.
    pub fn save(&self, sh: &mut Shared) {
        // im abgesicherten Modus bleiben die eigentlichen Einstellungen unverändert gespeichert
        if let Ok(v) = serde_json::to_value(self.safe.as_deref().unwrap_or(self)) {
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
    fn zuruecksetzen_behaelt_persoenliches() {
        let mut o = Opts::default();
        o.unit = 2;
        o.grid_snap = true;
        o.compat.add_spacing = false;
        o.warn_save = true;
        o.user.name = "Anna".into();
        o.set_key("Fett", Some("F6"));
        o.custom.locked = true;
        let r = o.reset();
        assert_eq!((r.unit, r.grid_snap, r.warn_save, r.compat.add_spacing), (0, false, false, true));
        assert_eq!(r.user.name, "Anna");
        assert_eq!(r.key_of("Fett"), Some("F6"));
        assert!(r.custom.locked);
        // alte Einstellungen ohne die neuen Felder laden mit Vorgaben
        let b: Opts = serde_json::from_value(serde_json::json!({"unit": 1, "tbl_header": false})).unwrap();
        assert!(b.compat.tabs_relative && !b.grid_snap && b.grid_size > 1.0 && b.custom.bars.is_empty());
    }

    #[test]
    fn absender() {
        let u = User { name: "Anna Muster".into(), street: "Weg 1".into(), city: "12345 Ort".into(), ..Default::default() };
        assert_eq!(u.address_lines().join(", "), "Anna Muster, Weg 1, 12345 Ort");
        assert_eq!(u.address_lines().len(), 3);
    }

    #[test]
    fn benutzerdaten_eine_quelle_fuer_absenderfeld() {
        let mut u = User { first: "Eva".into(), last: "Kern".into(), city: "53111 Bonn".into(), email: "e@x.de".into(), ..Default::default() };
        assert_eq!(u.full_name(), "Eva Kern");
        u.normalize();
        assert_eq!((u.zip.as_str(), u.city.as_str()), ("53111", "Bonn"));
        assert_eq!(u.place_line(), "53111 Bonn");
        let p = u.sender_parts();
        let get = |k: &str| p.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
        assert_eq!((get("name"), get("plz"), get("ort"), get("email"), get("firma")), (Some("Eva Kern"), Some("53111"), Some("Bonn"), Some("e@x.de"), None));
        // Ort ohne Postleitzahl bleibt, wie er ist
        let mut v = User { city: "Bad Ems".into(), ..Default::default() };
        v.normalize();
        assert_eq!((v.zip.as_str(), v.city.as_str()), ("", "Bad Ems"));
        // frühere Ablage des Absender-Felds
        let l = User::from_legacy(&serde_json::json!({ "vorname": "Max", "plz": "1010", "ort": "Wien", "x": 1 }));
        assert_eq!((l.first.as_str(), l.zip.as_str(), l.city.as_str()), ("Max", "1010", "Wien"));
    }
}
