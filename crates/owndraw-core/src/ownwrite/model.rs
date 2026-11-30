//! Dokumentmodell von OwnWrite.
//!
//! Ein [`Doc`] besteht aus **Stories** (Textflüssen): Story 0 ist der Haupttext; jede Tabellenzelle, jede Kopf-/Fußzeile,
//! jede Fußnote und jeder Textrahmen hat eine eigene Story. Eine Story ist eine Folge von [`Block`]s (Absatz oder
//! Tabelle). Eine Position ([`Pos`]) nennt Story, Block und Zeichenabstand – Bearbeiten innerhalb einer Story ist
//! dadurch so einfach wie in einer flachen Absatzliste, Tabellen dürfen trotzdem beliebig verschachtelt sein.
//!
//! Regeln (Invarianten), die alle Bearbeitungsfunktionen einhalten:
//! * Jede Story hat mindestens einen Block und endet mit einem Absatz.
//! * Zwei Tabellen folgen nie direkt aufeinander (dazwischen steht ein Absatz); vor einer Tabelle am Story-Anfang
//!   darf kein Absatz stehen.
//! * Ein Absatz hat mindestens einen [`Run`] (bei leerem Absatz mit leerem Text; er trägt das Zeichenformat).
//! * Ein Run mit [`Inline`] enthält genau das Zeichen [`OBJ`].
//! * Der Cursor steht nie „auf“ einer Tabelle; `Pos { b: Tabelle, o: 0|1 }` gibt es nur als Auswahlgrenze.
//! * Blöcke liegen in `Arc`: Kopien eines Dokuments (Rückgängig) teilen unveränderte Absätze; geändert wird über
//!   [`Story::para_mut`]/[`Story::table_mut`] (`Arc::make_mut`). Der Satz erkennt unveränderte Blöcke per `Arc::ptr_eq`.

use super::props::*;
use super::style::StyleSheet;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Platzhalterzeichen für ein eingebettetes Element (Feld, Fußnote, Rahmen …).
pub const OBJ: char = '\u{FFFC}';
/// Weicher Zeilenumbruch innerhalb eines Absatzes (Umschalt+Enter).
pub const LINE_BREAK: char = '\u{2028}';
/// Story-ID des Haupttexts.
pub const BODY: u32 = 0;

fn is_zero(v: &u32) -> bool {
    *v == 0
}
fn is_zero8(v: &u8) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !*v
}

/// Position im Dokument: Story, Blockindex, Zeichenabstand im Absatz (bei Tabellen 0 = davor, 1 = dahinter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pos {
    pub s: u32,
    pub b: usize,
    pub o: usize,
}

impl Pos {
    pub fn new(s: u32, b: usize, o: usize) -> Pos {
        Pos { s, b, o }
    }
    /// Position im Haupttext.
    pub fn body(b: usize, o: usize) -> Pos {
        Pos { s: BODY, b, o }
    }
}

/// Zwei Positionen derselben Story in Lesereihenfolge.
pub fn ordered(a: Pos, b: Pos) -> (Pos, Pos) {
    if (b.b, b.o) < (a.b, a.o) {
        (b, a)
    } else {
        (a, b)
    }
}

// ---------------------------------------------------------------- Zeichen

/// Was ein Querverweis zeigt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefShow {
    /// Seitenzahl des Ziels.
    Page,
    /// Kapitelnummer bzw. Nummer („2.1“, „3“).
    Number,
    /// Text des Ziels (Überschrift, Textmarke, Beschriftungstext).
    #[default]
    Text,
    /// Kategorie und Nummer („Abbildung 3“).
    Label,
    /// Ganze Beschriftung.
    Caption,
    /// „oben“/„unten“.
    AboveBelow,
    /// Nur die eigene Nummer ohne übergeordnete Ebenen („1“ statt „2.1“).
    NumberNoContext,
    /// Nummer mit allen übergeordneten Ebenen („2.1.3“).
    NumberFull,
    /// Seitenzahl im Zahlenformat der Seitenvorlage des Ziels („iv“, „12“); [`RefShow::Page`] zeigt die einfache Zahl.
    PageStyle,
}

/// Ziel eines Querverweises.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefTarget {
    /// Absatz mit [`Para::id`] (Überschrift, nummerierter Absatz, Beschriftung).
    Para(u32),
    Bookmark(String),
    /// Fuß-/Endnote.
    Note(u32),
}

/// Dokumentstatistik-Feld.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stat {
    Pages,
    Paras,
    Words,
    Chars,
    Tables,
    Images,
}

/// Dokumentinfo-Feld.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Info {
    Title,
    Subject,
    Keywords,
    Description,
    Author,
    Created,
    Modified,
    FileName,
    /// Bearbeitungszeit (Summe), gedruckt am, Versionsnummer, Name der Dokumentvorlage.
    EditTime,
    Printed,
    Revision,
    Template,
}

/// Was das Kapitel-Feld zeigt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChapterShow {
    #[default]
    Name,
    Number,
    Both,
}

/// Feld (Feldbefehl). Der angezeigte Text wird beim Satz berechnet ([`super::fields`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    /// Seitennummer; `offset` verschiebt (z. B. +1 für „nächste Seite“).
    PageNumber { offset: i32 },
    /// Gesamtzahl der Seiten.
    PageCount,
    /// Datum: `fixed` = festgehaltener Wert (ISO „JJJJ-MM-TT“), sonst heute; `fmt` z. B. „TT.MM.JJJJ“.
    Date { fixed: Option<String>, fmt: String },
    /// Uhrzeit: `fixed` „HH:MM:SS“, `fmt` z. B. „HH:MM“.
    Time { fixed: Option<String>, fmt: String },
    Info(Info),
    Stat(Stat),
    /// Kapitel (nächste Überschrift davor bis Ebene `level`).
    Chapter { level: u8, show: ChapterShow },
    /// Querverweis.
    Ref { target: RefTarget, show: RefShow },
    /// Nummernkreis (Beschriftungen): Kategorie „Abbildung“, „Tabelle“, „Text“, „Zeichnung“ …
    Seq { cat: String },
    /// Benutzerfeld: Variable setzen (unsichtbar, wenn `show` false) bzw. anzeigen; `fmt` = Zahlenformat
    /// ([`super::cond::NUM_FORMATS`], leer = Standard).
    SetVar {
        name: String,
        value: String,
        show: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        fmt: String,
    },
    GetVar {
        name: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        fmt: String,
    },
    /// Eingabefeld; `var` nicht leer = setzt diese Variable auf den eingegebenen Text.
    Input {
        hint: String,
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        var: String,
    },
    /// Platzhalter („<Hier klicken>“); ein Klick wählt ihn aus bzw. fügt Tabelle, Bild, Rahmen oder Objekt ein.
    Placeholder {
        hint: String,
        #[serde(default, skip_serializing_if = "PlaceholderKind::is_text")]
        kind: PlaceholderKind,
    },
    /// Seriendruckfeld (Spaltenname der Datenquelle).
    Merge { name: String },
    /// Literaturverweis auf [`Source::id`].
    Cite { source: u32 },
    /// Formel („=sum(<A1:B2>)“, „=3*4“), in Tabellen mit Zellbezügen; `fmt` = Zahlenformat.
    Formula {
        expr: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        fmt: String,
    },
    /// Versteckter Text: zeigt `text`, wenn `hidden` false. Ist `cond` gesetzt, entscheidet die Bedingung
    /// ([`super::cond`]): erfüllt = verborgen.
    Hidden {
        text: String,
        hidden: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        cond: String,
    },
    /// Bedingter Text: `then`, wenn die Bedingung erfüllt ist, sonst `other`.
    Cond { cond: String, then: String, other: String },
    /// Versteckter Absatz: der ganze Absatz entfällt, wenn die Bedingung erfüllt ist (leer = immer);
    /// Ansicht ▸ „Ausgeblendete Absätze“ zeigt ihn trotzdem.
    HiddenPara { cond: String },
    /// Eingabeliste: Auswahl aus `items` (Klick im Blatt öffnet die Auswahl).
    DropDown { name: String, items: Vec<String>, value: String },
    /// Kombinierte Zeichen: bis zu 6 Zeichen zweizeilig in der Breite eines Zeichens.
    Combined { text: String },
    /// Benutzerdefinierte Dokumenteigenschaft ([`Meta::custom`]).
    CustomInfo { name: String },
    /// Absender aus den Benutzerdaten der App: `part` = „name“, „vorname“, „nachname“, „firma“, „strasse“, „plz“,
    /// „ort“, „land“, „telefon“, „email“, „position“, „kuerzel“.
    Sender { part: String },
    /// Benutzerfeld ([`Doc::user_fields`]).
    User { name: String },
    /// Seitenvariable setzen (unsichtbar): ab hier zählt die Seitenvariable mit Versatz `offset`; `on` false = aus.
    PageVarSet { on: bool, offset: i32 },
    /// Seitenvariable anzeigen: Seiten seit dem letzten „Seitenvariable setzen“ plus dessen Versatz.
    PageVarGet,
    /// Seriendruck: Nummer des aktuellen Datensatzes.
    RecordNumber,
    /// Seriendruck: ab hier den nächsten Datensatz verwenden (wenn die Bedingung leer oder erfüllt ist).
    NextRecord { cond: String },
    /// Seriendruck: ab hier Datensatz `num` (ab 1) verwenden, wenn die Bedingung leer oder erfüllt ist.
    AnyRecord { cond: String, num: u32 },
    /// Name der Datenquelle des Seriendrucks.
    DbName,
    /// Makro ausführen: zeigt `text` (leer = Makroname); Doppelklick (bzw. Strg+Klick, im Lesemodus Klick) führt die
    /// Befehlsfolge aus. `cmds` ist eine Kopie der Befehlsnamen, damit das Dokument das Makro mitnimmt.
    Macro {
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cmds: Vec<String>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
}

/// Art eines Platzhalters: was ein Klick darauf einfügt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceholderKind {
    #[default]
    Text,
    Table,
    Image,
    Frame,
    Object,
}

impl PlaceholderKind {
    pub const ALL: [PlaceholderKind; 5] = [PlaceholderKind::Text, PlaceholderKind::Table, PlaceholderKind::Image, PlaceholderKind::Frame, PlaceholderKind::Object];
    pub fn is_text(&self) -> bool {
        *self == PlaceholderKind::Text
    }
    pub fn label(self) -> &'static str {
        match self {
            PlaceholderKind::Text => "Text",
            PlaceholderKind::Table => "Tabelle",
            PlaceholderKind::Image => "Bild",
            PlaceholderKind::Frame => "Rahmen",
            PlaceholderKind::Object => "Objekt",
        }
    }
}

/// Art eines Formular-Steuerelements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlKind {
    #[default]
    Text,
    Check,
    Radio,
    List,
    Combo,
    Button,
    Label,
    Date,
    Number,
    /// Zeitfeld (Uhrzeit).
    Time,
    /// Währungsfeld.
    Currency,
    /// Formatiertes Feld (Zahlenformat nach Formatcode).
    Formatted,
    /// Musterfeld (Eingabemaske).
    Pattern,
    /// Gruppierungsrahmen mit Titel.
    Group,
    /// Drehfeld (Zahl mit Auf-/Ab-Pfeilen).
    Spin,
    /// Bildlaufleiste (Schieberegler).
    Scroll,
    /// Grafische Schaltfläche (Schaltfläche mit Bild).
    ImageButton,
    /// Bild-Steuerelement.
    Image,
    /// Dateiauswahl.
    File,
    /// Rich-Text-Inhaltssteuerelement (mehrzeilig).
    Rich,
    /// Tabellen-Steuerelement: Raster aus Spalten ([`Control::items`] = Spaltentitel), Zeilen als Tabulator-Text in `value`.
    Table,
    /// Navigationsleiste für die Datensätze der Datenquelle (erster, vorheriger, nächster, letzter Datensatz).
    NavBar,
}

