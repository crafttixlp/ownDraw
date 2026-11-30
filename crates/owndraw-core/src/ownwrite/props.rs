//! Eigenschaften von Zeichen, Absätzen, Seiten, Tabellen und Rahmen.
//!
//! Zeichen- und Absatzeigenschaften sind **Teilmengen**: jedes Feld ist `Option`, `None` heißt „nicht gesetzt, erben“.
//! So beschreibt derselbe Typ eine Formatvorlage, die direkte Formatierung und die Änderung, die ein Dialog anwendet.
//! Die voll aufgelösten Werte liefert [`super::style::StyleSheet`]. Längen sind in Punkt (pt), Farben `0xAARRGGBB`.

use serde::{Deserialize, Serialize};

/// Erzeugt eine Eigenschaftsmenge `$name` (alle Felder `Option<T>`; mit `apply`, `is_empty`, `common`, `unset`,
/// `prune`) und dazu den voll aufgelösten Typ `$full` (alle Felder gesetzt, `Default` = Grundwerte).
macro_rules! props {
    ($(#[$m:meta])* pub struct $name:ident / $full:ident { $( $(#[$fm:meta])* $f:ident : $t:ty = $d:expr ),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name {
            $( $(#[$fm])* #[serde(skip_serializing_if = "Option::is_none")] pub $f: Option<$t>, )*
        }
        impl $name {
            /// Übernimmt alle in `o` gesetzten Felder (überschreibt).
            pub fn apply(&mut self, o: &$name) {
                $( if o.$f.is_some() { self.$f = o.$f.clone(); } )*
            }
            /// Kein Feld gesetzt.
            pub fn is_empty(&self) -> bool {
                true $( && self.$f.is_none() )*
            }
            /// Behält nur Felder, die in `self` und `o` gleich sind (gemeinsame Werte einer Auswahl).
            pub fn common(&mut self, o: &$name) {
                $( if self.$f != o.$f { self.$f = None; } )*
            }
            /// Löscht alle Felder, die in `o` gesetzt sind (direkte Formatierung zurücknehmen).
            pub fn unset(&mut self, o: &$name) {
                $( if o.$f.is_some() { self.$f = None; } )*
            }
            /// Löscht Felder, die denselben Wert wie in `base` haben (überflüssige direkte Formatierung).
            pub fn prune(&mut self, base: &$full) {
                $( if self.$f.as_ref() == Some(&base.$f) { self.$f = None; } )*
            }
        }
        /// Voll aufgelöste Werte (Vorlagenkette + direkte Formatierung).
        #[derive(Clone, Debug, PartialEq)]
        pub struct $full {
            $( $(#[$fm])* pub $f: $t, )*
        }
        impl Default for $full {
            fn default() -> Self {
                $full { $( $f: $d, )* }
            }
        }
        impl $full {
            /// Überschreibt mit allen in `o` gesetzten Feldern.
            pub fn apply(&mut self, o: &$name) {
                $( if let Some(v) = &o.$f { self.$f = v.clone(); } )*
            }
            /// Alle Werte als gesetzte Eigenschaftsmenge.
            pub fn to_props(&self) -> $name {
                $name { $( $f: Some(self.$f.clone()), )* }
            }
        }
    };
}

/// Linienart für Unter- und Überstreichung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    #[default]
    None,
    Single,
    Double,
    Bold,
    Dotted,
    Dash,
    Wave,
}

/// Durchstreichung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strike {
    #[default]
    None,
    Single,
    Double,
    Bold,
    /// Mit „/“ durchgestrichen.
    Slash,
    /// Mit „X“ durchgestrichen.
    Cross,
}

/// Groß-/Kleinschreibung als Effekt (der Text selbst bleibt unverändert).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Caps {
    #[default]
    None,
    Upper,
    Lower,
    Title,
    /// Kapitälchen.
    Small,
}

/// Hoch-/Tiefstellung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VPos {
    #[default]
    Base,
    Sup,
    Sub,
}

/// Relief (erhaben/vertieft).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relief {
    #[default]
    None,
    /// Erhaben.
    Raised,
    /// Vertieft (graviert).
    Engraved,
}

