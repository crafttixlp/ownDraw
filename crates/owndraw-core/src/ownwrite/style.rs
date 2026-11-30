//! Formatvorlagen: Absatz-, Zeichen-, Seiten-, Listen-, Rahmen- und Tabellenvorlagen mit Vererbung.
//!
//! Absatz- und Zeichenvorlagen erben über `parent`; aufgelöst wird mit [`StyleSheet::para_fmt`] und
//! [`StyleSheet::char_fmt`]. Die Namen der mitgelieferten Vorlagen folgen den üblichen deutschen Vorlagennamen.

use super::model::{Attr, Para};
use super::props::*;
use serde::{Deserialize, Serialize};

/// Schriftnamen der eingebauten Schriften.
pub const SERIF: &str = "OwnDraw Serif";
pub const SANS: &str = "OwnDraw Sans";
pub const MONO: &str = "OwnDraw Mono";

/// Gruppe einer Absatzvorlage (Filter in der Seitenleiste).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StyleCat {
    #[default]
    Text,
    Chapter,
    List,
    Index,
    Special,
    Html,
    Custom,
}

impl StyleCat {
    pub fn label(self) -> &'static str {
        match self {
            StyleCat::Text => "Textvorlagen",
            StyleCat::Chapter => "Kapitelvorlagen",
            StyleCat::List => "Listenvorlagen",
            StyleCat::Index => "Verzeichnisvorlagen",
            StyleCat::Special => "Sondervorlagen",
            StyleCat::Html => "HTML-Vorlagen",
            StyleCat::Custom => "Benutzervorlagen",
        }
    }
}

/// Absatzvorlage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParaStyle {
    pub name: String,
    /// Verknüpft mit (erbt von); leer = Grundwerte.
    pub parent: String,
    /// Folgevorlage (nach Enter); leer = dieselbe.
    pub next: String,
    pub c: CharProps,
    pub p: ParaProps,
    pub cat: StyleCat,
    /// Vom Benutzer angelegt (löschbar).
    pub user: bool,
    pub hidden: bool,
    /// „Automatisch aktualisieren“: direkte Formatierung eines Absatzes dieser Vorlage wird zur Vorlage.
    #[serde(skip_serializing_if = "is_false_b")]
    pub auto_update: bool,
    /// Bedingte Vorlage (Karte „Bedingung“): Wirkt der Absatz in einem dieser Zusammenhänge, gilt statt dessen die
    /// genannte Vorlage (die erste passende Bedingung gewinnt).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conds: Vec<StyleCond>,
}

fn is_false_b(b: &bool) -> bool {
    !*b
}

/// Zusammenhang, in dem eine bedingte Absatzvorlage greift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CondCtx {
    Table,
    Header,
    Footer,
    Footnote,
    Frame,
    Section,
    /// Gliederungsebene 1..=10 (Wert in [`StyleCond::level`]).
    Outline,
    /// Aufzählung/Nummerierung (Liste).
    List,
}

impl CondCtx {
    pub const ALL: [CondCtx; 8] = [CondCtx::Table, CondCtx::Header, CondCtx::Footer, CondCtx::Footnote, CondCtx::Frame, CondCtx::Section, CondCtx::Outline, CondCtx::List];
    pub fn label(self) -> &'static str {
        match self {
            CondCtx::Table => "Tabelle",
            CondCtx::Header => "Kopfzeile",
            CondCtx::Footer => "Fußzeile",
            CondCtx::Footnote => "Fußnote",
            CondCtx::Frame => "Rahmen",
            CondCtx::Section => "Bereich",
            CondCtx::Outline => "Gliederungsebene",
            CondCtx::List => "Liste",
        }
    }
}

/// Eine Bedingung: Zusammenhang (bei Gliederungsebene mit Ebene 1..=10) → Absatzvorlage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleCond {
    pub ctx: CondCtx,
    pub level: u8,
    pub style: String,
}

impl Default for StyleCond {
    fn default() -> Self {
        StyleCond { ctx: CondCtx::Table, level: 1, style: String::new() }
    }
}

/// Zeichenvorlage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharStyle {
    pub name: String,
    pub parent: String,
    pub c: CharProps,
    pub user: bool,
    pub hidden: bool,
    /// „Automatisch aktualisieren“: direkte Formatierung von Text mit dieser Vorlage wird zur Vorlage.
    #[serde(skip_serializing_if = "is_false_b")]
    pub auto_update: bool,
}

/// Seitenvorlage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageStyle {
    pub name: String,
    /// Folgevorlage (nächste Seite); leer = dieselbe.
    pub next: String,
    pub p: PageProps,
    pub user: bool,
    pub hidden: bool,
}

/// Listenvorlage mit 10 Ebenen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListStyle {
    pub name: String,
    pub levels: Vec<ListLevel>,
    pub user: bool,
    pub hidden: bool,
}