impl ControlKind {
    /// Alle Arten mit deutscher Bezeichnung.
    pub const ALLE: [(ControlKind, &'static str); 22] = [
        (ControlKind::Text, "Textfeld"),
        (ControlKind::Check, "Markierfeld"),
        (ControlKind::Radio, "Optionsfeld"),
        (ControlKind::List, "Listenfeld"),
        (ControlKind::Combo, "Kombinationsfeld"),
        (ControlKind::Button, "Schaltfläche"),
        (ControlKind::Label, "Beschriftungsfeld"),
        (ControlKind::Date, "Datumsfeld"),
        (ControlKind::Number, "Numerisches Feld"),
        (ControlKind::Time, "Zeitfeld"),
        (ControlKind::Currency, "Währungsfeld"),
        (ControlKind::Formatted, "Formatiertes Feld"),
        (ControlKind::Pattern, "Musterfeld"),
        (ControlKind::Group, "Gruppierungsrahmen"),
        (ControlKind::Spin, "Drehfeld"),
        (ControlKind::Scroll, "Bildlaufleiste"),
        (ControlKind::ImageButton, "Grafische Schaltfläche"),
        (ControlKind::Image, "Bild-Steuerelement"),
        (ControlKind::File, "Dateiauswahl"),
        (ControlKind::Rich, "Rich-Text-Inhaltssteuerelement"),
        (ControlKind::Table, "Tabellen-Steuerelement"),
        (ControlKind::NavBar, "Navigationsleiste"),
    ];

    /// Bezeichnung der Art.
    pub fn name(self) -> &'static str {
        ControlKind::ALLE.iter().find(|(k, _)| *k == self).map(|(_, n)| *n).unwrap_or("Steuerelement")
    }

    /// Nimmt der Benutzer Text/Zahlen in einem Eingabefeld auf (Klick öffnet die Eingabe)?
    pub fn is_input(self) -> bool {
        matches!(self, ControlKind::Text | ControlKind::Number | ControlKind::Time | ControlKind::Currency | ControlKind::Formatted | ControlKind::Pattern | ControlKind::Rich | ControlKind::Date | ControlKind::Combo)
    }
}

/// Aktion einer Schaltfläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BtnAction {
    #[default]
    None,
    /// Hyperlink (`Control::target`) öffnen.
    Link,
    /// Dokument drucken.
    Print,
    /// Als PDF exportieren.
    Pdf,
    /// Formular zurücksetzen.
    Reset,
    /// Formular absenden (siehe [`FormSettings`]).
    Submit,
}

/// Formular-Eigenschaften des Dokuments.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormSettings {
    pub name: String,
    /// Ziel-URL zum Absenden (leer = keine).
    pub url: String,
    /// E-Mail-Adresse zum Absenden (leer = keine).
    pub mail: String,
    /// Datenformat beim Exportieren/Absenden: 0 CSV, 1 JSON.
    pub fmt: u8,
    /// Dokument im Entwurfsmodus öffnen (Steuerelemente auswählen statt ausfüllen).
    pub open_design: bool,
    /// Beim Öffnen springt die Schreibmarke automatisch zum ersten Steuerelement (Aktivierungsreihenfolge).
    pub auto_focus: bool,
}

/// Formular-Steuerelement im Text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    pub kind: ControlKind,
    pub name: String,
    pub label: String,
    /// Wert: Text, „1“/„0“ bei Kästchen, gewählter Eintrag bei Listen.
    pub value: String,
    pub items: Vec<String>,
    /// Gruppe (Optionsfelder).
    pub group: String,
    /// Breite in pt (0 = automatisch).
    pub w: f32,
    /// Höhe in pt (0 = Zeilenhöhe; sinnvoll bei Gruppierungsrahmen, Bild, Rich-Text).
    pub h: f32,
    /// Pflichtfeld: muss ausgefüllt werden.
    pub required: bool,
    /// Hilfetext (Tooltip).
    pub help: String,
    /// Schreibgeschützt: nicht ausfüllbar.
    pub readonly: bool,
    /// Nicht drucken (und nicht in PDF/Papier zeigen).
    pub noprint: bool,
    /// Schrift (leer = Textschrift der Umgebung), Größe in pt (0 = wie Text), Farbe (0 = automatisch).
    pub font: String,
    pub size: f32,
    pub color: u32,
    /// Position in der Aktivierungsreihenfolge (0 = nach Textreihenfolge).
    pub tab: u32,
    /// Aktion der Schaltfläche.
    pub action: BtnAction,
    /// Ziel der Aktion (URL).
    pub target: String,
    /// Formatcode (Zahlenformat bei Zeit-/Währungs-/Formatiertem Feld, Maske beim Musterfeld: `9` Ziffer, `A` Buchstabe,
    /// `*` beliebig, alles andere fester Text).
    pub fmt: String,
    /// Grenzen und Schrittweite (Drehfeld, Bildlaufleiste, Zahlenfeld; `min == max` = unbegrenzt).
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Bild (Schlüssel in den Bildern der Datei) für Bild-Steuerelement und grafische Schaltfläche.
    pub img: String,
    /// Vorgabewert (für „Formular zurücksetzen“).
    pub init: String,
    /// Rich-Text-Inhaltssteuerelement: formatierter Inhalt mit Marken (siehe `richtext`); `value` hält den Text ohne Marken.
    pub rich: String,
    /// XML-Formular: Kennung der Bindung ([`super::xforms::XBind::id`], wahlweise „Modell/Bindung“); der Wert wird in
    /// die Instanz geschrieben.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bind: String,
    /// Altes Formularfeld (Word-Formularfeld: FORMTEXT, FORMCHECKBOX, FORMDROPDOWN) statt Inhaltssteuerelement.
    #[serde(skip_serializing_if = "is_false")]
    pub legacy: bool,
    /// Tabellen-Steuerelement an eine Datenquelle gebunden: Spalten = Felder, Zeilen = Datensätze.
    #[serde(skip_serializing_if = "is_false")]
    pub db_bind: bool,
    /// Name der gebundenen Datenquelle (leer = aktive Datenquelle).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bind_src: String,
}

/// Eingebettetes Element; steht im Text als ein Zeichen [`OBJ`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Inline {
    Field(Field),
    /// Fuß-/Endnotenzeichen → [`Doc::notes`].
    Note(u32),
    /// Verankerter Rahmen (Bild, Textrahmen, Form …) → [`Doc::frames`].
    Frame(u32),
    /// Textmarke (Beginn); unsichtbar. Bereichsmarken enden mit [`Inline::BookmarkEnd`].
    Bookmark(String),
    BookmarkEnd(String),
    /// Verzeichniseintrag (unsichtbar): `index` = „“ (Stichwort), „toc“ oder Name eines Benutzerverzeichnisses.
    /// `key2` = zweiter Schlüssel, `main` = Haupteintrag (Seitenzahl fett) – beides nur im Stichwortverzeichnis.
    IndexMark {
        entry: String,
        key: String,
        index: String,
        level: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        key2: String,
        #[serde(default, skip_serializing_if = "is_false")]
        main: bool,
    },
    /// Kommentar ohne markierten Bereich → [`Doc::comments`].
    Comment(u32),
    Control(Control),
}

impl Inline {
    /// Ohne Breite und nur bei „Formatierungszeichen“ sichtbar.
    pub fn invisible(&self) -> bool {
        matches!(self, Inline::Bookmark(_) | Inline::BookmarkEnd(_) | Inline::IndexMark { .. } | Inline::Comment(_))
            || matches!(self, Inline::Field(Field::SetVar { show: false, .. } | Field::HiddenPara { .. } | Field::NextRecord { .. } | Field::AnyRecord { .. }))
    }
}

/// Zeichenattribute eines Textstücks: direkte Formatierung, Zeichenvorlage, Link, Kommentar, Änderung, Element.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attr {
    /// Direkte Formatierung.
    #[serde(skip_serializing_if = "CharProps::is_empty")]
    pub p: CharProps,
    /// Zeichenvorlage (leer = keine).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cs: String,
    /// Hyperlink-Ziel (leer = keiner): URL, „#Textmarke“ oder „#|Überschrift“.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// Zielrahmen des Hyperlinks („_blank“ = neues Fenster, „_self“ = dasselbe; leer = Standard).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link_target: String,
    /// Kommentar-ID des markierten Bereichs (0 = keiner).
    #[serde(skip_serializing_if = "is_zero")]
    pub cmt: u32,
    /// Änderungen nachverfolgen: eingefügt/gelöscht in [`Rev::id`] (0 = nein).
    #[serde(skip_serializing_if = "is_zero")]
    pub ins: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub del: u32,
    /// Attributänderung in [`Rev::id`] (0 = nein).
    #[serde(skip_serializing_if = "is_zero")]
    pub fmt: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inl: Option<Inline>,
}

impl Attr {
    /// Attribute für neu getippten Text an dieser Stelle (ohne Element).
    pub fn for_typing(&self) -> Attr {
        let mut a = Attr { inl: None, ..self.clone() };
        // „Leeren“ gehört nur zum Zeilenumbruch selbst
        a.p.break_clear = None;
        a
    }
}

/// Textstück mit einheitlichen Attributen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub t: String,
    #[serde(default, skip_serializing_if = "attr_empty")]
    pub a: Attr,
}

fn attr_empty(a: &Attr) -> bool {
    *a == Attr::default()
}

impl Run {
    pub fn new(t: &str, a: Attr) -> Run {
        Run { t: t.to_string(), a }
    }
    pub fn plain(t: &str) -> Run {
        Run { t: t.to_string(), a: Attr::default() }
    }
    pub fn inline(i: Inline, mut a: Attr) -> Run {
        a.inl = Some(i);
        Run { t: OBJ.to_string(), a }
    }
    pub fn len(&self) -> usize {
        self.t.chars().count()
    }
    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
}

// ---------------------------------------------------------------- Absatz

/// Absatz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Para {
    /// Absatzvorlage (Name in [`StyleSheet::para`]).
    pub style: String,
    /// Direkte Absatzformatierung.
    #[serde(skip_serializing_if = "ParaProps::is_empty")]
    pub p: ParaProps,
    pub runs: Vec<Run>,
    /// Listenebene 0..=9 (nur wirksam, wenn eine Listenvorlage gilt).
    #[serde(skip_serializing_if = "is_zero8")]
    pub level: u8,
    /// Nummerierung hier neu beginnen mit diesem Wert (0 = fortlaufend).
    #[serde(skip_serializing_if = "is_zero")]
    pub restart: u32,
    /// Listeneintrag ohne Nummer.
    #[serde(skip_serializing_if = "is_false")]
    pub no_num: bool,
    /// Bereich (ID in [`Doc::sections`]; 0 = keiner). Aufeinanderfolgende Blöcke mit gleicher ID bilden den Bereich.
    #[serde(skip_serializing_if = "is_zero")]
    pub sec: u32,
    /// Kennung für Querverweise (0 = keine).
    #[serde(skip_serializing_if = "is_zero")]
    pub id: u32,
    /// Listeninstanz (0 = die Liste ist der zusammenhängende Lauf gleicher Listenvorlage). Absätze mit gleicher
    /// Nummer ≠ 0 und gleicher Vorlage zählen gemeinsam weiter, auch wenn andere Absätze dazwischen stehen.
    #[serde(skip_serializing_if = "is_zero")]
    pub list_id: u32,
}