/// Betonungszeichen über oder unter jedem Zeichen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Emphasis {
    #[default]
    None,
    /// Punkt.
    Dot,
    /// Kreis (Ring).
    Circle,
    /// Ausgefüllter Kreis.
    Disc,
    /// Akzent (Strich).
    Accent,
}

props! {
    /// Zeicheneigenschaften (Dialog „Zeichen“).
    pub struct CharProps / CharFmt {
        /// Schriftname, z. B. „OwnDraw Sans“ (siehe [`super::fonts`]).
        font: String = "OwnDraw Serif".to_string(),
        /// Schriftgröße in pt.
        size: f32 = 12.0,
        bold: bool = false,
        italic: bool = false,
        underline: LineKind = LineKind::None,
        /// Farbe der Unterstreichung (`None`/0 = wie Text).
        underline_color: u32 = 0,
        overline: LineKind = LineKind::None,
        strike: Strike = Strike::None,
        /// Nur Wörter unter-/durchstreichen (Leerzeichen auslassen).
        words_only: bool = false,
        /// Schriftfarbe; 0 = automatisch.
        color: u32 = 0,
        /// Zeichenhintergrund (Hervorhebung); 0 = keiner.
        highlight: u32 = 0,
        caps: Caps = Caps::None,
        pos: VPos = VPos::Base,
        /// Hoch-/Tiefstellen um … % der Schriftgröße (Standard 33).
        pos_raise: f32 = 33.0,
        /// Relative Schriftgröße beim Hoch-/Tiefstellen in % (Standard 58).
        pos_scale: f32 = 58.0,
        /// Breite skalieren in % (100 = normal).
        scale_w: f32 = 100.0,
        /// Zeichenabstand in pt (positiv = gesperrt, negativ = schmal).
        spacing: f32 = 0.0,
        /// Paarweises Kerning.
        kerning: bool = true,
        shadow: bool = false,
        outline: bool = false,
        /// Ausgeblendeter Text.
        hidden: bool = false,
        /// Sprache als BCP-47 („de-DE“, „en-US“; „zxx“ = keine Prüfung).
        lang: String = String::new(),
        /// Nur für einen Zeilenumbruch (`LINE_BREAK`): „Leeren“ – nächste Zeile unter umfließenden Rahmen fortsetzen.
        break_clear: BreakClear = BreakClear::None,
        /// Relief (erhaben/vertieft).
        relief: Relief = Relief::None,
        /// Betonungszeichen und ob sie unter dem Zeichen stehen (sonst darüber).
        emphasis: Emphasis = Emphasis::None,
        emphasis_below: bool = false,
        /// Transparenz der Zeichen in % (0 = deckend).
        transparency: f32 = 0.0,
        /// Zeichenumrandung: Linie, Abstand zum Text (pt), Schatten (Versatz in pt, 0 = keiner) und Schattenfarbe.
        char_border: Border = Border::NONE,
        char_border_pad: f32 = 1.0,
        char_border_shadow: f32 = 0.0,
        char_border_shadow_color: u32 = 0xFF808080,
        /// Blinkend (nur am Bildschirm).
        blink: bool = false,
        /// Eigene Farbe der Durch- und Überstreichung (0 = wie Text).
        strike_color: u32 = 0,
        overline_color: u32 = 0,
        /// Zeichendrehung in Grad: 0, 90 (von unten nach oben) oder 270 (von oben nach unten).
        rotate: u16 = 0,
        /// Gedrehten Text an die Zeilenhöhe anpassen (stauchen).
        rotate_fit: bool = false,
        /// Asiatisches Layout „Zweizeilig“: der Text steht in halber Größe auf zwei Zeilen innerhalb einer Zeile
        /// (höchstens 24 Zeichen am Stück); Klammern: 0 keine, 1 rund, 2 eckig, 3 spitz, 4 geschweift.
        two_lines: bool = false,
        two_brackets: u8 = 0,
        /// Merkmale („Merkmale…“): Ligaturen, Brüche, Tabellenziffern – aus der GSUB-Tabelle der Schrift, sonst bildet
        /// der Satz sie aus vorhandenen Zeichen nach (fi, fl; 1/2, 1/4, 3/4 → ½ ¼ ¾; gleich breite Ziffern).
        feat_liga: bool = false,
        feat_frac: bool = false,
        feat_tabular: bool = false,
        /// Weitere OpenType-Merkmale („smcp&liga=0&ss01“, siehe [`super::otl`]); sie wirken über die GSUB-Tabelle der
        /// Schrift, fehlende Ligaturen, Brüche, Tabellenziffern, Kapitälchen und Hoch-/Tiefstellung bildet der Satz nach.
        font_features: String = String::new(),
    }
}