impl ListStyle {
    pub fn level(&self, l: u8) -> ListLevel {
        self.levels.get(l as usize).or(self.levels.last()).cloned().unwrap_or_default()
    }
}

/// Rahmenvorlage: Vorgaben für neue Rahmen dieser Art.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameStyle {
    pub name: String,
    pub anchor: Anchor,
    pub wrap: Wrap,
    pub halign: HAlign,
    pub valign: VAlignF,
    pub margin: [f32; 4],
    pub borders: Borders,
    pub bg: u32,
    pub user: bool,
    /// Abstand vom Bezug (bei „Von links“ / „Von oben“).
    #[serde(skip_serializing_if = "is_zero_f")]
    pub x: f32,
    #[serde(skip_serializing_if = "is_zero_f")]
    pub y: f32,
    /// Verknüpft mit (erbt von); leer = eigenständig.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub parent: String,
    /// Bei verknüpften Vorlagen: welche Werte die Vorlage selbst setzt (`FS_ANCHOR` …); der Rest kommt von der Elternvorlage.
    #[serde(skip_serializing_if = "is_zero_u16")]
    pub own: u16,
    /// Aus der Liste ausgeblendet.
    #[serde(skip_serializing_if = "is_false_b")]
    pub hidden: bool,
    /// Erweiterte Fläche (Verlauf, Bild, Muster, Schraffur); ersetzt `bg`, wenn gesetzt.
    #[serde(skip_serializing_if = "crate::ownwrite::fill::Fill::is_none")]
    pub fill: crate::ownwrite::fill::Fill,
    /// Transparenz der Fläche in Prozent (0 = deckend).
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub transparency: u8,
    /// Breite und Höhe: Art (unverändert, absolut, relativ, automatisch) und Wert (pt bzw. Prozent).
    #[serde(skip_serializing_if = "SizeMode::is_keep")]
    pub w_mode: SizeMode,
    #[serde(skip_serializing_if = "is_zero_f")]
    pub w: f32,
    #[serde(skip_serializing_if = "SizeMode::is_keep")]
    pub h_mode: SizeMode,
    #[serde(skip_serializing_if = "is_zero_f")]
    pub h: f32,
}

/// Art einer Größenangabe der Rahmenvorlage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SizeMode {
    /// Die Vorlage bestimmt die Größe nicht.
    #[default]
    Keep,
    /// Feste Größe in pt.
    Abs,
    /// Prozent der Breite bzw. Höhe des Textbereichs.
    Rel,
    /// Automatisch: die Höhe richtet sich nach dem Inhalt (bei der Breite wie „unverändert“).
    Auto,
}

impl SizeMode {
    pub fn is_keep(&self) -> bool {
        *self == SizeMode::Keep
    }
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn from_code(c: u8) -> SizeMode {
        match c {
            1 => SizeMode::Abs,
            2 => SizeMode::Rel,
            3 => SizeMode::Auto,
            _ => SizeMode::Keep,
        }
    }
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

impl FrameStyle {
    /// Größe, die die Vorlage vorgibt: Breite und Höhe in pt (`None` = unverändert) und ob die Höhe automatisch ist.
    /// `tw`/`th` sind Breite und Höhe des Textbereichs für relative Angaben.
    pub fn size_for(&self, tw: f32, th: f32) -> (Option<f32>, Option<f32>, bool) {
        let one = |m: SizeMode, v: f32, base: f32| -> Option<f32> {
            let v = if v.is_finite() { v } else { 0.0 };
            match m {
                SizeMode::Abs if v > 0.0 => Some(v.clamp(1.0, 5000.0)),
                SizeMode::Rel if v > 0.0 && base > 0.0 => Some((base * v / 100.0).clamp(1.0, 5000.0)),
                _ => None,
            }
        };
        (one(self.w_mode, self.w, tw), one(self.h_mode, self.h, th), self.h_mode == SizeMode::Auto)
    }
    /// Deckkraft (0..=255) aus der Transparenz.
    pub fn opacity(&self) -> u8 {
        (255.0 - self.transparency.min(100) as f32 * 2.55).round().clamp(0.0, 255.0) as u8
    }
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

/// Bits von [`FrameStyle::own`].
pub const FS_ANCHOR: u16 = 1;
pub const FS_WRAP: u16 = 2;
pub const FS_HALIGN: u16 = 4;
pub const FS_VALIGN: u16 = 8;
pub const FS_MARGIN: u16 = 16;
pub const FS_BORDERS: u16 = 32;
pub const FS_BG: u16 = 64;
pub const FS_POS: u16 = 128;
pub const FS_FILL: u16 = 256;
pub const FS_TRANS: u16 = 512;
pub const FS_SIZE: u16 = 1024;
pub const FS_ALL: u16 = 2047;

/// Format eines Tabellenteils in einer Tabellenvorlage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellFmt {
    pub bg: u32,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<Border>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<Border>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub l: Option<Border>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<Border>,
    /// Zahlenformat der Zellen dieses Teils (AutoFormat-Schalter „Zahlenformat“).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num: Option<super::numfmt::NumFmt>,
    /// Schriftart der Zellen dieses Teils (leer = nicht ändern) und Größe in pt (0 = nicht ändern).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    #[serde(skip_serializing_if = "is_zero_f")]
    pub size: f32,
}

fn is_zero_f(v: &f32) -> bool {
    *v == 0.0
}

/// Tabellenvorlage (AutoFormat): Formate für Kopfzeile, Fußzeile, erste/letzte Spalte, gerade/ungerade Zeilen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableStyle {
    pub name: String,
    pub body: CellFmt,
    pub head: CellFmt,
    pub foot: Option<CellFmt>,
    pub first_col: Option<CellFmt>,
    pub last_col: Option<CellFmt>,
    /// Jede zweite Zeile.
    pub even: Option<CellFmt>,
    pub user: bool,
}