impl Default for Para {
    fn default() -> Self {
        Para { style: "Standard".into(), p: ParaProps::default(), runs: vec![Run::default()], level: 0, restart: 0, no_num: false, sec: 0, id: 0, list_id: 0 }
    }
}

impl Para {
    pub fn new(style: &str) -> Para {
        Para { style: style.to_string(), ..Para::default() }
    }
    pub fn with_text(style: &str, text: &str) -> Para {
        Para { style: style.to_string(), runs: vec![Run::plain(text)], ..Para::default() }
    }
    /// Länge in Zeichen.
    pub fn len(&self) -> usize {
        self.runs.iter().map(Run::len).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(Run::is_empty)
    }
    /// Reiner Text (eingebettete Elemente als [`OBJ`]).
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.t.as_str()).collect()
    }
    /// Zeichen mit Index ihres Runs.
    pub fn chars(&self) -> Vec<(char, usize)> {
        let mut v = Vec::with_capacity(self.len());
        for (i, r) in self.runs.iter().enumerate() {
            v.extend(r.t.chars().map(|c| (c, i)));
        }
        v
    }
    /// Run und Zeichenabstand darin für Abstand `o` (am Ende eines Runs: dieser Run).
    pub fn run_at(&self, o: usize) -> (usize, usize) {
        let mut rest = o;
        for (i, r) in self.runs.iter().enumerate() {
            let n = r.len();
            if rest < n || (rest == n && i + 1 == self.runs.len()) {
                return (i, rest);
            }
            if rest == n && n > 0 {
                return (i, rest);
            }
            rest -= n;
        }
        (self.runs.len().saturating_sub(1), self.runs.last().map(Run::len).unwrap_or(0))
    }
    /// Attribute des Zeichens **vor** `o` (zum Weitertippen); am Absatzanfang die des ersten Zeichens.
    pub fn attr_at(&self, o: usize) -> Attr {
        if o == 0 {
            return self.runs.first().map(|r| r.a.for_typing()).unwrap_or_default();
        }
        let mut rest = o;
        for r in &self.runs {
            let n = r.len();
            if rest <= n && n > 0 {
                return r.a.for_typing();
            }
            rest = rest.saturating_sub(n);
        }
        self.runs.last().map(|r| r.a.for_typing()).unwrap_or_default()
    }
    /// Attribute des Zeichens **an** `o` (einschließlich Element), falls vorhanden.
    pub fn attr_of(&self, o: usize) -> Option<&Attr> {
        let mut rest = o;
        for r in &self.runs {
            let n = r.len();
            if rest < n {
                return Some(&r.a);
            }
            rest -= n;
        }
        None
    }
    /// Eingebettetes Element an `o`.
    pub fn inline_at(&self, o: usize) -> Option<&Inline> {
        self.attr_of(o).and_then(|a| a.inl.as_ref())
    }
    /// Teilt Runs so, dass bei `o` eine Run-Grenze liegt; liefert den Index des Runs, der bei `o` beginnt.
    pub fn split_run(&mut self, o: usize) -> usize {
        let mut rest = o;
        for i in 0..self.runs.len() {
            let n = self.runs[i].len();
            if rest == 0 {
                return i;
            }
            if rest < n {
                let byte = self.runs[i].t.char_indices().nth(rest).map(|(b, _)| b).unwrap_or(self.runs[i].t.len());
                let tail = self.runs[i].t.split_off(byte);
                let a = self.runs[i].a.clone();
                self.runs.insert(i + 1, Run { t: tail, a });
                return i + 1;
            }
            rest -= n;
        }
        self.runs.len()
    }
    /// Fügt Text mit Attributen ein.
    pub fn insert(&mut self, o: usize, s: &str, a: &Attr) {
        if s.is_empty() {
            return;
        }
        let i = self.split_run(o.min(self.len()));
        self.runs.insert(i, Run { t: s.to_string(), a: a.clone() });
        self.normalize();
    }
    /// Fügt ein eingebettetes Element ein.
    pub fn insert_inline(&mut self, o: usize, inl: Inline, a: &Attr) {
        let i = self.split_run(o.min(self.len()));
        self.runs.insert(i, Run::inline(inl, a.for_typing()));
        self.normalize();
    }
    /// Löscht die Zeichen `a..b`.
    pub fn delete(&mut self, a: usize, b: usize) {
        if b <= a {
            return;
        }
        let keep = self.attr_at(a.max(1).min(self.len()));
        let i = self.split_run(a);
        let j = self.split_run(b.min(self.len()));
        self.runs.drain(i..j);
        if self.runs.is_empty() {
            self.runs.push(Run { t: String::new(), a: keep });
        }
        self.normalize();
    }
    /// Kopie des Ausschnitts `a..b` (gleiche Absatzformatierung).
    pub fn slice(&self, a: usize, b: usize) -> Para {
        let mut p = self.clone();
        let n = p.len();
        p.delete(b.min(n), n);
        p.delete(0, a.min(b));
        p
    }
    /// Trennt bei `o`; der Rest wird zurückgegeben (gleiche Vorlage und Formatierung).
    pub fn split_off(&mut self, o: usize) -> Para {
        let a = self.attr_at(o);
        let i = self.split_run(o.min(self.len()));
        let mut tail: Vec<Run> = self.runs.drain(i..).collect();
        if tail.is_empty() {
            tail.push(Run { t: String::new(), a: a.clone() });
        }
        if self.runs.is_empty() {
            self.runs.push(Run { t: String::new(), a });
        }
        let mut rest = Para { runs: tail, id: 0, restart: 0, ..self.clone() };
        rest.normalize();
        self.normalize();
        rest
    }
    /// Hängt die Runs von `other` an.
    pub fn append(&mut self, other: &Para) {
        self.runs.extend(other.runs.iter().cloned());
        self.normalize();
    }
    /// Ändert die Attribute der Zeichen `a..b`.
    pub fn restyle(&mut self, a: usize, b: usize, f: &mut dyn FnMut(&mut Attr)) {
        if b <= a {
            return;
        }
        let i = self.split_run(a);
        let j = self.split_run(b.min(self.len()));
        for r in &mut self.runs[i..j] {
            f(&mut r.a);
        }
        self.normalize();
    }
    /// Verschmilzt gleich formatierte Nachbarn, entfernt leere Runs (einer bleibt immer).
    pub fn normalize(&mut self) {
        if self.runs.len() > 1 {
            let keep = self.runs.iter().position(|r| !r.is_empty());
            match keep {
                None => self.runs.truncate(1),
                Some(_) => self.runs.retain(|r| !r.is_empty()),
            }
        }
        let mut i = 0;
        while i + 1 < self.runs.len() {
            if self.runs[i].a.inl.is_none() && self.runs[i + 1].a.inl.is_none() && self.runs[i].a == self.runs[i + 1].a {
                let t = std::mem::take(&mut self.runs[i + 1].t);
                self.runs[i].t.push_str(&t);
                self.runs.remove(i + 1);
            } else {
                i += 1;
            }
        }
        if self.runs.is_empty() {
            self.runs.push(Run::default());
        }
    }
    /// Alle eingebetteten Elemente mit ihrem Zeichenabstand.
    pub fn inlines(&self) -> Vec<(usize, &Inline)> {
        let mut v = Vec::new();
        let mut o = 0;
        for r in &self.runs {
            if let Some(i) = &r.a.inl {
                v.push((o, i));
            }
            o += r.len();
        }
        v
    }
}

// ---------------------------------------------------------------- Tabelle

/// Tabellenzelle; der Inhalt ist eine eigene Story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    /// Story mit dem Zellinhalt.
    pub story: u32,
    /// Spalten-/Zeilenspanne (verbundene Zellen); 1 = normal.
    pub cs: u16,
    pub rs: u16,
    /// Von einer verbundenen Zelle überdeckt (hat trotzdem eine leere Story).
    #[serde(skip_serializing_if = "is_false")]
    pub covered: bool,
    pub p: CellProps,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { story: 0, cs: 1, rs: 1, covered: false, p: CellProps::default() }
    }
}

/// Tabellenzeile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub h: RowHeight,
    pub cells: Vec<Cell>,
    /// Zeile darf nicht über Seiten umbrechen.
    #[serde(skip_serializing_if = "is_false")]
    pub no_split: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub bg: u32,
}

/// Tabelle: rechteckiges Raster; jede Zeile hat genau `cols.len()` Zellen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub p: TableProps,
    /// Spaltenbreiten in pt.
    pub cols: Vec<f32>,
    pub rows: Vec<Row>,
    /// Bereich (siehe [`Para::sec`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub sec: u32,
    /// Kennung für Querverweise/Beschriftung (0 = keine).
    #[serde(skip_serializing_if = "is_zero")]
    pub id: u32,
}

impl Table {
    pub fn ncols(&self) -> usize {
        self.cols.len()
    }
    pub fn nrows(&self) -> usize {
        self.rows.len()
    }
    pub fn width(&self) -> f32 {
        self.cols.iter().sum()
    }
    pub fn cell(&self, r: usize, c: usize) -> Option<&Cell> {
        self.rows.get(r)?.cells.get(c)
    }
    pub fn cell_mut(&mut self, r: usize, c: usize) -> Option<&mut Cell> {
        self.rows.get_mut(r)?.cells.get_mut(c)
    }
    /// Zeile und Spalte der Zelle mit dieser Story.
    pub fn find_story(&self, story: u32) -> Option<(usize, usize)> {
        for (r, row) in self.rows.iter().enumerate() {
            if let Some(c) = row.cells.iter().position(|x| x.story == story) {
                return Some((r, c));
            }
        }
        None
    }
    /// Ursprungszelle (links oben) der Zelle `(r, c)`, falls diese überdeckt ist.
    pub fn origin(&self, r: usize, c: usize) -> (usize, usize) {
        if !self.cell(r, c).is_some_and(|x| x.covered) {
            return (r, c);
        }
        for rr in (0..=r).rev() {
            for cc in (0..=c).rev() {
                if let Some(x) = self.cell(rr, cc) {
                    if !x.covered && rr + x.rs as usize > r && cc + x.cs as usize > c {
                        return (rr, cc);
                    }
                }
            }
        }
        (r, c)
    }
    /// Name einer Zelle („A1“, „C12“).
    pub fn cell_name(r: usize, c: usize) -> String {
        let mut s = String::new();
        let mut n = c;
        loop {
            s.insert(0, (b'A' + (n % 26) as u8) as char);
            if n < 26 {
                break;
            }
            n = n / 26 - 1;
        }
        format!("{s}{}", r + 1)
    }
}

/// Block einer Story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Block {
    Para(Arc<Para>),
    Table(Arc<Table>),
}