/// „Leeren“ bei einem Zeilenumbruch: unter welchen umfließenden Rahmen die nächste Zeile beginnt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BreakClear {
    #[default]
    None,
    Left,
    Right,
    All,
}

/// Absatzausrichtung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Textrichtung eines Absatzes, einer Seite, eines Bereichs oder einer Zelle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextDir {
    /// Aus der Umgebung übernehmen (Zelle → Bereich → Seitenvorlage; ganz außen links nach rechts).
    #[default]
    Inherit,
    /// Links nach rechts.
    Ltr,
    /// Rechts nach links (Arabisch, Hebräisch).
    Rtl,
    /// Senkrecht, oben nach unten; die Spalten laufen von rechts nach links (ODT `tb-rl`, DOCX `tbRl`). Wirkt im Satz
    /// des Haupttextes: die Zeilen stehen um 90° gedreht.
    Ttb,
}

impl TextDir {
    /// Ist der Text senkrecht (oben nach unten)?
    pub fn vertical(self) -> bool {
        self == TextDir::Ttb
    }

    /// Aufgelöste Richtung: `true` = rechts nach links; `env` = Richtung der Umgebung.
    pub fn rtl(self, env: bool) -> bool {
        match self {
            TextDir::Inherit => env,
            TextDir::Ltr => false,
            TextDir::Rtl => true,
            TextDir::Ttb => false,
        }
    }
}

/// Zeilenabstand.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineSpacing {
    /// Proportional (1.0 = einzeilig, 1.15, 1.5, 2.0 …).
    Prop(f32),
    /// Mindestens … pt.
    AtLeast(f32),
    /// Durchschuss: … pt zusätzlich.
    Leading(f32),
    /// Fest … pt.
    Fixed(f32),
}

impl Default for LineSpacing {
    fn default() -> Self {
        LineSpacing::Prop(1.0)
    }
}

/// Tabulatorart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabKind {
    #[default]
    Left,
    Right,
    Center,
    Decimal,
}

/// Ein Tabulator: Position ab linkem Absatzrand (pt).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    pub pos: f32,
    pub kind: TabKind,
    /// Füllzeichen (z. B. '.'), `None` = keines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<char>,
    /// Dezimalzeichen bei [`TabKind::Decimal`]; `None` = „,“ und „.“.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dec: Option<char>,
}

/// Umbruch vor/nach einem Absatz oder einer Tabelle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Break {
    #[default]
    None,
    Page,
    Column,
}

/// Linienstil einer Umrandung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BorderStyle {
    #[default]
    Solid,
    Dotted,
    Dashed,
    Double,
}

/// Eine Umrandungslinie.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Border {
    /// Breite in pt (0 = keine Linie).
    pub w: f32,
    pub style: BorderStyle,
    pub color: u32,
}

impl Default for Border {
    fn default() -> Self {
        Border { w: 0.0, style: BorderStyle::Solid, color: 0xFF000000 }
    }
}

impl Border {
    pub const NONE: Border = Border { w: 0.0, style: BorderStyle::Solid, color: 0xFF000000 };
    pub fn solid(w: f32, color: u32) -> Border {
        Border { w, style: BorderStyle::Solid, color }
    }
    pub fn visible(&self) -> bool {
        self.w > 0.0 && (self.color >> 24) != 0
    }
}

/// Umrandung eines Kastens (Absatz, Seite, Rahmen): vier Linien, Innenabstand, Schatten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Borders {
    pub l: Border,
    pub r: Border,
    pub t: Border,
    pub b: Border,
    /// Abstand zum Inhalt: links, rechts, oben, unten (pt).
    pub pad: [f32; 4],
    /// Schatten: Versatz in pt (0 = keiner) und Farbe.
    pub shadow: f32,
    pub shadow_color: u32,
}