/// Alle Formatvorlagen eines Dokuments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleSheet {
    pub para: Vec<ParaStyle>,
    pub chr: Vec<CharStyle>,
    pub page: Vec<PageStyle>,
    pub list: Vec<ListStyle>,
    pub frame: Vec<FrameStyle>,
    pub table: Vec<TableStyle>,
}

impl Default for StyleSheet {
    fn default() -> Self {
        builtin()
    }
}

/// Voll aufgelöstes Zeichenformat samt Zusatzattributen eines Textstücks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Resolved {
    pub c: CharFmt,
    pub link: bool,
}

impl StyleSheet {
    pub fn para_style(&self, name: &str) -> Option<&ParaStyle> {
        self.para.iter().find(|s| s.name == name)
    }
    pub fn char_style(&self, name: &str) -> Option<&CharStyle> {
        self.chr.iter().find(|s| s.name == name)
    }
    pub fn page_style(&self, name: &str) -> Option<&PageStyle> {
        self.page.iter().find(|s| s.name == name)
    }
    pub fn page_style_mut(&mut self, name: &str) -> Option<&mut PageStyle> {
        self.page.iter_mut().find(|s| s.name == name)
    }
    pub fn list_style(&self, name: &str) -> Option<&ListStyle> {
        self.list.iter().find(|s| s.name == name)
    }
    pub fn table_style(&self, name: &str) -> Option<&TableStyle> {
        self.table.iter().find(|s| s.name == name)
    }
    pub fn frame_style(&self, name: &str) -> Option<&FrameStyle> {
        self.frame.iter().find(|s| s.name == name)
    }
    /// Rahmenvorlage mit den geerbten Werten der Elternvorlagen (Zyklen werden abgebrochen).
    pub fn frame_style_resolved(&self, name: &str) -> Option<FrameStyle> {
        let mut chain: Vec<&FrameStyle> = Vec::new();
        let mut cur = self.frame_style(name)?;
        loop {
            chain.push(cur);
            if cur.parent.is_empty() || chain.len() > 20 {
                break;
            }
            match self.frame_style(&cur.parent) {
                Some(p) if !chain.iter().any(|c| c.name == p.name) => cur = p,
                _ => break,
            }
        }
        chain.reverse();
        let mut out = chain[0].clone();
        for s in &chain[1..] {
            if s.own & FS_ANCHOR != 0 {
                out.anchor = s.anchor;
            }
            if s.own & FS_WRAP != 0 {
                out.wrap = s.wrap;
            }
            if s.own & FS_HALIGN != 0 {
                out.halign = s.halign;
            }
            if s.own & FS_VALIGN != 0 {
                out.valign = s.valign;
            }
            if s.own & FS_MARGIN != 0 {
                out.margin = s.margin;
            }
            if s.own & FS_BORDERS != 0 {
                out.borders = s.borders;
            }
            if s.own & FS_BG != 0 {
                out.bg = s.bg;
            }
            if s.own & FS_FILL != 0 {
                out.fill = s.fill.clone();
            }
            if s.own & FS_TRANS != 0 {
                out.transparency = s.transparency;
            }
            if s.own & FS_SIZE != 0 {
                (out.w_mode, out.w, out.h_mode, out.h) = (s.w_mode, s.w, s.h_mode, s.h);
            }
            if s.own & FS_POS != 0 {
                out.x = s.x;
                out.y = s.y;
            }
        }
        let leaf = chain[chain.len() - 1];
        out.name = leaf.name.clone();
        out.parent = leaf.parent.clone();
        out.own = leaf.own;
        out.user = leaf.user;
        out.hidden = leaf.hidden;
        Some(out)
    }
    /// Seitenvorlage oder – falls unbekannt – „Standard“ bzw. Grundwerte.
    pub fn page_or_default(&self, name: &str) -> PageStyle {
        self.page_style(name).or_else(|| self.page_style("Standard")).cloned().unwrap_or_else(|| PageStyle { name: "Standard".into(), ..Default::default() })
    }
    /// Kette der Absatzvorlagen von der Wurzel bis `name` (Zyklen werden abgebrochen).
    fn para_chain(&self, name: &str) -> Vec<&ParaStyle> {
        let mut v = Vec::new();
        let mut cur = name;
        while let Some(s) = self.para_style(cur) {
            if v.len() > 32 || v.iter().any(|x: &&ParaStyle| x.name == s.name) {
                break;
            }
            v.push(s);
            if s.parent.is_empty() {
                break;
            }
            cur = &s.parent;
        }
        v.reverse();
        v
    }
    fn char_chain(&self, name: &str) -> Vec<&CharStyle> {
        let mut v = Vec::new();
        let mut cur = name;
        while let Some(s) = self.char_style(cur) {
            if v.len() > 32 || v.iter().any(|x: &&CharStyle| x.name == s.name) {
                break;
            }
            v.push(s);
            if s.parent.is_empty() {
                break;
            }
            cur = &s.parent;
        }
        v.reverse();
        v
    }
    /// Absatzformat einer Vorlage (ohne direkte Formatierung).
    pub fn para_style_fmt(&self, name: &str) -> ParaFmt {
        let mut f = ParaFmt::default();
        for s in self.para_chain(name) {
            f.apply(&s.p);
        }
        f
    }
    /// Zeichenformat einer Absatzvorlage (ohne direkte Formatierung).
    pub fn para_style_char(&self, name: &str) -> CharFmt {
        let mut f = CharFmt::default();
        for s in self.para_chain(name) {
            f.apply(&s.c);
        }
        f
    }
    /// Zeicheneigenschaften, die eine Zeichenvorlage setzt (samt Eltern).
    pub fn char_style_props(&self, name: &str) -> CharProps {
        let mut p = CharProps::default();
        for s in self.char_chain(name) {
            p.apply(&s.c);
        }
        p
    }
    /// Voll aufgelöstes Absatzformat: Vorlage + direkte Formatierung.
    pub fn para_fmt(&self, para: &Para) -> ParaFmt {
        let mut f = self.para_style_fmt(&para.style);
        f.apply(&para.p);
        f
    }
    /// Voll aufgelöstes Zeichenformat: Absatzvorlage → Zeichenvorlage → direkte Formatierung.
    pub fn char_fmt(&self, para_style: &str, a: &Attr) -> CharFmt {
        let mut f = self.para_style_char(para_style);
        self.char_over(&mut f, a);
        f
    }
    /// Wie [`Self::char_fmt`], wenn das Zeichenformat der Absatzvorlage schon bekannt ist (schneller im Satz).
    pub fn char_over(&self, base: &mut CharFmt, a: &Attr) {
        if !a.link.is_empty() {
            base.apply(&self.char_style_props("Internetverknüpfung"));
        }
        if !a.cs.is_empty() {
            base.apply(&self.char_style_props(&a.cs));
        }
        base.apply(&a.p);
    }
    /// Folgevorlage nach Enter.
    pub fn next_para_style(&self, name: &str) -> String {
        match self.para_style(name) {
            Some(s) if !s.next.is_empty() => s.next.clone(),
            _ => name.to_string(),
        }
    }
    /// Gliederungsebene einer Absatzvorlage (0 = Textkörper).
    pub fn outline_level(&self, para: &Para) -> u8 {
        self.para_fmt(para).outline_level
    }
    /// Ergänzt fehlende mitgelieferte Vorlagen (nach dem Laden; vorhandene bleiben unverändert).
    pub fn ensure_defaults(&mut self) {
        let b = builtin();
        for s in b.para {
            if self.para_style(&s.name).is_none() {
                self.para.push(s);
            }
        }
        for s in b.chr {
            if self.char_style(&s.name).is_none() {
                self.chr.push(s);
            }
        }
        for s in b.page {
            if self.page_style(&s.name).is_none() {
                self.page.push(s);
            }
        }
        for s in b.list {
            if self.list_style(&s.name).is_none() {
                self.list.push(s);
            }
        }
        for s in b.frame {
            if self.frame_style(&s.name).is_none() {
                self.frame.push(s);
            }
        }
        for s in b.table {
            if self.table_style(&s.name).is_none() {
                self.table.push(s);
            }
        }
    }
    /// Freier Name „Basis“, „Basis 2“ … für eine neue Vorlage.
    pub fn free_name(&self, base: &str, taken: &dyn Fn(&str) -> bool) -> String {
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
    }
}