impl Block {
    pub fn para(p: Para) -> Block {
        Block::Para(Arc::new(p))
    }
    pub fn table(t: Table) -> Block {
        Block::Table(Arc::new(t))
    }
    pub fn as_para(&self) -> Option<&Para> {
        match self {
            Block::Para(p) => Some(p),
            Block::Table(_) => None,
        }
    }
    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Block::Table(t) => Some(t),
            Block::Para(_) => None,
        }
    }
    pub fn is_table(&self) -> bool {
        matches!(self, Block::Table(_))
    }
    /// Länge als Auswahlgrenze: Zeichenzahl bzw. 1 bei Tabellen.
    pub fn len(&self) -> usize {
        match self {
            Block::Para(p) => p.len(),
            Block::Table(_) => 1,
        }
    }
    pub fn sec(&self) -> u32 {
        match self {
            Block::Para(p) => p.sec,
            Block::Table(t) => t.sec,
        }
    }
}

/// Textfluss: Folge von Blöcken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub blocks: Vec<Block>,
}

impl Default for Story {
    fn default() -> Self {
        Story { blocks: vec![Block::para(Para::default())] }
    }
}

impl Story {
    pub fn with_style(style: &str) -> Story {
        Story { blocks: vec![Block::para(Para::new(style))] }
    }
    pub fn from_paras(paras: Vec<Para>) -> Story {
        let mut s = Story { blocks: paras.into_iter().map(Block::para).collect() };
        s.fix();
        s
    }
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
    pub fn para(&self, b: usize) -> Option<&Para> {
        self.blocks.get(b).and_then(Block::as_para)
    }
    pub fn table(&self, b: usize) -> Option<&Table> {
        self.blocks.get(b).and_then(Block::as_table)
    }
    /// Absatz zum Ändern (kopiert ihn, falls er noch mit einem Rückgängig-Stand geteilt wird).
    pub fn para_mut(&mut self, b: usize) -> Option<&mut Para> {
        match self.blocks.get_mut(b) {
            Some(Block::Para(p)) => Some(Arc::make_mut(p)),
            _ => None,
        }
    }
    pub fn table_mut(&mut self, b: usize) -> Option<&mut Table> {
        match self.blocks.get_mut(b) {
            Some(Block::Table(t)) => Some(Arc::make_mut(t)),
            _ => None,
        }
    }
    /// Letzte Position der Story.
    pub fn end(&self) -> (usize, usize) {
        let b = self.blocks.len().saturating_sub(1);
        (b, self.blocks.get(b).map(Block::len).unwrap_or(0))
    }
    /// Stellt die Invarianten her: nicht leer, endet mit Absatz, keine zwei Tabellen hintereinander.
    pub fn fix(&mut self) {
        let mut i = 0;
        while i + 1 < self.blocks.len() {
            if self.blocks[i].is_table() && self.blocks[i + 1].is_table() {
                let sec = self.blocks[i].sec();
                self.blocks.insert(i + 1, Block::para(Para { sec, ..Para::default() }));
            }
            i += 1;
        }
        if self.blocks.last().is_none_or(Block::is_table) {
            self.blocks.push(Block::para(Para::default()));
        }
    }
    /// Reiner Text, Absätze durch Zeilenumbruch getrennt (Tabellen ausgelassen).
    pub fn plain(&self) -> String {
        let mut s = String::new();
        for (i, p) in self.blocks.iter().filter_map(Block::as_para).enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&p.text());
        }
        s
    }
}

// ---------------------------------------------------------------- Rahmen und Objekte

/// Bild.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Image {
    /// Dateiname im Bildordner des Dokuments (`img/…`).
    pub file: String,
    /// Zuschnitt als Anteile 0..1: links, oben, rechts, unten.
    pub crop: [f32; 4],
    /// Originalgröße in pt.
    pub nat_w: f32,
    pub nat_h: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Farbkorrektur, Bildmodus und Filter (nicht zerstörend: die Bilddatei bleibt unverändert).
    #[serde(skip_serializing_if = "ImageFx::is_plain")]
    pub fx: ImageFx,
    /// Klickbare Bereiche (ImageMap).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<super::gfx::MapArea>,
    /// Verknüpfte Quelldatei (Schlüssel/Pfad; leer = eingebettet).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub src: String,
}

/// Bildmodus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageMode {
    #[default]
    Standard,
    /// Graustufen.
    Gray,
    /// Schwarzweiß (Schwellwert).
    BlackWhite,
    /// Wasserzeichen (heller, kontrastarm).
    Watermark,
}

/// Bildfilter (werden der Reihe nach angewendet).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFilter {
    Invert,
    Blur,
    Sharpen,
    /// Rauschen entfernen (Medianfilter).
    Denoise,
    Mosaic,
    Relief,
    PopArt,
    /// Altern (Sepia, Körnung).
    Aging,
    /// Holzschnitt (zweifarbig, hart).
    Woodcut,
    /// Poster (wenige Farbstufen).
    Poster,
}

impl ImageFilter {
    pub const ALL: [ImageFilter; 10] = [ImageFilter::Invert, ImageFilter::Blur, ImageFilter::Sharpen, ImageFilter::Denoise, ImageFilter::Mosaic, ImageFilter::Relief, ImageFilter::PopArt, ImageFilter::Aging, ImageFilter::Woodcut, ImageFilter::Poster];
    pub fn label(self) -> &'static str {
        match self {
            ImageFilter::Invert => "Invertieren",
            ImageFilter::Blur => "Weichzeichnen",
            ImageFilter::Sharpen => "Schärfen",
            ImageFilter::Denoise => "Rauschen entfernen",
            ImageFilter::Mosaic => "Mosaik",
            ImageFilter::Relief => "Relief",
            ImageFilter::PopArt => "Pop-Art",
            ImageFilter::Aging => "Altern",
            ImageFilter::Woodcut => "Holzschnitt",
            ImageFilter::Poster => "Poster",
        }
    }
}

/// Bildeinstellungen: Helligkeit, Kontrast, Gamma, Farbanteile, Modus, Filter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageFx {
    /// Helligkeit und Kontrast in % (−100..=100).
    pub brightness: f32,
    pub contrast: f32,
    /// Gamma (0,1..=5; 1 = unverändert).
    pub gamma: f32,
    /// Rot-, Grün-, Blauanteil in % (−100..=100).
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub mode: ImageMode,
    pub filters: Vec<ImageFilter>,
}

impl Default for ImageFx {
    fn default() -> Self {
        ImageFx { brightness: 0.0, contrast: 0.0, gamma: 1.0, red: 0.0, green: 0.0, blue: 0.0, mode: ImageMode::Standard, filters: Vec::new() }
    }
}

impl ImageFx {
    /// Keine Änderung am Bild.
    pub fn is_plain(&self) -> bool {
        *self == ImageFx::default()
    }
}

/// Form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    #[default]
    Rect,
    Round,
    Ellipse,
    Triangle,
    Diamond,
    Arrow,
    Star,
    Line,
    Callout,
    Pentagon,
    Hexagon,
    Heart,
    Cloud,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    DoubleArrow,
    Plus,
    Bracket,
    Brace,
    /// Eine der weiteren Formen aus `shapes.rs` (gespeichert als Kennung).
    Std(super::shapes::StdShape),
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 20] = [ShapeKind::Rect, ShapeKind::Round, ShapeKind::Ellipse, ShapeKind::Triangle, ShapeKind::Diamond, ShapeKind::Pentagon, ShapeKind::Hexagon, ShapeKind::Star, ShapeKind::Heart, ShapeKind::Cloud, ShapeKind::Plus, ShapeKind::Line, ShapeKind::Arrow, ShapeKind::ArrowLeft, ShapeKind::ArrowUp, ShapeKind::ArrowDown, ShapeKind::DoubleArrow, ShapeKind::Callout, ShapeKind::Bracket, ShapeKind::Brace];
    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rect => "Rechteck",
            ShapeKind::Round => "Abgerundetes Rechteck",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Triangle => "Dreieck",
            ShapeKind::Diamond => "Raute",
            ShapeKind::Arrow => "Pfeil nach rechts",
            ShapeKind::Star => "Stern",
            ShapeKind::Line => "Linie",
            ShapeKind::Callout => "Sprechblase",
            ShapeKind::Pentagon => "Fünfeck",
            ShapeKind::Hexagon => "Sechseck",
            ShapeKind::Heart => "Herz",
            ShapeKind::Cloud => "Wolke",
            ShapeKind::ArrowLeft => "Pfeil nach links",
            ShapeKind::ArrowUp => "Pfeil nach oben",
            ShapeKind::ArrowDown => "Pfeil nach unten",
            ShapeKind::DoubleArrow => "Doppelpfeil",
            ShapeKind::Plus => "Kreuz",
            ShapeKind::Bracket => "Eckige Klammer",
            ShapeKind::Brace => "Geschweifte Klammer",
            ShapeKind::Std(s) => s.def().label,
        }
    }
    /// Offener Pfad (nur Linie, keine Füllung).
    pub fn is_open(self) -> bool {
        match self {
            ShapeKind::Line | ShapeKind::Bracket | ShapeKind::Brace => true,
            ShapeKind::Std(s) => s.def().open,
            _ => false,
        }
    }
}

/// Strich einer Freihandzeichnung; Punkte (x, y abwechselnd) relativ zur Rahmengröße 0..1.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stroke {
    pub color: u32,
    /// Breite in pt.
    pub w: f32,
    pub pts: Vec<f32>,
}

/// Diagrammart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Bar,
    /// Balken (waagerecht).
    HBar,
    Line,
    Area,
    Pie,
    Scatter,
    /// Blasen: Reihenpaare (Y, Größe) über X-Werten.
    Bubble,
    /// Netz (Radar).
    Radar,
    /// Kurs: Hoch, Tief, Schluss (mit Eröffnung: Kerzen).
    Stock,
    /// Säulen mit der letzten Reihe als Linie.
    BarLine,
    /// Ring.
    Donut,
}

impl ChartKind {
    pub const ALL: [ChartKind; 11] = [ChartKind::Bar, ChartKind::HBar, ChartKind::Line, ChartKind::Area, ChartKind::Pie, ChartKind::Scatter, ChartKind::Bubble, ChartKind::Radar, ChartKind::Stock, ChartKind::BarLine, ChartKind::Donut];
    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Bar => "Säulen",
            ChartKind::HBar => "Balken",
            ChartKind::Line => "Linien",
            ChartKind::Area => "Flächen",
            ChartKind::Pie => "Kreis",
            ChartKind::Scatter => "Punkte (XY)",
            ChartKind::Bubble => "Blasen",
            ChartKind::Radar => "Netz",
            ChartKind::Stock => "Kurs (Hoch-Tief-Schluss)",
            ChartKind::BarLine => "Säule und Linie",
            ChartKind::Donut => "Ring",
        }
    }
}