impl Borders {
    pub fn all(b: Border, pad: f32) -> Borders {
        Borders { l: b, r: b, t: b, b, pad: [pad; 4], shadow: 0.0, shadow_color: 0xFF808080 }
    }
    pub fn any(&self) -> bool {
        self.l.visible() || self.r.visible() || self.t.visible() || self.b.visible()
    }
}

/// Initialen (großer Anfangsbuchstabe).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropCap {
    /// Höhe in Zeilen (0/1 = aus).
    pub lines: u8,
    /// Anzahl Zeichen.
    pub chars: u8,
    /// Ganzes erstes Wort.
    pub word: bool,
    /// Abstand zum Text (pt).
    pub gap: f32,
}

impl Default for DropCap {
    fn default() -> Self {
        DropCap { lines: 0, chars: 1, word: false, gap: 0.0 }
    }
}

props! {
    /// Absatzeigenschaften (Dialog „Absatz“).
    pub struct ParaProps / ParaFmt {
        align: Align = Align::Left,
        /// Einzug vor dem Text / hinter dem Text / erste Zeile (pt; erste Zeile negativ = hängend).
        indent_left: f32 = 0.0,
        indent_right: f32 = 0.0,
        indent_first: f32 = 0.0,
        /// Abstand über / unter dem Absatz (pt).
        space_before: f32 = 0.0,
        space_after: f32 = 0.0,
        /// Keinen Abstand zwischen Absätzen derselben Vorlage einfügen.
        no_space_same: bool = false,
        line_spacing: LineSpacing = LineSpacing::Prop(1.0),
        /// Tabulatoren (sortiert nach Position).
        tabs: Vec<Tab> = Vec::new(),
        /// Absätze zusammenhalten (mit dem nächsten).
        keep_next: bool = false,
        /// Absatz nicht trennen.
        keep_together: bool = false,
        /// Schusterjungen-/Hurenkinderregelung: Mindestzeilen am Seitenende/-anfang (0 = aus).
        orphans: u8 = 2,
        widows: u8 = 2,
        break_before: Break = Break::None,
        break_after: Break = Break::None,
        /// Mit dem Umbruch davor diese Seitenvorlage beginnen.
        page_style: String = String::new(),
        /// Seitennummer neu beginnen mit … (nur zusammen mit `page_style`/Seitenumbruch; 0 = fortlaufend).
        page_number: u32 = 0,
        /// Automatische Silbentrennung.
        hyphenate: bool = false,
        /// Gliederungsebene 1..=10; 0 = Textkörper.
        outline_level: u8 = 0,
        /// Hintergrundfarbe; 0 = keine.
        bg: u32 = 0,
        /// Erweiterte Fläche (Verlauf, Bild, Muster, Schraffur, Transparenz); überschreibt `bg`, wenn gesetzt.
        fill: crate::ownwrite::fill::Fill = crate::ownwrite::fill::Fill::default(),
        borders: Borders = Borders::default(),
        drop_cap: DropCap = DropCap::default(),
        /// Listenvorlage (Name); leer = keine Liste.
        list: String = String::new(),
        // --- Satz (Zeilennummern, Blocksatz, Silbentrennung, Raster)
        /// Zeilen dieses Absatzes in der Zeilennummerierung mitzählen.
        line_count: bool = true,
        /// Zeilennummerierung an diesem Absatz neu beginnen mit … (0 = fortlaufend).
        line_restart: u32 = 0,
        /// Blocksatz: Ausrichtung der letzten Zeile (links, zentriert oder Blocksatz).
        align_last: Align = Align::Left,
        /// Blocksatz: einzelnes Wort in der letzten Zeile strecken.
        justify_single: bool = false,
        /// Silbentrennung: Mindestzeichen am Zeilenende / am Zeilenanfang, Mindestwortlänge.
        hyph_end: u8 = 2,
        hyph_start: u8 = 2,
        hyph_min_word: u8 = 5,
        /// Höchstens so viele Trennungen nacheinander (0 = beliebig viele).
        hyph_max: u8 = 0,
        /// Wörter in Großbuchstaben nicht trennen.
        hyph_no_caps: bool = false,
        /// Silbentrennzone (pt): bleibt am Zeilenende höchstens so viel Platz frei, wird nicht getrennt.
        hyph_zone: f32 = 0.0,
        /// Erste Zeile automatisch einziehen (um die Schriftgröße).
        indent_auto: bool = false,
        /// Registerhaltigkeit: Zeilen auf das Raster der Referenzvorlage der Seite setzen.
        register: bool = false,
        /// Am Textgitter der Seite ausrichten (falls eines eingeschaltet ist).
        snap_grid: bool = true,
        /// Gleiche Umrandung mit dem nächsten Absatz zu einem Kasten verbinden (Standard: ja).
        border_merge: bool = true,
        /// Text der Initiale (leer = die ersten Zeichen des Absatzes) und Zeichenvorlage dafür (leer = keine).
        drop_text: String = String::new(),
        drop_style: String = String::new(),
        /// Textrichtung (links nach rechts, rechts nach links oder aus der Umgebung).
        dir: TextDir = TextDir::Inherit,
    }
}

