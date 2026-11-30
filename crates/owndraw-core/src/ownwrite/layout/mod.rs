//! Satz: aus einem [`Doc`](super::Doc) werden Seiten mit fertig platzierten Zeilen, Flächen, Linien und Rahmen.
//!
//! Dieses Modul legt die **Ausgabe** fest ([`Layout`], [`Page`], [`Item`], [`Line`], [`Seg`] …) und die Abfragen
//! darauf (Cursor, Treffer, Auswahl, Hoch/Runter – [`query`]). Der eigentliche Satz steht in [`engine`].
//! Alle Koordinaten sind in pt relativ zur linken oberen Ecke der jeweiligen Seite.
//!
//! Vertrag für [`engine`] (worauf sich Zeichnen, PDF und Oberfläche verlassen):
//! * `Page::items` stehen in Zeichenreihenfolge (Hintergründe vor Text, Rahmen im Hintergrund vor, andere nach
//!   dem Text) und Zeilen desselben Textflusses in Lesereihenfolge.
//! * Jeder Absatz erzeugt mindestens eine [`Line`] (auch leere Absätze: `start == end`, keine `segs`), sofern er
//!   nicht ausgeblendet ist. Die Zeilen eines Absatzes decken `0..=len` lückenlos ab.
//! * `Line::xs` hat `end - start + 1` Einträge: die x-Position des Cursors vor jedem Zeichen und nach dem letzten.
//! * Für jede Fläche, in die man klicken kann, gibt es eine [`Region`] (Textbereich je Spalte, Kopf-/Fußzeile,
//!   Zelle, Textrahmen, Fußnote); verschachtelte Flächen haben größere `depth`.
//! * Jede Tabelle erzeugt je Seite ein [`TableGrid`] und je sichtbarer Zelle eine Region.
//! * Jeder Rahmen erzeugt eine [`FrameBox`] (auch Textrahmen – deren Hintergrund/Rand kommen zusätzlich als
//!   `Fill`/`Stroke`, ihr Text als `Line`).

pub mod engine;
mod flow;
mod para;
pub mod query;
mod table;

use super::fonts::FontKey;
use super::model::Pos;
use super::props::{Border, BorderStyle, Emphasis, LineKind, Relief, Strike};
use std::collections::HashMap;

pub use engine::{layout, Engine};
pub use query::{Caret, GridEdge, Hit};

/// Rechteck in pt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    /// Abstand eines Punkts zum Rechteck (0, wenn innen).
    pub fn dist(&self, x: f32, y: f32) -> f32 {
        let dx = (self.x - x).max(x - self.right()).max(0.0);
        let dy = (self.y - y).max(y - self.bottom()).max(0.0);
        dx.hypot(dy)
    }
    pub fn expand(&self, d: f32) -> Rect {
        Rect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
    }
}

/// Umgebung des Satzes: Werte für Felder und Ansichtsschalter.
#[derive(Clone, Debug)]
pub struct Cx {
    /// Heute als „JJJJ-MM-TT“ und Uhrzeit „HH:MM:SS“ (für Datums-/Zeitfelder).
    pub today: String,
    pub now: String,
    /// Dateiname ohne Endung.
    pub file_name: String,
    /// Änderungen anzeigen: eingefügter Text farbig, gelöschter durchgestrichen. Aus = Endfassung (gelöschter Text
    /// wird nicht gesetzt).
    pub show_changes: bool,
    /// Ausgeblendeten Text und ausgeblendete Bereiche trotzdem setzen.
    pub show_hidden: bool,
    /// Feldnamen statt Feldinhalten zeigen.
    pub field_names: bool,
    /// Seriendruck: diesen Datensatz in die Felder einsetzen.
    pub merge_row: Option<usize>,
    /// Weblayout: eine einzige Seite dieser Breite (pt), ohne Seitenumbrüche, Kopf-/Fußzeilen und Spalten; die Höhe
    /// richtet sich nach dem Inhalt. `None` = Seitenlayout.
    pub web: Option<f32>,
    /// Für Druck und PDF: Rahmen mit „Nicht drucken“ werden gesetzt (Platz, Umlauf), aber nicht gezeichnet.
    pub print: bool,
    /// Benutzerdaten der App für das Absender-Feld: (Schlüssel wie „name“, „email“, „firma“ …, Wert).
    pub user: Vec<(String, String)>,
    /// Kompatibilität: Abstand zwischen Absätzen = der größere von „darunter“ und „darüber“ statt ihrer Summe.
    pub collapse_spacing: bool,
    /// Kompatibilität: Abstand über dem ersten Absatz einer Seite (nicht am Dokumentanfang) behalten.
    pub keep_top_space: bool,
    /// Kompatibilität: Tabulatoren vom Seitenrand statt vom linken Absatzeinzug aus messen.
    pub tabs_from_margin: bool,
}