/// Inhalt eines Rahmens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameKind {
    Image(Image),
    /// Textrahmen mit eigener Story.
    Text { story: u32, cols: Columns },
    /// Form mit Füllung, Linie und optionalem Text (Story; 0 = kein Text).
    Shape { shape: ShapeKind, fill: u32, stroke: u32, sw: f32, story: u32 },
    Drawing { strokes: Vec<Stroke> },
    /// Formel (Quelltext wie im Formel-Editor von OwnDraw/LaTeX-artig).
    Formula { src: String },
    /// Diagramm: erste Zeile Reihennamen, erste Spalte Beschriftungen.
    Chart { kind: ChartKind, title: String, data: Vec<Vec<String>>, legend: bool },
    /// Schriftgrafik (Fontwork): Text in Bogen/Welle.
    Fontwork { text: String, font: String, fill: u32, stroke: u32, curve: f32 },
    /// QR-Code oder Strichcode (Vektorgrafik).
    Code { kind: super::barcode::CodeKind, content: String, ecc: super::qr::Ecc, quiet: bool, fg: u32, bg: u32, text: bool },
    /// Signaturzeile. `signed`: Vermerk der verknüpften digitalen Signatur („Digital signiert von … am …“), leer = offen.
    Signature {
        name: String,
        title: String,
        email: String,
        hint: String,
        #[serde(default)]
        signed: String,
    },
    /// Freiform-/Polygon-/Kurvenpfad mit Knoten.
    Path { nodes: Vec<super::gfx::PathNode>, closed: bool, fill: u32, stroke: u32, sw: f32 },
    /// Mitgelieferte Vektor-Clipart (`Thema/Name`).
    Clip { id: String },
    /// Schwebender Rahmen (iframe): zeigt eine andere Datei bzw. Webseite. `scroll`/`border`: 0 automatisch, 1 ein,
    /// 2 aus; `space` = Abstand des Inhalts zum Rand (Breite, Höhe in pt; `None` = Standard); `preview` = zuletzt
    /// gelesener Textanfang der Datei (Vorschau im Satz).
    Floating {
        src: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        #[serde(default)]
        scroll: u8,
        #[serde(default)]
        border: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<[f32; 2]>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        preview: String,
    },
    /// Audio oder Video: Datei eingebettet (`file` = Schlüssel im Dateispeicher) oder verknüpft (`src` = Pfad/Adresse).
    Media { kind: super::media::MediaKind, file: String, src: String, name: String, mime: String, dur: f32, opts: super::media::MediaOpts },
    /// Eingebettetes Tabellendokument (Zellraster mit Formeln).
    Sheet { sheet: super::sheet::Sheet },
}

/// Form der Schriftgrafik (Fontwork). `Plain` und `Arc` folgen dem Wert „Bogen“ der Schriftgrafik.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FwShape {
    /// Bogen nach Wert „Bogen“ (0 = gerade).
    #[default]
    Plain,
    /// Bogen unten (Text folgt der Unterseite eines Kreises).
    ArcDown,
    /// Voller Kreis.
    Circle,
    Wave,
    DoubleWave,
    /// Wölbung: Mitte höher.
    Inflate,
    /// Einbuchtung: Mitte niedriger.
    Deflate,
    TriangleUp,
    TriangleDown,
    /// Wird nach rechts kleiner.
    FadeRight,
    /// Steigt nach rechts an.
    SlantUp,
}

impl FwShape {
    pub const ALL: [FwShape; 11] = [FwShape::Plain, FwShape::ArcDown, FwShape::Circle, FwShape::Wave, FwShape::DoubleWave, FwShape::Inflate, FwShape::Deflate, FwShape::TriangleUp, FwShape::TriangleDown, FwShape::FadeRight, FwShape::SlantUp];
    pub fn is_plain(&self) -> bool {
        *self == FwShape::Plain
    }
    pub fn label(self) -> &'static str {
        match self {
            FwShape::Plain => "Gerade / Bogen oben",
            FwShape::ArcDown => "Bogen unten",
            FwShape::Circle => "Kreis",
            FwShape::Wave => "Welle",
            FwShape::DoubleWave => "Doppelwelle",
            FwShape::Inflate => "Wölbung",
            FwShape::Deflate => "Einbuchtung",
            FwShape::TriangleUp => "Dreieck oben",
            FwShape::TriangleDown => "Dreieck unten",
            FwShape::FadeRight => "Abnehmend",
            FwShape::SlantUp => "Ansteigend",
        }
    }
    /// Kennung für Dateiformate.
    pub fn id(self) -> &'static str {
        match self {
            FwShape::Plain => "plain",
            FwShape::ArcDown => "arcdown",
            FwShape::Circle => "circle",
            FwShape::Wave => "wave",
            FwShape::DoubleWave => "wave2",
            FwShape::Inflate => "inflate",
            FwShape::Deflate => "deflate",
            FwShape::TriangleUp => "triup",
            FwShape::TriangleDown => "tridown",
            FwShape::FadeRight => "fade",
            FwShape::SlantUp => "slant",
        }
    }
    pub fn by_id(s: &str) -> FwShape {
        FwShape::ALL.into_iter().find(|f| f.id() == s).unwrap_or_default()
    }
}

/// Rahmen: verankertes Objekt (Bild, Textrahmen, Form, Diagramm, Formel, Zeichnung).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub name: String,
    pub kind: FrameKind,
    /// Größe in pt.
    pub w: f32,
    pub h: f32,
    /// Höhe wächst mit dem Inhalt (Textrahmen).
    pub auto_h: bool,
    /// Seitenverhältnis beim Ziehen beibehalten.
    pub keep_ratio: bool,
    pub anchor: Anchor,
    /// Seite (ab 1) bei [`Anchor::Page`].
    pub page: u32,
    pub wrap: Wrap,
    /// Im Hintergrund (hinter dem Text) – nur bei [`Wrap::Through`].
    pub behind: bool,
    pub halign: HAlign,
    pub hrel: RelTo,
    pub x: f32,
    pub valign: VAlignF,
    pub vrel: RelTo,
    pub y: f32,
    /// Abstand zum Text: links, rechts, oben, unten (pt).
    pub margin: [f32; 4],
    pub borders: Borders,
    pub bg: u32,
    /// Erweiterte Fläche: bei Formen die Füllung, sonst der Hintergrund (überschreibt `bg`/`fill` der Form).
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    /// Drehung in Grad (im Uhrzeigersinn).
    pub rot: f32,
    /// Deckkraft 0..=255.
    pub opacity: u8,
    /// Ziehpunkt der Form (0..1; `None` = Standard der Form).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adj: Option<f32>,
    /// Diagrammoptionen (Achsentitel, Skalierung, Gitternetz, Beschriftung, Legende, Farben).
    #[serde(skip_serializing_if = "super::chart::ChartOpts::is_default")]
    pub chart: super::chart::ChartOpts,
    /// Form der Schriftgrafik (nur bei [`FrameKind::Fontwork`]).
    #[serde(skip_serializing_if = "FwShape::is_plain")]
    pub fw: FwShape,
    /// Alternativtext / Titel (Barrierefreiheit).
    pub alt: String,
    pub title: String,
    pub link: String,
    /// Schutz: Inhalt, Position, Größe.
    pub protect: [bool; 3],
    /// Stapelreihenfolge (größer = weiter vorn).
    pub z: i32,
    /// Gruppe (0 = keine): Rahmen mit gleicher Nummer werden gemeinsam verschoben und in der Größe geändert.
    #[serde(skip_serializing_if = "is_zero")]
    pub group: u32,
    /// Nicht drucken (im PDF, beim Drucken und Rastern weglassen; am Bildschirm sichtbar).
    #[serde(skip_serializing_if = "is_false")]
    pub no_print: bool,
    /// Umlauf nur um den ersten Absatz (danach läuft der Text unter dem Rahmen weiter).
    #[serde(skip_serializing_if = "is_false")]
    pub wrap_first: bool,
    /// Senkrechte Ausrichtung des Inhalts (Textrahmen, Formen mit Text); `None` = Textrahmen oben, Formen mittig.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_valign: Option<VAlign>,
    /// Linienart und Pfeilenden bei Formen (Linien, Pfeile).
    #[serde(skip_serializing_if = "StrokeStyle::is_solid")]
    pub line: StrokeStyle,
    #[serde(skip_serializing_if = "Arrow::is_none")]
    pub arrow_start: Arrow,
    #[serde(skip_serializing_if = "Arrow::is_none")]
    pub arrow_end: Arrow,
    /// Verkettung: Textrahmen, in den der überlaufende Text weiterläuft (0 = keiner). Der Text der ganzen Kette
    /// steht in der Story des ersten Rahmens ([`super::frames::chain_head`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub next: u32,
    /// Senkrechter Text (von oben nach unten, Zeilen von rechts nach links) im Textrahmen.
    #[serde(skip_serializing_if = "is_false")]
    pub vertical: bool,
    /// Umlauf an der Kontur (Bild-Alpha, Formumriss oder eigenes Polygon) statt am Rechteck.
    #[serde(skip_serializing_if = "is_false")]
    pub contour: bool,
    /// Kontur „nur außen“: Text läuft nicht in Buchten und Löcher der Kontur.
    #[serde(skip_serializing_if = "is_false")]
    pub contour_outside: bool,
    /// Eigene Kontur als Polygon (x, y abwechselnd, relativ zur Rahmengröße 0..1); leer = automatisch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contour_pts: Vec<f32>,
    /// Verknüpfte Rahmenvorlage (leer = keine). Die Werte der Vorlage stehen schon im Rahmen; ändert man die Vorlage,
    /// folgen die Rahmen, die noch den bisherigen Wert haben (siehe [`super::frames::propagate_styles`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// Makros an Ereignissen (Klick, Maus darüber, Maus verlässt, Laden).
    #[serde(skip_serializing_if = "FrameEvents::is_empty")]
    pub events: FrameEvents,
}

/// Verweis auf ein Makro: Name (Extras ▸ Makros) und Kopie der Befehlsfolge (Befehlsnamen), damit das Dokument das
/// Makro auch auf anderen Geräten ausführen kann.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroRef {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cmds: Vec<String>,
}

impl MacroRef {
    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty() && self.cmds.is_empty()
    }
}

/// Makros eines Rahmens (Bild, Objekt, Textrahmen) je Ereignis.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameEvents {
    #[serde(skip_serializing_if = "MacroRef::is_empty")]
    pub click: MacroRef,
    #[serde(skip_serializing_if = "MacroRef::is_empty")]
    pub over: MacroRef,
    #[serde(skip_serializing_if = "MacroRef::is_empty")]
    pub out: MacroRef,
    #[serde(skip_serializing_if = "MacroRef::is_empty")]
    pub load: MacroRef,
}

impl FrameEvents {
    /// Ereignisse mit deutscher Bezeichnung und ODF-Namen (`script:event-name`).
    pub const ALL: [(&'static str, &'static str); 4] = [("Klick auf Objekt", "dom:click"), ("Maus über Objekt", "dom:mouseover"), ("Maus verlässt Objekt", "dom:mouseout"), ("Objekt geladen", "dom:load")];
    pub fn is_empty(&self) -> bool {
        self.click.is_empty() && self.over.is_empty() && self.out.is_empty() && self.load.is_empty()
    }
    /// Makro zum Ereignis `i` (Reihenfolge wie [`FrameEvents::ALL`]).
    pub fn get(&self, i: usize) -> &MacroRef {
        match i {
            0 => &self.click,
            1 => &self.over,
            2 => &self.out,
            _ => &self.load,
        }
    }
    pub fn get_mut(&mut self, i: usize) -> &mut MacroRef {
        match i {
            0 => &mut self.click,
            1 => &mut self.over,
            2 => &mut self.out,
            _ => &mut self.load,
        }
    }
}

/// Linienart einer Form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl StrokeStyle {
    pub fn is_solid(&self) -> bool {
        *self == StrokeStyle::Solid
    }
}

/// Linienende (Pfeilspitze).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arrow {
    #[default]
    None,
    /// Gefüllte Spitze.
    Arrow,
    /// Offene Spitze.
    Open,
    Circle,
    Diamond,
}