/// Zählweise von Listen, Seiten und Fußnoten.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NumKind {
    /// Keine Nummer.
    None,
    /// Aufzählungszeichen.
    Bullet(char),
    /// 1, 2, 3
    #[default]
    Arabic,
    /// A, B, C
    AlphaUpper,
    /// a, b, c
    AlphaLower,
    /// I, II, III
    RomanUpper,
    /// i, ii, iii
    RomanLower,
}

/// Was nach der Listennummer folgt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// Tabulator bis zum Texteinzug.
    #[default]
    Tab,
    Space,
    Nothing,
}

/// Eine Ebene einer Listenvorlage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListLevel {
    pub kind: NumKind,
    pub prefix: String,
    pub suffix: String,
    /// Wie viele Ebenen angezeigt werden (2 = „1.1“).
    pub show_levels: u8,
    pub start: u32,
    /// Zeichenvorlage für Nummer/Zeichen (leer = keine).
    pub char_style: String,
    /// Position der Nummer ab linkem Rand (pt).
    pub label_at: f32,
    /// Texteinzug ab linkem Rand (pt).
    pub text_at: f32,
    pub follow: Follow,
    /// Ausrichtung der Nummer an `label_at`.
    pub align: Align,
    /// Farbe der Nummer/des Zeichens (0 = wie Text) und Größe relativ zum Text in % (100 = gleich).
    pub color: u32,
    pub rel_size: f32,
    /// Bild als Aufzählungszeichen: Dateiname im Bildordner des Dokuments (leer = keines).
    pub image: String,
    /// Tabulatorposition ab linkem Rand (pt) bei `Follow::Tab`; 0 = Texteinzug.
    pub tab_at: f32,
}

impl Default for ListLevel {
    fn default() -> Self {
        ListLevel { kind: NumKind::Arabic, prefix: String::new(), suffix: ".".into(), show_levels: 1, start: 1, char_style: String::new(), label_at: 18.0, text_at: 36.0, follow: Follow::Tab, align: Align::Left, color: 0, rel_size: 100.0, image: String::new(), tab_at: 0.0 }
    }
}

/// Seitenlayout (welche Seiten die Vorlage belegt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageLayout {
    /// Rechts und links.
    #[default]
    Both,
    /// Gespiegelt (Innen-/Außenrand).
    Mirrored,
    OnlyRight,
    OnlyLeft,
}

/// Spalten einer Seite, eines Bereichs oder eines Rahmens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    pub n: u8,
    /// Abstand zwischen den Spalten (pt).
    pub gap: f32,
    /// Trennlinie.
    pub sep: Border,
    /// Eigene Spaltenbreiten als Anteile (leer = gleich breit).
    pub widths: Vec<f32>,
    /// Höhe der Trennlinie in % der Spaltenhöhe und ihre Lage (oben, mittig, unten).
    pub sep_h: f32,
    pub sep_pos: VAlign,
}

impl Columns {
    /// Senkrechter Bereich der Trennlinie innerhalb von `y0..y1` (Höhe in %, Lage oben/mittig/unten).
    pub fn sep_span(&self, y0: f32, y1: f32) -> (f32, f32) {
        let full = (y1 - y0).max(0.0);
        let h = full * if self.sep_h.is_finite() { self.sep_h.clamp(0.0, 100.0) } else { 100.0 } / 100.0;
        let top = match self.sep_pos {
            VAlign::Top => y0,
            VAlign::Center => y0 + (full - h) / 2.0,
            VAlign::Bottom => y1 - h,
        };
        (top, top + h)
    }
}