impl Default for Cx {
    fn default() -> Self {
        Cx { today: "2026-01-01".into(), now: "12:00:00".into(), file_name: String::new(), show_changes: true, show_hidden: false, field_names: false, merge_row: None, web: None, print: false, user: Vec::new(), collapse_spacing: false, keep_top_space: false, tabs_from_margin: false }
    }
}

/// Zusätzliche Zeicheneffekte eines Textstücks (Relief, Betonung, Transparenz, Umrandung, Blinken, Drehung …).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharFx {
    pub relief: Relief,
    pub emph: Emphasis,
    /// Betonungszeichen unter (sonst über) dem Zeichen.
    pub emph_below: bool,
    /// Deckkraft 0..=1.
    pub alpha: f32,
    /// Zeichenumrandung: Linie, Abstand, Schattenversatz (0 = keiner) und -farbe.
    pub border: Border,
    pub border_pad: f32,
    pub border_shadow: f32,
    pub border_shadow_color: u32,
    /// Blinkend (nur Bildschirm).
    pub blink: bool,
    /// Aufgelöste Farben der Durch- und Überstreichung.
    pub strike_color: u32,
    pub over_color: u32,
    /// Drehung 0, 90 (aufwärts) oder 270 (abwärts) und Anpassung an die Zeilenhöhe.
    pub rot: u16,
    pub fit: bool,
    /// Zweizeilig: 0 aus, sonst 1 + Klammerart (0 keine, 1 rund, 2 eckig, 3 spitz, 4 geschweift).
    pub two: u8,
    /// Merkmale: Bit 1 Ligaturen, 2 Brüche, 4 Tabellenziffern.
    pub feat: u8,
}

impl Default for CharFx {
    fn default() -> Self {
        CharFx { relief: Relief::None, emph: Emphasis::None, emph_below: false, alpha: 1.0, border: Border::NONE, border_pad: 1.0, border_shadow: 0.0, border_shadow_color: 0xFF808080, blink: false, strike_color: 0, over_color: 0, rot: 0, fit: false, two: 0, feat: 0 }
    }
}

impl CharFx {
    /// Mittelpunkte der Betonungszeichen eines Textstücks (x, y) und ihr Halbmesser; `base` = Grundlinie.
    pub fn emph_marks(&self, s: &Seg, base: f32) -> (Vec<(f32, f32)>, f32) {
        let mut out = Vec::new();
        if self.emph == Emphasis::None || self.rot != 0 {
            return (out, 0.0);
        }
        let size = if s.size.is_finite() && s.size > 0.0 { s.size } else { 10.0 };
        let (asc, desc) = crate::ownwrite::fonts::metrics(s.font, size);
        let r = (size * 0.07).max(0.4);
        let y = if self.emph_below { base + desc + r * 1.5 } else { base - asc - r * 0.5 };
        let sx = if s.scale_x.is_finite() && s.scale_x > 0.0 { s.scale_x } else { 1.0 };
        let sp = if s.spacing.is_finite() { s.spacing } else { 0.0 };
        let mut pen = s.x;
        for ch in s.text.chars() {
            let a = crate::ownwrite::fonts::advance(s.font, ch, size) * sx;
            if !ch.is_whitespace() && !ch.is_control() && out.len() < 10_000 {
                out.push((pen + a / 2.0, y));
            }
            pen += a + sp;
        }
        (out, r)
    }
    /// Länge eines Wortes beim Drehen (Summe der Vorschübe).
    pub fn text_len(s: &Seg) -> f32 {
        let size = if s.size.is_finite() && s.size > 0.0 { s.size } else { 10.0 };
        let sx = if s.scale_x.is_finite() && s.scale_x > 0.0 { s.scale_x } else { 1.0 };
        let sp = if s.spacing.is_finite() { s.spacing } else { 0.0 };
        s.text.trim_end().chars().map(|c| crate::ownwrite::fonts::advance(s.font, c, size) * sx + sp).sum::<f32>().max(0.0)
    }
}