impl Arrow {
    pub fn is_none(&self) -> bool {
        *self == Arrow::None
    }
    pub const ALL: [Arrow; 5] = [Arrow::None, Arrow::Arrow, Arrow::Open, Arrow::Circle, Arrow::Diamond];
    pub fn label(self) -> &'static str {
        match self {
            Arrow::None => "Ohne",
            Arrow::Arrow => "Pfeil",
            Arrow::Open => "Offener Pfeil",
            Arrow::Circle => "Kreis",
            Arrow::Diamond => "Raute",
        }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Frame {
            name: String::new(),
            kind: FrameKind::Text { story: 0, cols: Columns::default() },
            w: 113.4,
            h: 56.7,
            auto_h: false,
            keep_ratio: false,
            anchor: Anchor::AsChar,
            page: 0,
            wrap: Wrap::None,
            behind: false,
            halign: HAlign::Left,
            hrel: RelTo::Para,
            x: 0.0,
            valign: VAlignF::Top,
            vrel: RelTo::Para,
            y: 0.0,
            margin: [0.0; 4],
            borders: Borders::default(),
            bg: 0,
            fill: Default::default(),
            rot: 0.0,
            opacity: 255,
            adj: None,
            chart: Default::default(),
            fw: FwShape::Plain,
            alt: String::new(),
            title: String::new(),
            link: String::new(),
            protect: [false; 3],
            z: 0,
            group: 0,
            no_print: false,
            wrap_first: false,
            content_valign: None,
            line: StrokeStyle::Solid,
            arrow_start: Arrow::None,
            arrow_end: Arrow::None,
            next: 0,
            vertical: false,
            contour: false,
            contour_outside: false,
            contour_pts: Vec::new(),
            style: String::new(),
            events: FrameEvents::default(),
        }
    }
}

impl Frame {
    /// Story mit Text im Rahmen (Textrahmen, Form mit Text).
    pub fn story(&self) -> Option<u32> {
        match &self.kind {
            FrameKind::Text { story, .. } => Some(*story),
            FrameKind::Shape { story, .. } if *story != 0 => Some(*story),
            _ => None,
        }
    }
    /// Kurzname der Art (Navigator, Statusleiste).
    pub fn label(&self) -> &'static str {
        match &self.kind {
            FrameKind::Image(_) => "Bild",
            FrameKind::Text { .. } => "Rahmen",
            FrameKind::Shape { shape, .. } => shape.label(),
            FrameKind::Drawing { .. } => "Zeichnung",
            FrameKind::Formula { .. } => "Formel",
            FrameKind::Chart { .. } => "Diagramm",
            FrameKind::Fontwork { .. } => "Schriftgrafik",
            FrameKind::Code { kind, .. } => if kind.is_qr() { "QR-Code" } else { "Strichcode" },
            FrameKind::Signature { .. } => "Signaturzeile",
            FrameKind::Path { closed: true, .. } => "Polygon",
            FrameKind::Path { .. } => "Kurve",
            FrameKind::Clip { .. } => "Clipart",
            FrameKind::Floating { .. } => "Schwebender Rahmen",
            FrameKind::Media { kind, .. } => kind.label(),
            FrameKind::Sheet { .. } => "Tabellendokument",
        }
    }
}

// ---------------------------------------------------------------- Dokumentteile

/// Fuß- oder Endnote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// Endnote (sonst Fußnote).
    pub end: bool,
    pub story: u32,
    /// Eigenes Zeichen statt automatischer Nummer (leer = automatisch).
    pub label: String,
}

/// Art eines Verzeichnisses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexKind {
    #[default]
    Toc,
    /// Stichwortverzeichnis.
    Alphabetical,
    Figures,
    Tables,
    /// Benutzerverzeichnis.
    User,
    Bibliography,
    /// Objektverzeichnis (Formeln, Diagramme, Zeichnungen).
    Objects,
}

/// Einstellungen eines Verzeichnisses (Dialog „Verzeichnis“).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexDef {
    pub kind: IndexKind,
    pub title: String,
    /// Bis zu dieser Gliederungsebene auswerten.
    pub levels: u8,
    /// Aus der Gliederung (Überschriften) erzeugen.
    pub from_outline: bool,
    /// Aus Verzeichniseinträgen (Markierungen) erzeugen.
    pub from_marks: bool,
    /// Zusätzliche Absatzvorlagen je Ebene (Name → Ebene).
    pub from_styles: Vec<(String, u8)>,
    /// Kategorie bei Abbildungs-/Tabellenverzeichnis.
    pub cat: String,
    /// Seitenzahlen anzeigen, Füllzeichen des Tabulators, Einträge als Link.
    pub page_numbers: bool,
    pub leader: char,
    pub links: bool,
    /// Gegen manuelle Änderungen geschützt.
    pub protect: bool,
    /// Name des Benutzerverzeichnisses.
    pub name: String,
    /// Objektverzeichnis: Formeln, Diagramme, Zeichnungen (Formen, Freihand, Schriftgrafik) aufnehmen.
    pub objects: [bool; 3],
    /// Stichwortverzeichnis: Groß-/Kleinschreibung unterscheiden; Seitenzahl von Haupteinträgen fett.
    pub case_sensitive: bool,
    pub main_bold: bool,
    /// Stichwortverzeichnis: Inhalt der Konkordanzdatei (Zeilen „Suchbegriff;Eintrag;1. Schlüssel;2. Schlüssel;
    /// Groß/Klein;Nur ganze Wörter“ – die letzten beiden 0/1); markiert beim Aktualisieren automatisch.
    pub concordance: String,
    /// Name der Konkordanzdatei (nur zur Anzeige).
    pub concordance_name: String,
    /// Aufbau der Einträge je Ebene (Index 0 = Ebene 1): Bausteine mit Leerzeichen getrennt –
    /// „E#“ Kapitelnummer, „E“ Eintragstext, „T“ Tabulator (optional mit Füllzeichen: „T.“, „T-“, „T_“, „T “),
    /// „#“ Seitenzahl, „LS“/„LE“ Hyperlink Anfang/Ende, sonstiger Text in Anführungszeichen. Leer = Standard.
    pub structure: Vec<String>,
    /// Absatzvorlage der Einträge je Ebene (Index 0 = Ebene 1; leer oder fehlend = Standard „Inhaltsverzeichnis N“ usw.).
    /// Reiter „Vorlagen“ des Verzeichnisdialogs.
    pub level_styles: Vec<String>,
    /// Stichwortverzeichnis: gleiche Einträge nicht zu einer Zeile mit Seitenliste zusammenfassen (je Marke eine Zeile).
    pub no_merge: bool,
    /// Stichwortverzeichnis: aufeinanderfolgende Seiten als „5 f.“ (zwei) bzw. „5 ff.“ (mehr) schreiben.
    pub pages_ff: bool,
    /// Stichwortverzeichnis: Schreibweise der Einträge (0 wie eingegeben, 1 Anfangsbuchstabe groß, 2 alles klein).
    pub key_case: u8,
    /// Stichwortverzeichnis: Schlüssel (1./2. Schlüssel) als eigene Einträge mit den Seiten aller Marken darunter.
    pub keys_as_entries: bool,
}

impl Default for IndexDef {
    fn default() -> Self {
        IndexDef { kind: IndexKind::Toc, title: "Inhaltsverzeichnis".into(), levels: 10, from_outline: true, from_marks: true, from_styles: Vec::new(), cat: String::new(), page_numbers: true, leader: '.', links: true, protect: true, name: String::new(), objects: [true; 3], case_sensitive: false, main_bold: true, concordance: String::new(), concordance_name: String::new(), structure: Vec::new(), level_styles: Vec::new(), no_merge: false, pages_ff: false, key_case: 0, keys_as_entries: false }
    }
}

/// Bereich (Einfügen ▸ Bereich): benannte Blockfolge mit eigenen Spalten; auch Träger von Verzeichnissen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    pub name: String,
    pub cols: Columns,
    pub hidden: bool,
    pub protect: bool,
    pub bg: u32,
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    /// Einzug vor/hinter dem Bereich (pt).
    pub indent_l: f32,
    pub indent_r: f32,
    /// Verzeichnis, dessen erzeugte Absätze in diesem Bereich stehen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<IndexDef>,
    /// Kennwort-Hash für den Schutz (leer = ohne Kennwort; gleiches Verfahren wie beim Dokumentschutz).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    /// Ausblenden, wenn diese Bedingung erfüllt ist ([`super::cond`]; leer = nur `hidden` zählt).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cond: String,
    /// Verknüpfung: Inhalt kommt aus dieser Datei (Pfad bzw. Name); „Aktualisieren“ lädt ihn neu.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// Fußnoten bzw. Endnoten am Ende des Bereichs sammeln (statt am Seitenende bzw. Dokumentende).
    #[serde(skip_serializing_if = "is_false")]
    pub foot_end: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub end_end: bool,
    /// Textrichtung im Bereich (Vorgabe für Absätze mit „aus der Umgebung“).
    #[serde(default, skip_serializing_if = "is_inherit")]
    pub dir: TextDir,
}

fn is_inherit(d: &TextDir) -> bool {
    *d == TextDir::Inherit
}

/// Antwort auf einen Kommentar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub author: String,
    pub time: String,
    pub text: String,
}

/// Kommentar (Bereich über [`Attr::cmt`] oder Punkt über [`Inline::Comment`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    pub id: u32,
    pub author: String,
    /// ISO-Zeit „JJJJ-MM-TTTHH:MM“.
    pub time: String,
    pub text: String,
    pub replies: Vec<Reply>,
    pub done: bool,
}

/// Eine nachverfolgte Änderung (Autor, Zeit); die betroffenen Zeichen tragen die ID in [`Attr`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rev {
    pub id: u32,
    pub author: String,
    pub time: String,
    pub comment: String,
}

/// Literaturquelle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub id: u32,
    /// Kurzbezeichnung („Mül20“).
    pub key: String,
    pub kind: String,
    pub author: String,
    pub title: String,
    pub year: String,
    pub publisher: String,
    pub place: String,
    pub pages: String,
    pub url: String,
    pub editor: String,
    pub edition: String,
    pub isbn: String,
    pub series: String,
    pub volume: String,
    pub month: String,
    pub journal: String,
    pub institution: String,
    pub note: String,
    pub doi: String,
}

/// Gespeicherte Version des Dokuments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub name: String,
    pub time: String,
    #[serde(default)]
    pub author: String,
    /// Vollständiges Dokument (ohne Versionen) als JSON.
    pub data: Value,
}

/// Datenquelle für den Seriendruck.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MergeData {
    /// Name der Datenquelle (Dateiname ohne Endung).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Vom Serienbrief ausgeschlossene Datensätze (Nummern ab 0 in `rows`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<usize>,
}

/// Dokumenteigenschaften (Datei ▸ Eigenschaften).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub title: String,
    pub subject: String,
    pub keywords: String,
    pub description: String,
    pub author: String,
    pub created: String,
    pub modified: String,
    /// Benutzerdefinierte Eigenschaften.
    pub custom: Vec<(String, String)>,
    /// Bearbeitungszeit in Sekunden (wächst beim Speichern), zuletzt gedruckt (ISO-Zeit), Versionsnummer
    /// (zählt beim Speichern hoch), Name der Dokumentvorlage.
    pub edit_secs: u64,
    pub printed: String,
    pub revision: u32,
    pub template: String,
    /// Makroteil (`vbaProject.bin`, Base64) einer geöffneten `.docm`/`.dotm`; wird beim Speichern als `.docm`/`.dotm`
    /// unverändert zurückgeschrieben. OwnWrite führt keine Makros aus.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub vba: String,
}