impl Default for Columns {
    fn default() -> Self {
        Columns { n: 1, gap: 14.2, sep: Border::NONE, widths: Vec::new(), sep_h: 100.0, sep_pos: VAlign::Top }
    }
}

/// Kopf- oder Fußzeile einer Seitenvorlage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeaderFooter {
    pub on: bool,
    /// Gleicher Inhalt auf linken und rechten Seiten.
    pub same_lr: bool,
    /// Gleicher Inhalt auf der ersten Seite.
    pub same_first: bool,
    /// Abstand zum Textbereich (pt).
    pub spacing: f32,
    /// Mindesthöhe (pt); wächst mit dem Inhalt, wenn `auto_height`.
    pub height: f32,
    pub auto_height: bool,
    pub margin_l: f32,
    pub margin_r: f32,
    /// Text: alle Seiten / linke Seiten / erste Seite (Story-IDs; 0 = keine).
    pub story: u32,
    pub story_left: u32,
    pub story_first: u32,
    pub bg: u32,
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    pub borders: Borders,
}

impl Default for HeaderFooter {
    fn default() -> Self {
        HeaderFooter { on: false, same_lr: true, same_first: true, spacing: 14.2, height: 14.2, auto_height: true, margin_l: 0.0, margin_r: 0.0, story: 0, story_left: 0, story_first: 0, bg: 0, fill: Default::default(), borders: Borders::default() }
    }
}

/// Fußnotenbereich einer Seite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FootnoteArea {
    /// Höchsthöhe (pt); 0 = so hoch wie die Seite.
    pub max_h: f32,
    /// Abstand zum Text (pt).
    pub gap: f32,
    /// Trennlinie: Dicke, Länge in % der Breite, Abstand zum Fußnotentext.
    pub sep: Border,
    pub sep_len: f32,
    pub sep_gap: f32,
    /// Lage der Trennlinie: links, zentriert, rechts.
    pub sep_align: Align,
}

impl Default for FootnoteArea {
    fn default() -> Self {
        FootnoteArea { max_h: 0.0, gap: 2.8, sep: Border::solid(0.5, 0xFF000000), sep_len: 25.0, sep_gap: 2.8, sep_align: Align::Left }
    }
}

/// Eigenschaften einer Seitenvorlage (Dialog „Seitenvorlage“). Nicht vererbt, deshalb ohne `Option`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageProps {
    pub w: f32,
    pub h: f32,
    pub ml: f32,
    pub mr: f32,
    pub mt: f32,
    pub mb: f32,
    /// Bundsteg (pt).
    pub gutter: f32,
    pub layout: PageLayout,
    /// Format der Seitennummern.
    pub num: NumKind,
    pub bg: u32,
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    pub borders: Borders,
    pub cols: Columns,
    pub header: HeaderFooter,
    pub footer: HeaderFooter,
    pub footnote: FootnoteArea,
    /// Registerhaltigkeit: an (gilt für Absätze mit `ParaProps::register`) und Referenzvorlage (Absatzvorlage, deren
    /// Zeilenhöhe den Abstand des Rasters bestimmt).
    pub register: bool,
    pub register_style: String,
    /// Textgitter.
    pub grid: TextGrid,
    /// Kategorie der Seitenvorlage (Verwalten-Karte).
    pub category: String,
    /// Lage des Bundstegs: links (bei gespiegelten Seiten innen) oder oben.
    pub gutter_pos: GutterPos,
    /// Textrichtung der Seite (Vorgabe für Absätze mit „aus der Umgebung“; `Inherit` = links nach rechts).
    #[serde(default)]
    pub dir: TextDir,
    /// Papierschacht des Druckers für Seiten dieser Vorlage (leer = Einstellung des Druckers); ODT, DOCX.
    pub tray: String,
    /// Einzug in den Drucker (z. B. Briefumschlag): Drehung der Seite in Grad (0, 90, 180, 270) und Versatz nach rechts
    /// bzw. unten in pt. Wirkt auf die Seitenlage im PDF und beim Drucken.
    pub feed_rot: u16,
    pub feed_dx: f32,
    pub feed_dy: f32,
}