/// Namen der mitgelieferten Listenvorlagen für die Knöpfe der Symbolleiste.
pub const LIST_BULLET: &str = "Aufzählung •";
pub const LIST_NUMBER: &str = "Nummerierung 123";
/// Listenvorlage der Kapitelnummerierung.
pub const LIST_OUTLINE: &str = "Kapitelnummerierung";

const CM: f32 = 28.3465;

fn ps(name: &str, parent: &str, next: &str, cat: StyleCat, c: CharProps, p: ParaProps) -> ParaStyle {
    ParaStyle { name: name.into(), parent: parent.into(), next: next.into(), c, p, cat, user: false, hidden: false, auto_update: false, conds: Vec::new() }
}

fn cs(name: &str, c: CharProps) -> CharStyle {
    CharStyle { name: name.into(), parent: String::new(), c, user: false, hidden: false, auto_update: false }
}

fn list(name: &str, f: &dyn Fn(u8) -> ListLevel) -> ListStyle {
    ListStyle { name: name.into(), levels: (0..10).map(f).collect(), user: false, hidden: false }
}

fn lvl(kind: NumKind, suffix: &str, l: u8) -> ListLevel {
    let step = 0.635 * CM;
    ListLevel { kind, prefix: String::new(), suffix: suffix.into(), show_levels: 1, start: 1, char_style: String::new(), label_at: step * (l as f32 + 1.0), text_at: step * (l as f32 + 2.0), follow: Follow::Tab, align: Align::Left, ..Default::default() }
}