/// Benutzerfeld (Feldbefehle ▸ Variablen ▸ Benutzerfeld): dokumentweit ein Wert je Name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserField {
    pub name: String,
    pub value: String,
    /// Wert ist eine Zahl (dann mit `fmt` formatiert und in Bedingungen als Zahl verglichen).
    pub num: bool,
    pub fmt: String,
}

/// Eigenschaften einer Textmarke: ausblenden (mit Bedingung).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookmarkProps {
    pub hidden: bool,
    /// Bedingung; leer = `hidden` gilt.
    pub cond: String,
    /// Kennwort-Hash (leer = ohne Kennwort; gleiches Verfahren wie beim Bereichsschutz): Die Textmarke lässt sich nur mit
    /// Kennwort löschen, umbenennen oder in den Eigenschaften ändern.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
}

/// Nummernkreis-Einstellung einer Beschriftungskategorie: Zählweise, Kapitelnummer davor (Ebene 0 = keine) und Trenner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeqDecl {
    pub cat: String,
    pub num: NumKind,
    pub chapter: u8,
    pub sep: String,
}

impl Default for SeqDecl {
    fn default() -> Self {
        SeqDecl { cat: String::new(), num: NumKind::Arabic, chapter: 0, sep: ".".into() }
    }
}

/// Wasserzeichen (Format ▸ Wasserzeichen).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watermark {
    pub text: String,
    pub font: String,
    /// Winkel in Grad.
    pub angle: f32,
    /// Transparenz 0..=100 %.
    pub transparency: u8,
    pub color: u32,
}

impl Default for Watermark {
    fn default() -> Self {
        Watermark { text: String::new(), font: "OwnDraw Sans".into(), angle: 45.0, transparency: 50, color: 0xFFC0C0C0 }
    }
}

/// Zählung und Aussehen von Fuß- bzw. Endnoten (Extras ▸ Fuß-/Endnoten).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteSettings {
    pub num: NumKind,
    pub start: u32,
    /// Fußnoten: je Seite neu zählen.
    pub per_page: bool,
    pub prefix: String,
    pub suffix: String,
    /// Absatzvorlage des Notentexts, Zeichenvorlagen für Anker (im Text) und Zeichen (in der Note).
    pub para_style: String,
    pub anchor_style: String,
    pub label_style: String,
    /// Fußnoten: in jedem Kapitel (Überschrift der Ebene 1) neu zählen.
    #[serde(default)]
    pub per_chapter: bool,
    /// Fußnoten: am Dokumentende sammeln (wie Endnoten) statt am Seitenende.
    #[serde(default)]
    pub at_end: bool,
    /// Fortsetzungshinweise bei Fußnoten, die auf der nächsten Seite weitergehen: an, Hinweis am Ende der Seite,
    /// Hinweis am Anfang der Folgeseite.
    #[serde(default)]
    pub cont_on: bool,
    #[serde(default)]
    pub cont_end: String,
    #[serde(default)]
    pub cont_start: String,
    /// Seitenvorlage der Seiten mit gesammelten Noten am Dokumentende (leer = „Endnote“, falls vorhanden).
    #[serde(default)]
    pub page_style: String,
}

/// Dokumentweite Einstellungen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Standardsprache („de-DE“).
    pub lang: String,
    /// Änderungen aufzeichnen.
    pub track: bool,
    /// Passwort-Hash für „Dokument schützen“ (leer = offen).
    pub protect: String,
    /// Schutzstufe: 0 nur lesen, 1 nur Kommentare, 2 nur Änderungen aufzeichnen, 3 nur Formulare ausfüllen.
    pub protect_mode: u8,
    /// Getippte Zahlen, Prozent-, Währungs- und Datumsangaben in Tabellenzellen erkennen.
    pub num_recognize: bool,
    /// Formular-Eigenschaften.
    pub form: FormSettings,
    pub watermark: Watermark,
    pub footnotes: NoteSettings,
    pub endnotes: NoteSettings,
    /// Standard-Tabulatorabstand (pt).
    pub tab: f32,
    /// Zeilennummerierung: an, Abstand der Zählung (jede n-te Zeile).
    pub line_numbers: bool,
    pub line_numbers_every: u8,
    /// Seitenvorlage der ersten Seite.
    pub first_page_style: String,
    /// Kapitelnummerierung: Name der Listenvorlage für Überschriften (leer = keine Nummern).
    pub outline_list: String,
    /// Weitere Einstellungen der Zeilennummerierung (Position, Format, Trenner …).
    pub line_num: LineNumOpts,
    /// Zählweise der Beschriftungskategorien (Nummernkreise); fehlt eine Kategorie, zählt sie 1, 2, 3.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seq: Vec<SeqDecl>,    /// Schreibschutz-Kennwort als Hash (`io::encrypt::modify_hash`, leer = keins): die Datei öffnet schreibgeschützt.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub modify_pw: String,
    /// Schriften beim Speichern als ODT bzw. DOCX in die Datei einbetten.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub embed_fonts: bool,
    /// Schriftfamilien, die in der geöffneten Datei eingebettet waren.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embedded_fonts: Vec<String>,    /// HTML-Dokument (Datei ▸ Neu ▸ HTML-Dokument): öffnet im Weblayout, „Speichern unter“ schlägt HTML vor.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub web_doc: bool,
    /// Globaldokument (Datei ▸ Neu ▸ Globaldokument): Teildokumente sind verknüpfte Bereiche ([`super::master`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub master: bool,
}

/// Lage der Zeilennummern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineNumPos {
    #[default]
    Left,
    Right,
    /// Innen (linke Seiten rechts, rechte Seiten links) / außen.
    Inner,
    Outer,
}

/// Einstellungen der Zeilennummerierung (an/aus und Abstand der Zählung stehen in [`Settings`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineNumOpts {
    pub pos: LineNumPos,
    /// Abstand zwischen Nummer und Text (pt).
    pub dist: f32,
    /// Zahlformat.
    pub num: NumKind,
    /// Zeichenvorlage der Nummern (leer oder unbekannt = Grundschrift).
    pub char_style: String,
    /// Trenner: Text und alle wie viele Zeilen (0 = kein Trenner).
    pub sep: String,
    pub sep_every: u8,
    /// Leere Absätze mitzählen.
    pub count_empty: bool,
    /// Zeilen in Textrahmen nummerieren (je Rahmen ab 1).
    pub count_frames: bool,
    /// Auf jeder Seite neu beginnen.
    pub restart_page: bool,
}

impl Default for LineNumOpts {
    fn default() -> Self {
        LineNumOpts { pos: LineNumPos::Left, dist: 14.15, num: NumKind::Arabic, char_style: "Zeilennummerierung".into(), sep: String::new(), sep_every: 3, count_empty: true, count_frames: false, restart_page: false }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: "de-DE".into(),
            track: false,
            protect: String::new(),
            protect_mode: 0,
            num_recognize: false,
            form: FormSettings::default(),
            watermark: Watermark::default(),
            footnotes: NoteSettings { num: NumKind::Arabic, start: 1, per_page: false, prefix: String::new(), suffix: String::new(), para_style: "Fußnote".into(), anchor_style: "Fußnotenanker".into(), label_style: "Fußnotenzeichen".into(), per_chapter: false, at_end: false, cont_on: false, cont_end: "Fortsetzung auf der nächsten Seite".into(), cont_start: "Fortsetzung von der vorigen Seite".into(), page_style: String::new() },
            endnotes: NoteSettings { num: NumKind::RomanLower, start: 1, per_page: false, prefix: String::new(), suffix: String::new(), para_style: "Endnote".into(), anchor_style: "Endnotenanker".into(), label_style: "Endnotenzeichen".into(), per_chapter: false, at_end: false, cont_on: false, cont_end: "Fortsetzung auf der nächsten Seite".into(), cont_start: "Fortsetzung von der vorigen Seite".into(), page_style: String::new() },
            tab: 35.4,
            line_numbers: false,
            line_numbers_every: 5,
            first_page_style: "Standard".into(),
            outline_list: String::new(),
            line_num: LineNumOpts::default(),
            seq: Vec::new(),
            modify_pw: String::new(),
            embed_fonts: false,
            embedded_fonts: Vec::new(),
            web_doc: false,
            master: false,
        }
    }
}

impl Default for NoteSettings {
    fn default() -> Self {
        Settings::default().footnotes
    }
}

/// Wem eine Story gehört (für Navigation zwischen Stories).
#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    Body,
    /// Zelle: Story und Block der Tabelle, Zeile, Spalte.
    Cell { story: u32, b: usize, r: usize, c: usize },
    Frame(u32),
    Note(u32),
    /// Kopfzeile der Seitenvorlage (Name).
    Header(String),
    Footer(String),
    /// Nirgends eingehängt.
    Orphan,
}

/// Aktuelle Formatversion von `text.json` (Feld „v“). Ältere Dokumente (Feld „paras“) wandelt
/// [`super::io::legacy`] um.
pub const DOC_VERSION: u32 = 3;

/// Textdokument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doc {
    pub v: u32,
    pub styles: StyleSheet,
    /// Alle Textflüsse; [`BODY`] ist der Haupttext.
    pub stories: BTreeMap<u32, Story>,
    pub frames: BTreeMap<u32, Frame>,
    pub notes: BTreeMap<u32, Note>,
    pub sections: BTreeMap<u32, Section>,
    pub comments: Vec<Comment>,
    pub revs: Vec<Rev>,
    pub sources: Vec<Source>,
    /// Verknüpfungen zu Adressbüchern (vCard-Datei oder -Ordner) mit Feldzuordnung.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub address_links: Vec<super::vcard::AddressLink>,
    pub versions: Vec<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge: Option<MergeData>,
    /// Weitere eingebettete Datenquellen neben der aktiven [`Doc::merge`] (Seitenleiste „Datenquellen“).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data_sources: Vec<MergeData>,
    pub meta: Meta,
    pub set: Settings,
    /// Benutzerfelder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_fields: Vec<UserField>,
    /// Eigenschaften der Textmarken (Name: ausblenden/Bedingung).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bookmark_props: BTreeMap<String, BookmarkProps>,
    /// Zuletzt vergebene ID (Stories, Rahmen, Noten, Bereiche, Kommentare, Änderungen, Absätze teilen sich den Zähler).
    pub next_id: u32,
    /// XML-Formular (XForms): Datenmodelle mit Instanzen, Bindungen und Übermittlungen ([`super::xforms`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub xforms: Vec<super::xforms::XModel>,
}

impl Default for Doc {
    fn default() -> Self {
        let mut stories = BTreeMap::new();
        stories.insert(BODY, Story::default());
        Doc { v: DOC_VERSION, styles: StyleSheet::default(), stories, frames: BTreeMap::new(), notes: BTreeMap::new(), sections: BTreeMap::new(), comments: Vec::new(), revs: Vec::new(), sources: Vec::new(), address_links: Vec::new(), versions: Vec::new(), merge: None, data_sources: Vec::new(), meta: Meta::default(), set: Settings::default(), user_fields: Vec::new(), bookmark_props: BTreeMap::new(), next_id: 0, xforms: Vec::new() }
    }
}