/// Textstück einer Zeile mit einheitlichem Aussehen (höchstens ein Wort samt folgender Leerzeichen, damit die
/// Darstellung auf dem Bildschirm nicht von den Laufweiten des Satzes abweicht).
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    /// Linke Kante (Seitenkoordinate) und Breite.
    pub x: f32,
    pub w: f32,
    /// Angezeigter Text (nach Großschreibung, Feldinhalt, Füllzeichen …).
    pub text: String,
    /// Erstes Zeichen im Absatz und Anzahl abgedeckter Absatzzeichen (Feld/Fußnotenzeichen: 1; erzeugter Text wie
    /// Trennstrich oder Listennummer: 0).
    pub start: usize,
    pub len: usize,
    pub font: FontKey,
    pub size: f32,
    /// Aufgelöste Textfarbe (nie „automatisch“).
    pub color: u32,
    /// Zeichenhintergrund; 0 = keiner.
    pub bg: u32,
    /// Grundlinienversatz (positiv = nach unten), z. B. bei Hoch-/Tiefstellung.
    pub dy: f32,
    pub under: LineKind,
    /// Farbe der Unter-/Überstreichung (aufgelöst).
    pub line_color: u32,
    pub over: LineKind,
    pub strike: Strike,
    /// Breitenskalierung (1.0 = normal) und Zeichenabstand in pt.
    pub scale_x: f32,
    pub spacing: f32,
    pub shadow: bool,
    pub outline: bool,
    pub link: bool,
    /// Änderungs-IDs (0 = keine) und Kommentar-ID.
    pub ins: u32,
    pub del: u32,
    pub cmt: u32,
    /// Stammt aus einem Feld (grau hinterlegen).
    pub field: bool,
    /// Paarweise Unterschneidung zwischen den Zeichen anwenden ([`super::fonts::kern`]).
    pub kern: bool,
    /// Zusätzliche Zeicheneffekte.
    pub fx: CharFx,
    /// Bild statt Text (Aufzählungszeichen als Bild): Dateiname im Bildordner; `w` ist Breite und Höhe.
    pub img: Option<Box<str>>,
}

/// Eine gesetzte Zeile.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Story und Absatz.
    pub story: u32,
    pub b: usize,
    /// Wurzel des Textflusses: 0 = Haupttext, sonst die Story der Kopf-/Fußzeile, Fußnote oder des Rahmens
    /// (Zellen erben die Wurzel ihrer Tabelle).
    pub root: u32,
    /// Zeichenbereich `start..end` des Absatzes.
    pub start: usize,
    pub end: usize,
    /// Zeilenkasten: linke Kante des verfügbaren Bereichs, Oberkante, verfügbare Breite, Höhe.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// y der Grundlinie.
    pub base: f32,
    /// Cursor-x vor jedem Zeichen `start..=end`.
    pub xs: Vec<f32>,
    pub segs: Vec<Seg>,
    /// Listennummer/Aufzählungszeichen (nur erste Zeile).
    pub label: Option<Seg>,
    /// Erste / letzte Zeile des Absatzes.
    pub first: bool,
    pub last: bool,
}