/// Art des Textgitters einer Seitenvorlage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridMode {
    #[default]
    None,
    /// Nur Zeilen.
    Lines,
    /// Zeilen und Zeichen.
    Chars,
}

/// Textgitter einer Seitenvorlage: feste Zeilen je Seite (und Zeichen je Zeile).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextGrid {
    pub mode: GridMode,
    /// Zeilen je Seite und Zeichen je Zeile.
    pub lines: u16,
    pub chars: u16,
    /// Gitterlinien am Bildschirm anzeigen / mitdrucken.
    pub show: bool,
    pub print: bool,
    /// Farbe der Gitterlinien.
    pub color: u32,
}

impl Default for TextGrid {
    fn default() -> Self {
        TextGrid { mode: GridMode::None, lines: 44, chars: 40, show: true, print: false, color: 0xFFB0B0B0 }
    }
}

/// Lage des Bundstegs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GutterPos {
    /// Links (bei gespiegelten Seiten innen).
    #[default]
    Left,
    /// Oben.
    Top,
}

impl Default for PageProps {
    fn default() -> Self {
        // A4 hoch, 2 cm Rand
        PageProps { w: 595.28, h: 841.89, ml: 56.7, mr: 56.7, mt: 56.7, mb: 56.7, gutter: 0.0, layout: PageLayout::Both, num: NumKind::Arabic, bg: 0, fill: Default::default(), borders: Borders::default(), cols: Columns::default(), header: HeaderFooter::default(), footer: HeaderFooter::default(), footnote: FootnoteArea::default(), register: false, register_style: "Textkörper".into(), grid: TextGrid::default(), category: String::new(), gutter_pos: GutterPos::Left, dir: TextDir::Inherit, tray: String::new(), feed_rot: 0, feed_dx: 0.0, feed_dy: 0.0 }
    }
}

impl PageProps {
    /// Breite des Textbereichs.
    pub fn content_w(&self) -> f32 {
        let g = if self.gutter_pos == GutterPos::Left { self.gutter } else { 0.0 };
        (self.w - self.ml - self.mr - g).max(36.0)
    }
    pub fn landscape(&self) -> bool {
        self.w > self.h
    }
}

/// Senkrechte Ausrichtung in Zellen und Rahmen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// Ausrichtung einer Tabelle im Textbereich.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableAlign {
    /// Volle Breite (automatisch).
    #[default]
    Auto,
    Left,
    Center,
    Right,
    /// Von links: Abstand `margin_l`, Breite fest.
    FromLeft,
    /// Manuell: Abstände links und rechts.
    Manual,
}

/// Eigenschaften einer Tabelle (Dialog „Tabelleneigenschaften“).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableProps {
    pub name: String,
    pub align: TableAlign,
    /// Abstände: links, rechts, über, unter der Tabelle (pt).
    pub margin_l: f32,
    pub margin_r: f32,
    pub space_before: f32,
    pub space_after: f32,
    /// Anzahl Überschriftzeilen, die auf jeder Seite wiederholt werden.
    pub header_rows: u8,
    /// Tabelle darf über Seiten umbrechen.
    pub split: bool,
    /// Zeilen dürfen über Seiten umbrechen.
    pub row_split: bool,
    pub keep_next: bool,
    pub break_before: Break,
    /// Mit dem Umbruch davor diese Seitenvorlage beginnen (leer = keine).
    pub page_style: String,
    pub bg: u32,
    /// Benachbarte Umrandungen zusammenführen.
    pub collapse: bool,
    /// Name der Tabellenvorlage (AutoFormat); leer = keine.
    pub style: String,
}

impl Default for TableProps {
    fn default() -> Self {
        TableProps { name: String::new(), align: TableAlign::Auto, margin_l: 0.0, margin_r: 0.0, space_before: 0.0, space_after: 0.0, header_rows: 0, split: true, row_split: true, keep_next: false, break_before: Break::None, page_style: String::new(), bg: 0, collapse: true, style: String::new() }
    }
}