static EMPTY_STORY: std::sync::OnceLock<Story> = std::sync::OnceLock::new();

impl Doc {
    pub fn new() -> Doc {
        Doc::default()
    }
    /// Neue eindeutige ID (nie 0).
    pub fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }
    /// Legt eine leere Story mit einem Absatz der Vorlage `style` an.
    pub fn new_story(&mut self, style: &str) -> u32 {
        let id = self.id();
        self.stories.insert(id, Story::with_style(style));
        id
    }
    /// Story; unbekannte IDs liefern eine leere Story (nie Panik).
    pub fn story(&self, s: u32) -> &Story {
        self.stories.get(&s).unwrap_or_else(|| EMPTY_STORY.get_or_init(Story::default))
    }
    /// Story zum Ändern (legt sie an, falls sie fehlt).
    pub fn story_mut(&mut self, s: u32) -> &mut Story {
        self.stories.entry(s).or_default()
    }
    pub fn body(&self) -> &Story {
        self.story(BODY)
    }
    pub fn para(&self, pos: Pos) -> Option<&Para> {
        self.story(pos.s).para(pos.b)
    }
    pub fn para_mut(&mut self, pos: Pos) -> Option<&mut Para> {
        self.story_mut(pos.s).para_mut(pos.b)
    }
    pub fn table(&self, s: u32, b: usize) -> Option<&Table> {
        self.story(s).table(b)
    }
    pub fn table_mut(&mut self, s: u32, b: usize) -> Option<&mut Table> {
        self.story_mut(s).table_mut(b)
    }
    /// Ende einer Story.
    pub fn end(&self, s: u32) -> Pos {
        let (b, o) = self.story(s).end();
        Pos { s, b, o }
    }
    /// Begrenzt eine Position auf gültige Werte.
    pub fn clamp(&self, pos: Pos) -> Pos {
        let st = self.story(pos.s);
        let b = pos.b.min(st.blocks.len().saturating_sub(1));
        let o = pos.o.min(st.blocks.get(b).map(Block::len).unwrap_or(0));
        Pos { s: pos.s, b, o }
    }
    /// Wem die Story gehört (durchsucht Tabellen, Rahmen, Noten, Seitenvorlagen).
    pub fn owner(&self, s: u32) -> Owner {
        if s == BODY {
            return Owner::Body;
        }
        for (sid, st) in &self.stories {
            for (b, blk) in st.blocks.iter().enumerate() {
                if let Block::Table(t) = blk {
                    if let Some((r, c)) = t.find_story(s) {
                        return Owner::Cell { story: *sid, b, r, c };
                    }
                }
            }
        }
        if let Some((id, _)) = self.frames.iter().find(|(_, f)| f.story() == Some(s)) {
            return Owner::Frame(*id);
        }
        if let Some((id, _)) = self.notes.iter().find(|(_, n)| n.story == s) {
            return Owner::Note(*id);
        }
        for ps in &self.styles.page {
            let h = &ps.p.header;
            if [h.story, h.story_left, h.story_first].contains(&s) {
                return Owner::Header(ps.name.clone());
            }
            let f = &ps.p.footer;
            if [f.story, f.story_left, f.story_first].contains(&s) {
                return Owner::Footer(ps.name.clone());
            }
        }
        Owner::Orphan
    }
    /// Die Story, die den Textfluss letztlich trägt: Haupttext, Kopf-/Fußzeile, Note oder Rahmen
    /// (bei Zellen die Story der äußersten Tabelle – rekursiv).
    pub fn root_owner(&self, s: u32) -> (u32, Owner) {
        let mut cur = s;
        for _ in 0..32 {
            match self.owner(cur) {
                Owner::Cell { story, .. } => cur = story,
                o => return (cur, o),
            }
        }
        (cur, Owner::Orphan)
    }
    /// Räumt auf: entfernt Stories, Rahmen und Noten, die nirgends mehr verankert sind (nach dem Löschen von Text).
    /// An der Seite verankerte Rahmen bleiben immer erhalten. Liefert, ob etwas entfernt wurde.
    pub fn gc(&mut self) -> bool {
        use std::collections::BTreeSet;
        let mut stories: BTreeSet<u32> = BTreeSet::new();
        let mut frames: BTreeSet<u32> = BTreeSet::new();
        let mut notes: BTreeSet<u32> = BTreeSet::new();
        let mut todo: Vec<u32> = vec![BODY];
        for ps in &self.styles.page {
            for hf in [&ps.p.header, &ps.p.footer] {
                todo.extend([hf.story, hf.story_left, hf.story_first].into_iter().filter(|s| *s != 0));
            }
        }
        for (id, f) in &self.frames {
            if f.anchor == Anchor::Page {
                frames.insert(*id);
                todo.extend(f.story());
            }
        }
        while let Some(s) = todo.pop() {
            if !stories.insert(s) {
                continue;
            }
            let Some(st) = self.stories.get(&s) else { continue };
            for blk in &st.blocks {
                match blk {
                    Block::Para(p) => {
                        for r in &p.runs {
                            match &r.a.inl {
                                Some(Inline::Frame(id)) => {
                                    if frames.insert(*id) {
                                        todo.extend(self.frames.get(id).and_then(Frame::story));
                                    }
                                }
                                Some(Inline::Note(id)) => {
                                    if notes.insert(*id) {
                                        todo.extend(self.notes.get(id).map(|n| n.story));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Block::Table(t) => todo.extend(t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story))),
                }
            }
        }
        let n = self.stories.len() + self.frames.len() + self.notes.len();
        self.stories.retain(|k, _| stories.contains(k));
        self.frames.retain(|k, _| frames.contains(k));
        self.notes.retain(|k, _| notes.contains(k));
        n != self.stories.len() + self.frames.len() + self.notes.len()
    }
    /// Alle Blöcke in Lesereihenfolge: Haupttext, dabei Tabellenzellen zeilenweise nach ihrer Tabelle, Textrahmen und
    /// Noten nach dem Absatz ihres Ankers; danach Kopf-/Fußzeilen und an der Seite verankerte Rahmen.
    /// Liefert (Story, Blockindex).
    pub fn reading_order(&self) -> Vec<(u32, usize)> {
        fn walk(d: &Doc, s: u32, out: &mut Vec<(u32, usize)>, seen: &mut std::collections::BTreeSet<u32>) {
            if !seen.insert(s) {
                return;
            }
            let Some(st) = d.stories.get(&s) else { return };
            for (b, blk) in st.blocks.iter().enumerate() {
                out.push((s, b));
                match blk {
                    Block::Para(p) => {
                        for r in &p.runs {
                            match &r.a.inl {
                                Some(Inline::Frame(id)) => {
                                    if let Some(fs) = d.frames.get(id).and_then(Frame::story) {
                                        walk(d, fs, out, seen);
                                    }
                                }
                                Some(Inline::Note(id)) => {
                                    if let Some(n) = d.notes.get(id) {
                                        walk(d, n.story, out, seen);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Block::Table(t) => {
                        for row in &t.rows {
                            for c in &row.cells {
                                walk(d, c.story, out, seen);
                            }
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        walk(self, BODY, &mut out, &mut seen);
        for ps in &self.styles.page {
            for hf in [&ps.p.header, &ps.p.footer] {
                for s in [hf.story, hf.story_left, hf.story_first] {
                    if s != 0 {
                        walk(self, s, &mut out, &mut seen);
                    }
                }
            }
        }
        for f in self.frames.values() {
            if let Some(s) = f.story() {
                walk(self, s, &mut out, &mut seen);
            }
        }
        out
    }
    /// Reiner Text des Haupttexts.
    pub fn plain_text(&self) -> String {
        self.body().plain()
    }
    /// Liest `text.json`: neues Format direkt, altes Format („paras“) über die Umwandlung.
    pub fn from_json(v: &Value) -> Doc {
        if v.get("paras").is_some() && v.get("stories").is_none() {
            return super::io::legacy::from_old_json(v);
        }
        let mut d: Doc = serde_json::from_value(v.clone()).unwrap_or_default();
        d.repair();
        d
    }
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
    /// Stellt nach dem Laden die Invarianten her (fehlende Stories, leere Absätze, Standardvorlagen).
    pub fn repair(&mut self) {
        self.v = DOC_VERSION;
        self.stories.entry(BODY).or_default();
        let mut max = self.next_id;
        for (id, st) in self.stories.iter_mut() {
            max = max.max(*id);
            st.fix();
            for b in 0..st.blocks.len() {
                if st.para(b).is_some_and(|p| p.runs.is_empty()) {
                    if let Some(p) = st.para_mut(b) {
                        p.runs.push(Run::default());
                    }
                }
            }
        }
        // Zellen ohne Story bekommen eine
        let mut missing = Vec::new();
        for st in self.stories.values() {
            for blk in &st.blocks {
                if let Block::Table(t) = blk {
                    for row in &t.rows {
                        for c in &row.cells {
                            if !self.stories.contains_key(&c.story) {
                                missing.push(c.story);
                            }
                        }
                    }
                }
            }
        }
        for s in missing {
            if s != 0 {
                self.stories.insert(s, Story::with_style("Tabelleninhalt"));
            }
        }
        for k in self.frames.keys().chain(self.notes.keys()).chain(self.sections.keys()) {
            max = max.max(*k);
        }
        max = max.max(self.comments.iter().map(|c| c.id).max().unwrap_or(0)).max(self.revs.iter().map(|r| r.id).max().unwrap_or(0));
        self.next_id = max;
        self.styles.ensure_defaults();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absatz_bearbeiten() {
        let mut p = Para::with_text("Standard", "Hallo Welt");
        let bold = Attr { p: CharProps { bold: Some(true), ..Default::default() }, ..Default::default() };
        p.restyle(6, 10, &mut |a| a.p.bold = Some(true));
        assert_eq!(p.runs.len(), 2);
        assert_eq!(p.attr_at(8), bold);
        assert_eq!(p.attr_at(6), Attr::default());
        p.insert(10, "!", &bold);
        assert_eq!(p.runs.len(), 2);
        let rest = p.split_off(5);
        assert_eq!((p.text().as_str(), rest.text().as_str()), ("Hallo", " Welt!"));
        p.delete(0, 5);
        assert_eq!((p.len(), p.runs.len()), (0, 1));
        p.insert_inline(0, Inline::Field(Field::PageCount), &Attr::default());
        assert_eq!(p.text(), OBJ.to_string());
        assert!(p.inline_at(0).is_some());
    }

    #[test]
    fn json_rundreise() {
        let mut d = Doc::new();
        d.story_mut(BODY).para_mut(0).unwrap().insert(0, "Text", &Attr::default());
        let s = d.new_story("Tabelleninhalt");
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: s, ..Default::default() }], ..Default::default() }], ..Default::default() };
        d.story_mut(BODY).blocks.insert(0, Block::table(t));
        let j = d.to_json();
        let r = Doc::from_json(&j);
        assert_eq!(r, d);
        assert_eq!(r.owner(s), Owner::Cell { story: BODY, b: 0, r: 0, c: 0 });
        assert_eq!(Table::cell_name(2, 27), "AB3");
        assert_eq!(d.reading_order(), vec![(BODY, 0), (s, 0), (BODY, 1)]);
        let orphan = d.new_story("Standard");
        assert!(d.gc() && !d.stories.contains_key(&orphan) && d.stories.contains_key(&s));
    }
}