/// Platzierter Rahmen (Bild, Textrahmen, Form …).
#[derive(Clone, Debug, PartialEq)]
pub struct FrameBox {
    pub id: u32,
    pub r: Rect,
    /// Drehung in Grad um die Mitte.
    pub rot: f32,
    /// Position des Ankerzeichens.
    pub anchor: Pos,
    /// Als Zeichen verankert.
    pub inline: bool,
}

/// Eingebettetes Steuerelement (Formularfeld), das der Zeichner selbst malt.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBox {
    pub r: Rect,
    pub pos: Pos,
}

/// Zeichenelement einer Seite.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Fill { r: Rect, color: u32 },
    /// Erweiterte Fläche (Verlauf, Bild, Muster, Schraffur, Transparenzverlauf).
    Area { r: Rect, fill: Box<crate::ownwrite::fill::Fill> },
    Stroke { x0: f32, y0: f32, x1: f32, y1: f32, w: f32, color: u32, style: BorderStyle },
    Line(Line),
    Frame(FrameBox),
    Inline(InlineBox),
    /// Alles bis zum passenden `ClipEnd` auf das Rechteck beschneiden.
    ClipStart(Rect),
    ClipEnd,
    /// Alles bis zum passenden `RotEnd` um `deg` Grad im Uhrzeigersinn um (`cx`, `cy`) drehen (senkrechter Text in
    /// Zellen und Textrahmen). Die Elemente dazwischen stehen ungedreht; `story` = Story des gedrehten Textes.
    RotStart { deg: f32, cx: f32, cy: f32, story: u32 },
    RotEnd,
}

/// Gedrehter Bereich einer Seite (aus `RotStart` … `RotEnd`, von [`Layout::finish`] gesammelt).
#[derive(Clone, Debug, PartialEq)]
pub struct RotZone {
    pub deg: f32,
    pub cx: f32,
    pub cy: f32,
    pub story: u32,
    /// Indizes in `Page::items` (`RotStart` bis `RotEnd`).
    pub first: usize,
    pub last: usize,
    /// Fläche auf der Seite nach dem Drehen.
    pub r: Rect,
}

impl RotZone {
    /// Punkt aus ungedrehten in Seitenkoordinaten.
    pub fn fwd(&self, x: f32, y: f32) -> (f32, f32) {
        rot_pt(self.deg, self.cx, self.cy, x, y)
    }
    /// Seitenpunkt in ungedrehte Koordinaten.
    pub fn back(&self, x: f32, y: f32) -> (f32, f32) {
        rot_pt(-self.deg, self.cx, self.cy, x, y)
    }
    /// Rechteck drehen (umschließendes Rechteck; bei Vielfachen von 90° genau).
    pub fn rect(&self, r: &Rect) -> Rect {
        let pts = [self.fwd(r.x, r.y), self.fwd(r.right(), r.y), self.fwd(r.x, r.bottom()), self.fwd(r.right(), r.bottom())];
        let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let x1 = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let y1 = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
}

/// Dreht (x, y) um `deg` Grad im Uhrzeigersinn (y nach unten) um (cx, cy).
pub fn rot_pt(deg: f32, cx: f32, cy: f32, x: f32, y: f32) -> (f32, f32) {
    if !deg.is_finite() || deg.abs() < 1e-6 {
        return (x, y);
    }
    let (s, c) = deg.to_radians().sin_cos();
    let (dx, dy) = (x - cx, y - cy);
    (cx + dx * c - dy * s, cy + dx * s + dy * c)
}

impl Item {
    /// Fläche aus altem Farbfeld und erweiterter Fläche; einfarbige werden zu `Fill`. `None` = nichts zu zeichnen.
    pub fn area(r: Rect, bg: u32, fill: &crate::ownwrite::fill::Fill) -> Option<Item> {
        let f = crate::ownwrite::fill::Fill::eff(bg, fill);
        if f.is_empty() {
            return None;
        }
        Some(match f.plain_color() {
            Some(color) => Item::Fill { r, color },
            None => Item::Area { r, fill: Box::new(f) },
        })
    }
}

/// Art einer anklickbaren Fläche.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionKind {
    /// Textbereich; `col` = Spalte.
    Body { col: usize },
    Header,
    Footer,
    /// Fußnote/Endnote (ID).
    Note(u32),
    /// Zelle der Tabelle in Story `story`, Block `b`.
    Cell { story: u32, b: usize, r: usize, c: usize },
    /// Textrahmen (ID).
    Frame(u32),
}