/// Die mitgelieferten Vorlagen.
pub fn builtin() -> StyleSheet {
    let c0 = CharProps::default;
    let p0 = ParaProps::default;
    let mut para = vec![
        ps("Standard", "", "", StyleCat::Text, CharProps { font: Some(SERIF.into()), size: Some(12.0), lang: Some(String::new()), ..c0() }, ParaProps { orphans: Some(2), widows: Some(2), ..p0() }),
        ps("Textkörper", "Standard", "", StyleCat::Text, c0(), ParaProps { space_after: Some(7.0), line_spacing: Some(LineSpacing::Prop(1.15)), ..p0() }),
        ps("Textkörper Einrückung", "Textkörper", "", StyleCat::Text, c0(), ParaProps { indent_first: Some(0.5 * CM), ..p0() }),
        ps("Textkörper Einzug", "Textkörper", "", StyleCat::Text, c0(), ParaProps { indent_left: Some(0.5 * CM), ..p0() }),
        ps("Hängender Einzug", "Textkörper", "", StyleCat::Text, c0(), ParaProps { indent_left: Some(1.0 * CM), indent_first: Some(-0.5 * CM), ..p0() }),
        ps("Grußformel", "Standard", "", StyleCat::Text, c0(), p0()),
        ps("Unterschrift", "Standard", "", StyleCat::Text, c0(), p0()),
        ps("Marginalie", "Textkörper", "", StyleCat::Text, c0(), ParaProps { indent_left: Some(4.0 * CM), ..p0() }),
        ps("Überschrift", "Standard", "Textkörper", StyleCat::Chapter, CharProps { font: Some(SANS.into()), size: Some(14.0), ..c0() }, ParaProps { space_before: Some(12.0), space_after: Some(6.0), keep_next: Some(true), ..p0() }),
        ps("Titel", "Überschrift", "Textkörper", StyleCat::Chapter, CharProps { size: Some(28.0), bold: Some(true), ..c0() }, ParaProps { align: Some(Align::Center), ..p0() }),
        ps("Untertitel", "Überschrift", "Textkörper", StyleCat::Chapter, CharProps { size: Some(18.0), ..c0() }, ParaProps { align: Some(Align::Center), space_before: Some(3.0), space_after: Some(6.0), ..p0() }),
        ps("Zitat", "Standard", "", StyleCat::Text, c0(), ParaProps { indent_left: Some(1.0 * CM), indent_right: Some(1.0 * CM), space_after: Some(14.0), ..p0() }),
        ps("Vorformatierter Text", "Standard", "", StyleCat::Html, CharProps { font: Some(MONO.into()), size: Some(10.0), ..c0() }, p0()),
        ps("Horizontale Linie", "Standard", "Textkörper", StyleCat::Html, CharProps { size: Some(6.0), ..c0() }, ParaProps { space_after: Some(14.0), borders: Some(Borders { b: Border { w: 1.0, style: BorderStyle::Double, color: 0xFF808080 }, ..Borders::default() }), ..p0() }),
        ps("Liste", "Textkörper", "", StyleCat::List, c0(), p0()),
        ps("Kopf- und Fußzeile", "Standard", "", StyleCat::Special, c0(), ParaProps { tabs: Some(vec![Tab { pos: 8.5 * CM, kind: TabKind::Center, fill: None, dec: None }, Tab { pos: 17.0 * CM, kind: TabKind::Right, fill: None, dec: None }]), ..p0() }),
        ps("Kopfzeile", "Kopf- und Fußzeile", "", StyleCat::Special, c0(), p0()),
        ps("Fußzeile", "Kopf- und Fußzeile", "", StyleCat::Special, c0(), p0()),
        ps("Fußnote", "Standard", "", StyleCat::Special, CharProps { size: Some(10.0), ..c0() }, ParaProps { indent_left: Some(0.6 * CM), indent_first: Some(-0.6 * CM), ..p0() }),
        ps("Endnote", "Standard", "", StyleCat::Special, CharProps { size: Some(10.0), ..c0() }, ParaProps { indent_left: Some(0.6 * CM), indent_first: Some(-0.6 * CM), ..p0() }),
        ps("Kommentar", "Standard", "", StyleCat::Special, CharProps { size: Some(10.0), ..c0() }, p0()),
        ps("Beschriftung", "Standard", "", StyleCat::Special, CharProps { size: Some(12.0), italic: Some(true), ..c0() }, ParaProps { space_before: Some(6.0), space_after: Some(6.0), ..p0() }),
        ps("Abbildung", "Beschriftung", "", StyleCat::Special, c0(), p0()),
        ps("Tabelle", "Beschriftung", "", StyleCat::Special, c0(), p0()),
        ps("Zeichnung", "Beschriftung", "", StyleCat::Special, c0(), p0()),
        ps("Text", "Beschriftung", "", StyleCat::Special, c0(), p0()),
        ps("Tabelleninhalt", "Standard", "", StyleCat::Special, c0(), p0()),
        ps("Tabellenüberschrift", "Tabelleninhalt", "", StyleCat::Special, CharProps { bold: Some(true), ..c0() }, ParaProps { align: Some(Align::Center), ..p0() }),
        ps("Rahmeninhalt", "Standard", "", StyleCat::Special, c0(), p0()),
        ps("Absender", "Standard", "", StyleCat::Special, c0(), ParaProps { space_after: Some(3.0), ..p0() }),
        ps("Empfänger", "Standard", "", StyleCat::Special, c0(), ParaProps { space_after: Some(3.0), ..p0() }),
        ps("Verzeichnis", "Standard", "", StyleCat::Index, c0(), p0()),
        ps("Inhaltsverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Stichwortverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Stichwortverzeichnis 1", "Verzeichnis", "", StyleCat::Index, c0(), p0()),
        ps("Stichwortverzeichnis Trenner", "Verzeichnis", "", StyleCat::Index, CharProps { bold: Some(true), ..c0() }, ParaProps { space_before: Some(6.0), ..p0() }),
        ps("Abbildungsverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Abbildungsverzeichnis 1", "Verzeichnis", "", StyleCat::Index, c0(), ParaProps { tabs: Some(vec![Tab { pos: 17.0 * CM, kind: TabKind::Right, fill: Some('.'), dec: None }]), ..p0() }),
        ps("Tabellenverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Tabellenverzeichnis 1", "Verzeichnis", "", StyleCat::Index, c0(), ParaProps { tabs: Some(vec![Tab { pos: 17.0 * CM, kind: TabKind::Right, fill: Some('.'), dec: None }]), ..p0() }),
        ps("Literaturverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Literaturverzeichnis 1", "Verzeichnis", "", StyleCat::Index, c0(), ParaProps { indent_left: Some(1.0 * CM), indent_first: Some(-1.0 * CM), space_after: Some(4.0), ..p0() }),
        ps("Benutzerverzeichnis Überschrift", "Überschrift", "", StyleCat::Index, CharProps { size: Some(16.0), bold: Some(true), ..c0() }, p0()),
        ps("Benutzerverzeichnis 1", "Verzeichnis", "", StyleCat::Index, c0(), ParaProps { tabs: Some(vec![Tab { pos: 17.0 * CM, kind: TabKind::Right, fill: Some('.'), dec: None }]), ..p0() }),
    ];
    // Überschrift 1–10
    let hsize = [18.0, 16.0, 14.0, 13.0, 12.0, 11.0, 11.0, 10.5, 10.5, 10.5];
    for i in 1..=10u8 {
        let n = i as usize - 1;
        para.push(ps(
            &format!("Überschrift {i}"),
            "Überschrift",
            "Textkörper",
            StyleCat::Chapter,
            CharProps { size: Some(hsize[n]), bold: Some(true), italic: if matches!(i, 4 | 6 | 8 | 10) { Some(true) } else { None }, ..c0() },
            ParaProps { outline_level: Some(i), space_before: Some(if i == 1 { 12.0 } else if i == 2 { 10.0 } else { 7.0 }), space_after: Some(if i < 3 { 6.0 } else { 4.0 }), ..p0() },
        ));
        para.push(ps(
            &format!("Inhaltsverzeichnis {i}"),
            "Verzeichnis",
            "",
            StyleCat::Index,
            c0(),
            ParaProps { indent_left: Some(0.499 * CM * n as f32), tabs: Some(vec![Tab { pos: 17.0 * CM, kind: TabKind::Right, fill: Some('.'), dec: None }]), ..p0() },
        ));
    }
    let chr = vec![
        cs("Betont", CharProps { italic: Some(true), ..c0() }),
        cs("Stark betont", CharProps { bold: Some(true), ..c0() }),
        cs("Zitat", CharProps { italic: Some(true), ..c0() }),
        cs("Quelltext", CharProps { font: Some(MONO.into()), ..c0() }),
        cs("Beispiel", CharProps { font: Some(MONO.into()), ..c0() }),
        cs("Tastatureingabe", CharProps { font: Some(MONO.into()), ..c0() }),
        cs("Variable", CharProps { italic: Some(true), ..c0() }),
        cs("Definition", CharProps::default()),
        cs("Internetverknüpfung", CharProps { color: Some(0xFF000080), underline: Some(LineKind::Single), ..c0() }),
        cs("Besuchte Internetverknüpfung", CharProps { color: Some(0xFF800000), underline: Some(LineKind::Single), ..c0() }),
        cs("Fußnotenzeichen", CharProps::default()),
        cs("Fußnotenanker", CharProps { pos: Some(VPos::Sup), ..c0() }),
        cs("Endnotenzeichen", CharProps::default()),
        cs("Endnotenanker", CharProps { pos: Some(VPos::Sup), ..c0() }),
        cs("Seitennummer", CharProps::default()),
        cs("Nummerierungszeichen", CharProps::default()),
        cs("Aufzählungszeichen", CharProps { font: Some(SANS.into()), ..c0() }),
        cs("Zeilennummerierung", CharProps { size: Some(8.0), color: Some(0xFF808080), ..c0() }),
        cs("Platzhalter", CharProps { color: Some(0xFF008080), underline: Some(LineKind::Dotted), caps: Some(Caps::Small), ..c0() }),
        cs("Stichwortverzeichnis Haupteintrag", CharProps { bold: Some(true), ..c0() }),
        cs("Verzeichnissprung", CharProps::default()),
        cs("Initialen", CharProps::default()),
    ];
    let pg = |name: &str, next: &str, f: &dyn Fn(&mut PageProps)| {
        let mut p = PageProps::default();
        f(&mut p);
        PageStyle { name: name.into(), next: next.into(), p, user: false, hidden: false }
    };
    let page = vec![
        pg("Standard", "", &|_| {}),
        pg("Erste Seite", "Standard", &|_| {}),
        pg("Linke Seite", "Rechte Seite", &|p| p.layout = PageLayout::OnlyLeft),
        pg("Rechte Seite", "Linke Seite", &|p| p.layout = PageLayout::OnlyRight),
        pg("Querformat", "", &|p| {
            std::mem::swap(&mut p.w, &mut p.h);
        }),
        pg("Umschlag", "", &|p| {
            // DIN lang quer
            p.w = 22.0 * CM;
            p.h = 11.0 * CM;
            p.ml = 0.0;
            p.mr = 0.0;
            p.mt = 0.0;
            p.mb = 0.0;
        }),
        pg("Verzeichnis", "Standard", &|_| {}),
        pg("Fußnote", "", &|_| {}),
        pg("Endnote", "", &|_| {}),
        pg("HTML", "", &|p| {
            p.ml = CM;
            p.mr = CM;
            p.mt = CM;
            p.mb = CM;
        }),
    ];
    let bullets = ['•', '◦', '▪'];
    let list = vec![
        list(LIST_BULLET, &|l| ListLevel { char_style: "Aufzählungszeichen".into(), ..lvl(NumKind::Bullet(bullets[l as usize % 3]), "", l) }),
        list("Aufzählung –", &|l| ListLevel { char_style: "Aufzählungszeichen".into(), ..lvl(NumKind::Bullet('–'), "", l) }),
        list("Aufzählung ▪", &|l| ListLevel { char_style: "Aufzählungszeichen".into(), ..lvl(NumKind::Bullet('▪'), "", l) }),
        list("Aufzählung →", &|l| ListLevel { char_style: "Aufzählungszeichen".into(), ..lvl(NumKind::Bullet('→'), "", l) }),
        list(LIST_NUMBER, &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::Arabic, ".", l) }),
        list("Nummerierung 1)", &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::Arabic, ")", l) }),
        list("Nummerierung ABC", &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::AlphaUpper, ".", l) }),
        list("Nummerierung abc", &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::AlphaLower, ")", l) }),
        list("Nummerierung IVX", &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::RomanUpper, ".", l) }),
        list("Nummerierung ivx", &|l| ListLevel { char_style: "Nummerierungszeichen".into(), ..lvl(NumKind::RomanLower, ".", l) }),
        list("Gliederung 1.1.1", &|l| ListLevel { show_levels: l + 1, ..lvl(NumKind::Arabic, "", l) }),
        list(LIST_OUTLINE, &|l| ListLevel { show_levels: l + 1, label_at: 0.0, text_at: 0.0, follow: Follow::Space, ..lvl(NumKind::Arabic, "", l) }),
    ];
    let fr = |name: &str, anchor: Anchor, wrap: Wrap, halign: HAlign| FrameStyle { name: name.into(), anchor, wrap, halign, valign: VAlignF::Top, margin: [0.0; 4], borders: Borders::default(), bg: 0, user: false, x: 0.0, y: 0.0, parent: String::new(), own: 0, hidden: false, ..Default::default() };
    let frame = vec![
        FrameStyle { borders: Borders::all(Border::solid(0.5, 0xFF000000), 4.25), margin: [5.67; 4], ..fr("Rahmen", Anchor::Para, Wrap::Parallel, HAlign::Center) },
        fr("Bild", Anchor::Para, Wrap::None, HAlign::Center),
        fr("OLE", Anchor::Para, Wrap::None, HAlign::Center),
        fr("Formel", Anchor::AsChar, Wrap::None, HAlign::Left),
        fr("Marginalie", Anchor::Para, Wrap::Parallel, HAlign::Left),
        fr("Wasserzeichen", Anchor::Para, Wrap::Through, HAlign::Center),
        fr("Etiketten", Anchor::AsChar, Wrap::None, HAlign::Left),
    ];
    let line = |w: f32, c: u32| Some(Border::solid(w, c));
    let tstyle = |name: &str, head_bg: u32, head_fg: u32, even: u32, grid: u32| TableStyle {
        name: name.into(),
        body: CellFmt { t: line(0.5, grid), b: line(0.5, grid), l: line(0.5, grid), r: line(0.5, grid), ..Default::default() },
        head: CellFmt { bg: head_bg, color: head_fg, bold: true, align: Some(Align::Center), t: line(0.5, grid), b: line(1.0, grid), l: line(0.5, grid), r: line(0.5, grid), ..Default::default() },
        foot: None,
        first_col: None,
        last_col: None,
        even: if even != 0 { Some(CellFmt { bg: even, t: line(0.5, grid), b: line(0.5, grid), l: line(0.5, grid), r: line(0.5, grid), ..Default::default() }) } else { None },
        user: false,
    };
    let none = Some(Border::NONE);
    let table = vec![
        tstyle("Standard", 0, 0, 0, 0xFF000000),
        TableStyle {
            body: CellFmt { t: none, b: none, l: none, r: none, ..Default::default() },
            head: CellFmt { bold: true, t: line(1.0, 0xFF000000), b: line(0.5, 0xFF000000), l: none, r: none, ..Default::default() },
            foot: Some(CellFmt { t: line(0.5, 0xFF000000), b: line(1.0, 0xFF000000), l: none, r: none, ..Default::default() }),
            ..tstyle("Akademisch", 0, 0, 0, 0xFF000000)
        },
        tstyle("Elegant", 0xFF1F3864, 0xFFFFFFFF, 0xFFE9EDF4, 0xFF8EA9DB),
        tstyle("Kasten Liste Blau", 0xFF2A6099, 0xFFFFFFFF, 0xFFDEE6EF, 0xFF2A6099),
        tstyle("Kasten Liste Grün", 0xFF3D7A3A, 0xFFFFFFFF, 0xFFE0EFD9, 0xFF3D7A3A),
        tstyle("Kasten Liste Rot", 0xFFC9211E, 0xFFFFFFFF, 0xFFF7D1D5, 0xFFC9211E),
        tstyle("Kasten Liste Gelb", 0xFFE8A202, 0xFF000000, 0xFFFFF5CE, 0xFFE8A202),
        tstyle("Einfache Liste schattiert", 0xFFCCCCCC, 0xFF000000, 0xFFEEEEEE, 0xFFB2B2B2),
        {
            let mut t = TableStyle { first_col: Some(CellFmt { bold: true, ..Default::default() }), foot: Some(CellFmt { bold: true, t: line(1.0, 0xFF000000), ..Default::default() }), ..tstyle("Finanzen", 0xFFDDDDDD, 0xFF000000, 0, 0xFF808080) };
            t.body.num = Some(super::numfmt::NumFmt { cat: super::numfmt::NumCat::Waehrung, dec: 2, thousands: true, neg_red: true, ..Default::default() });
            t
        },
    ];
    StyleSheet { para, chr, page, list, frame, table }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vererbung() {
        let s = StyleSheet::default();
        let h1 = s.para_style_char("Überschrift 1");
        assert_eq!((h1.font.as_str(), h1.size, h1.bold), (SANS, 18.0, true));
        let pf = s.para_style_fmt("Überschrift 2");
        assert!(pf.keep_next && pf.outline_level == 2);
        let mut p = Para::new("Textkörper");
        p.p.align = Some(Align::Center);
        assert_eq!(s.para_fmt(&p).align, Align::Center);
        assert_eq!(s.next_para_style("Überschrift 1"), "Textkörper");
        let a = Attr { cs: "Stark betont".into(), p: CharProps { size: Some(20.0), ..Default::default() }, ..Default::default() };
        let c = s.char_fmt("Standard", &a);
        assert!(c.bold && c.size == 20.0 && c.font == SERIF);
        // Namen eindeutig
        let mut n: Vec<&str> = s.para.iter().map(|x| x.name.as_str()).collect();
        n.sort();
        let len = n.len();
        n.dedup();
        assert_eq!(n.len(), len);
    }
}