/// Eigenschaften einer Tabellenzelle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellProps {
    pub bg: u32,
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    pub l: Border,
    pub r: Border,
    pub t: Border,
    pub b: Border,
    /// Innenabstand: links, rechts, oben, unten (pt).
    pub pad: [f32; 4],
    pub valign: VAlign,
    /// Zelle schützen (nicht bearbeitbar).
    pub protect: bool,
    /// Zahlenformat/Formel der Zelle („=sum(<A1:B2>)“); leer = Text.
    pub formula: String,
    /// Zahlenformat der Zelle (Standard = keines).
    #[serde(default)]
    pub numfmt: super::numfmt::NumFmt,
    /// Zahlenwert der Zelle, wenn der Inhalt als Zahl/Datum erkannt wurde (Anzeige nach `numfmt`).
    #[serde(default)]
    pub val: Option<f64>,
    /// Textrichtung: 0 waagerecht, 90 / 270 gedreht (Grad gegen den Uhrzeigersinn).
    #[serde(default)]
    pub rot: u16,
    /// Waagerechte Textrichtung des Zellinhalts (rechts nach links / links nach rechts / aus der Umgebung).
    #[serde(default)]
    pub dir: TextDir,
}

impl Default for CellProps {
    fn default() -> Self {
        let b = Border::solid(0.5, 0xFF000000);
        CellProps { bg: 0, fill: Default::default(), l: b, r: b, t: b, b, pad: [2.8; 4], valign: VAlign::Top, protect: false, formula: String::new(), numfmt: Default::default(), val: None, rot: 0, dir: TextDir::Inherit }
    }
}

/// Zeilenhöhe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowHeight {
    /// Nach Inhalt.
    #[default]
    Auto,
    AtLeast(f32),
    Fixed(f32),
}

/// Verankerung eines Rahmens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Anchor {
    /// Als Zeichen in der Zeile.
    #[default]
    AsChar,
    /// Am Absatz.
    Para,
    /// Am Zeichen.
    Char,
    /// An der Seite (Seitennummer ab 1 in `Frame::page`).
    Page,
    /// Am Rahmen: Position bezieht sich auf den Textrahmen, in dem der Anker steht (sonst wie „Am Absatz“).
    Frame,
}

/// Textumlauf um einen Rahmen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wrap {
    /// Kein Umlauf: Text nur darüber und darunter.
    #[default]
    None,
    /// Text links vom Rahmen („Vor“).
    Before,
    /// Text rechts vom Rahmen („Hinter“).
    After,
    /// Beidseitig („Parallel“).
    Parallel,
    /// Dynamisch: die breitere Seite.
    Optimal,
    /// Durchlauf: Text läuft durch, Rahmen liegt darüber.
    Through,
}

/// Waagerechte Ausrichtung eines verankerten Rahmens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
    /// Abstand `x` von links.
    From,
}

/// Senkrechte Ausrichtung eines verankerten Rahmens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlignF {
    #[default]
    Top,
    Center,
    Bottom,
    /// Abstand `y` von oben.
    From,
}

/// Bezugsfläche für die Rahmenposition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelTo {
    /// Absatzbereich (Textbreite des Absatzes) bzw. Absatzoberkante.
    #[default]
    Para,
    /// Seitentextbereich (ohne Ränder).
    PageText,
    /// Ganze Seite.
    Page,
    /// Zeichen/Zeile der Verankerung.
    Char,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_common_unset() {
        let mut a = CharProps { bold: Some(true), size: Some(12.0), ..Default::default() };
        let b = CharProps { size: Some(14.0), italic: Some(true), ..Default::default() };
        a.apply(&b);
        assert_eq!((a.bold, a.size, a.italic), (Some(true), Some(14.0), Some(true)));
        let mut c = a.clone();
        c.common(&CharProps { bold: Some(true), size: Some(10.0), ..Default::default() });
        assert_eq!((c.bold, c.size, c.italic), (Some(true), None, None));
        a.unset(&CharProps { bold: Some(false), ..Default::default() });
        assert!(a.bold.is_none() && !a.is_empty());
        let j = serde_json::to_string(&CharProps { bold: Some(true), ..Default::default() }).unwrap();
        assert_eq!(j, "{\"bold\":true}");
    }
}