/// Anklickbare Fläche mit der Story, deren Text darin steht.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub r: Rect,
    pub story: u32,
    pub kind: RegionKind,
    /// Verschachtelungstiefe (tiefer gewinnt beim Treffer).
    pub depth: u16,
}

/// Raster einer Tabelle auf einer Seite (zum Ziehen von Spalten-/Zeilengrenzen und für Zellauswahl).
#[derive(Clone, Debug, PartialEq)]
pub struct TableGrid {
    pub story: u32,
    pub b: usize,
    /// x der Spaltengrenzen (Anzahl Spalten + 1).
    pub xs: Vec<f32>,
    /// Sichtbare Zeilen: (Zeilenindex, Oberkante, Unterkante).
    pub rows: Vec<(usize, f32, f32)>,
    pub depth: u16,
}

impl TableGrid {
    pub fn rect(&self) -> Rect {
        let x0 = self.xs.first().copied().unwrap_or(0.0);
        let x1 = self.xs.last().copied().unwrap_or(x0);
        let y0 = self.rows.first().map(|r| r.1).unwrap_or(0.0);
        let y1 = self.rows.last().map(|r| r.2).unwrap_or(y0);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// Eine gesetzte Seite.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub w: f32,
    pub h: f32,
    /// Name der Seitenvorlage.
    pub style: String,
    /// Seitennummer (Zahl) und formatiert („iv“, „12“).
    pub number: u32,
    pub label: String,
    /// Linke Seite (gerade Nummer).
    pub left: bool,
    /// Textbereich (ohne Kopf-/Fußzeile), Spalten darin.
    pub body: Rect,
    pub cols: Vec<Rect>,
    pub header: Option<Rect>,
    pub footer: Option<Rect>,
    /// Seitenhintergrund; 0 = weiß.
    pub bg: u32,
    /// Erweiterte Seitenfläche (überschreibt `bg`).
    pub bg_fill: crate::ownwrite::fill::Fill,
    pub items: Vec<Item>,
    pub regions: Vec<Region>,
    pub grids: Vec<TableGrid>,
    /// Zeilennummern und Trenner (eigene Zeilen ohne Absatzbezug; nicht in `items`, damit Cursor und Treffer sie
    /// nicht sehen).
    pub numbers: Vec<Line>,
    /// Textgitter der Seite (zum Anzeigen der Gitterlinien).
    pub text_grid: Option<GridLines>,
    /// Gedrehte Bereiche (senkrechter Text), von [`Layout::finish`] gefüllt.
    pub rots: Vec<RotZone>,
}

/// Gitterlinien eines Textgitters: Zeilen der Höhe `pitch` ab `r.y` (und Zeichenzellen der Breite `char_w`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridLines {
    pub r: Rect,
    pub pitch: f32,
    /// Breite einer Zeichenzelle; 0 = nur Zeilen.
    pub char_w: f32,
    pub color: u32,
    pub show: bool,
    pub print: bool,
}

impl GridLines {
    /// Die Linien als (x0, y0, x1, y1): je Zeile Ober- und Unterkante, bei Zeichen auch senkrechte Linien.
    pub fn strokes(&self) -> Vec<(f32, f32, f32, f32)> {
        let mut v = Vec::new();
        if !(self.pitch.is_finite() && self.pitch > 0.5) || !self.r.w.is_finite() || !self.r.h.is_finite() {
            return v;
        }
        let n = ((self.r.h / self.pitch + 1e-3).floor() as usize).min(2000);
        for i in 0..=n {
            let y = self.r.y + i as f32 * self.pitch;
            v.push((self.r.x, y, self.r.right(), y));
        }
        if self.char_w.is_finite() && self.char_w > 0.5 {
            let m = ((self.r.w / self.char_w + 1e-3).floor() as usize).min(2000);
            let y1 = self.r.y + n as f32 * self.pitch;
            for j in 0..=m {
                let x = self.r.x + j as f32 * self.char_w;
                v.push((x, self.r.y, x, y1));
            }
        }
        v
    }
}

impl Page {
    /// Alle Zeilen der Seite in Zeichenreihenfolge.
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.items.iter().filter_map(|i| match i {
            Item::Line(l) => Some(l),
            _ => None,
        })
    }
    /// Innerster gedrehter Bereich, in dem das Element `ii` steht.
    pub fn rot_at(&self, ii: usize) -> Option<&RotZone> {
        self.rots.iter().filter(|z| ii > z.first && ii < z.last).min_by_key(|z| z.last - z.first)
    }
    pub fn frames(&self) -> impl Iterator<Item = &FrameBox> {
        self.items.iter().filter_map(|i| match i {
            Item::Frame(f) => Some(f),
            _ => None,
        })
    }
}

/// Ergebnis des Satzes.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub pages: Vec<Page>,
    /// (Story, Block) → Fundstellen der Zeilen als (Seite, Index in `items`); von [`Layout::finish`] gefüllt.
    pub index: HashMap<(u32, usize), Vec<(u32, u32)>>,
}

impl Layout {
    /// Baut den Suchindex; der Satz ruft das als Letztes auf.
    pub fn finish(mut self) -> Layout {
        self.index.clear();
        for p in self.pages.iter_mut() {
            p.rots.clear();
            let mut stack: Vec<(usize, f32, f32, f32, u32)> = Vec::new();
            let mut zones = Vec::new();
            for (ii, it) in p.items.iter().enumerate() {
                match it {
                    Item::RotStart { deg, cx, cy, story } => stack.push((ii, *deg, *cx, *cy, *story)),
                    Item::RotEnd => {
                        if let Some((first, deg, cx, cy, story)) = stack.pop() {
                            let mut z = RotZone { deg, cx, cy, story, first, last: ii, r: Rect::default() };
                            let mut bb: Option<Rect> = None;
                            for it in &p.items[first..ii] {
                                let r = match it {
                                    Item::Line(l) => Rect::new(l.x, l.y, l.w, l.h),
                                    Item::Fill { r, .. } => *r,
                                    _ => continue,
                                };
                                let r = z.rect(&r);
                                bb = Some(match bb {
                                    None => r,
                                    Some(b) => {
                                        let (x0, y0) = (b.x.min(r.x), b.y.min(r.y));
                                        Rect::new(x0, y0, b.right().max(r.right()) - x0, b.bottom().max(r.bottom()) - y0)
                                    }
                                });
                            }
                            z.r = bb.unwrap_or(Rect::new(cx, cy, 0.0, 0.0));
                            zones.push(z);
                        }
                    }
                    _ => {}
                }
            }
            p.rots = zones;
        }
        for (pi, p) in self.pages.iter().enumerate() {
            for (ii, it) in p.items.iter().enumerate() {
                if let Item::Line(l) = it {
                    self.index.entry((l.story, l.b)).or_default().push((pi as u32, ii as u32));
                }
            }
        }
        self
    }
    /// Zeilen eines Absatzes: (Seite, Zeile).
    pub fn lines_of(&self, s: u32, b: usize) -> Vec<(usize, &Line)> {
        let mut v = Vec::new();
        if let Some(refs) = self.index.get(&(s, b)) {
            for (pi, ii) in refs {
                if let Some(Item::Line(l)) = self.pages.get(*pi as usize).and_then(|p| p.items.get(*ii as usize)) {
                    v.push((*pi as usize, l));
                }
            }
        }
        v
    }
}
