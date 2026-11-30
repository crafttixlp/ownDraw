//! OwnWrite, die Textverarbeitung von OwnDraw: Oberfläche.
//! Modell, Satz, Bearbeiten und Dateiformate liegen im Kern (`owndraw_core::ownwrite`, siehe `docs/ownwrite.md`).
//!
//! Aufbau der Oberfläche:
//! - `mod.rs`      Zustand ([`Writer`]), Bildaufbau, Speichern.
//! - `ops.rs`      Bearbeiten: Auswahl, Rückgängig, Tippen, Tasten, Zwischenablage, Formatieren, Suchen.
//! - `cmd.rs`      Befehlsliste und Menübaum; `exec.rs` führt Befehle aus (auch „aktiv/angehakt“ und Tastenkürzel).
//! - `files.rs`    Öffnen, Einfügen, Speichern unter, Export, Drucken.
//! - `menubar.rs`  Kopfzeile mit Menüleiste, Kontextmenü, Befehlssuche. `toolbar.rs` Symbolleisten und Suchleiste.
//! - `ruler.rs`    Lineale. `canvas.rs` Dokumentansicht (Seiten, Zeiger, Eingabe). `statusbar.rs` Statusleiste.
//! - `sidebar/`    Seitenleiste (Eigenschaften, Formatvorlagen, Galerie, Navigator, Seite, Inspektor).
//! - `dialogs/`    alle Dialoge. `widgets.rs` gemeinsame Bedienelemente, `icons.rs` Icons.
//!
//! Regeln für alle Teile:
//! - Das Dokument (`Writer::d`) nur so ändern: `w.begin(Edit::…, now); …; w.changed(now);` oder kurz
//!   `w.apply(now, |d| …)`. Dann stimmen Rückgängig, Satz, Speichern und Auswahl.
//! - Befehle immer über `w.run(Cmd::…, sh, ctx)` auslösen; anzeigen mit `exec::enabled`/`exec::checked`.

pub mod auswahl;
pub mod canvas;
pub mod cmd;
pub mod custom;
pub mod demo;
pub mod dialogs;
pub mod exec;
pub mod extra;
pub mod fenster;
pub mod files;
pub mod globaldok;
pub mod icons;
pub mod live;
pub mod menubar;
pub mod objekte;
mod objgroup;
pub mod ops;
pub mod opts;
pub mod poly;
pub mod ruler;
pub mod signatur;
pub mod sidebar;
pub mod statusbar;
pub mod toolbar;
pub mod widgets;
pub mod ziehen;

use crate::app::{PickPurpose, Shared};
use crate::autosave::Autosave;
use crate::platform::{FileKind, FileRef};
use crate::session;
use egui::{Pos2, Rect};
use owndraw_core::doc::Document;
use owndraw_core::ownwrite::edit::Fragment;
use owndraw_core::ownwrite::find::FindOpts;
use owndraw_core::ownwrite::{Attr, Cx, Doc, Engine, Layout, ParaProps, Pos};

pub use cmd::Cmd;
pub use ops::{CellSel, DrawTool, Edit};

/// Schmaler Bildschirm (Handy): Menü hinter einem Knopf, Seitenleiste als Blatt, Leisten rollen.
pub fn narrow(ctx: &egui::Context) -> bool {
    ctx.content_rect().width() < 720.0
}

/// Maßstab-Art der Ansicht.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ZoomMode {
    /// Fester Wert `View::zoom`.
    Manual,
    /// Ganze Seite.
    Page,
    /// Seitenbreite.
    Width,
    /// Textbreite (optimal).
    Optimal,
}

/// Bereich der Seitenleiste.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Deck {
    Props,
    Styles,
    Gallery,
    Navigator,
    Page,
    Inspector,
    /// Barrierefreiheitsprüfung.
    Access,
    /// Liste der aufgezeichneten Änderungen.
    Changes,
    /// Designs (Farbpalette und Schriften).
    Design,
    /// Datenquellen (eingebettete Seriendruck-Tabellen).
    Data,
    /// Datennavigator des XML-Formulars (Modelle, Instanzen, Bindungen, Übermittlungen).
    XForms,
}

/// Symbolleisten.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar {
    Standard = 0,
    Format = 1,
    /// Erscheint nur, wenn die Schreibmarke in einer Tabelle steht.
    Table = 2,
    /// Erscheint nur, wenn ein Bild, Rahmen oder eine Form ausgewählt ist.
    Frame = 3,
    Draw = 4,
    Track = 5,
    Form = 6,
    /// Vorherige/Nächste nach Art.
    Nav = 7,
    Insert = 8,
    Merge = 9,
    TextObj = 10,
    Lists = 11,
    Align = 12,
    #[allow(dead_code)]
    Find = 13,
    Fontwork = 14,
    FormDesign = 15,
    Redact = 16,
    /// Medienwiedergabe (Audio, Video).
    Media = 17,
}

/// Anzahl der Leisten.
pub const BARS: usize = 18;

/// Ansichtseinstellungen (Menü „Ansicht“).
#[derive(Clone, Debug)]
pub struct View {
    /// Maßstab (1.0 = 100 %); bei `zoom_mode != Manual` setzt die Dokumentansicht den Wert jedes Bild neu.
    pub zoom: f32,
    pub zoom_mode: ZoomMode,
    /// 0 = Einzelseite, 1 = mehrere Seiten nebeneinander, 2 = Buch.
    pub page_view: i32,
    /// Weblayout: ohne Seiten, Text so breit wie das Fenster.
    pub web: bool,
    /// Eingeschaltete Leisten, Index = [`Bar`].
    pub bars: [bool; BARS],
    pub statusbar: bool,
    pub rulers: bool,
    pub ruler_v: bool,
    pub text_bounds: bool,
    pub table_bounds: bool,
    pub show_images: bool,
    pub show_comments: bool,
    /// Formatierungszeichen (¶, Leerzeichen, Tabulatoren).
    pub marks: bool,
    pub field_shading: bool,
    pub field_names: bool,
    pub hidden_paras: bool,
    pub sidebar: bool,
    pub deck: Deck,
    pub fullscreen: bool,
    /// Druckvorschau (nur ansehen).
    pub preview: bool,
    /// Bearbeitungsmodus aus = nur lesen.
    pub read_only: bool,
    /// Rechtschreibung beim Tippen prüfen (rote Wellenlinien).
    pub auto_spell: bool,
    /// AutoKorrektur beim Tippen.
    pub auto_correct: bool,
    /// Aufgezeichnete Änderungen farbig anzeigen (aus = Endfassung).
    pub show_changes: bool,
    /// Leerraum ausblenden: obere/untere Seitenränder samt Kopf-/Fußzeile und den Abstand zwischen den Seiten nicht
    /// zeigen (nur Bildschirm, nur bei Einzelseiten).
    pub hide_ws: bool,
    /// Weblayout: Satzbreite in pt (aus der Fensterbreite; die Dokumentansicht hält sie aktuell).
    pub web_w: f32,
    /// Entwurfsmodus der Formularelemente (an = Steuerelemente auswählen/bearbeiten, aus = ausfüllen).
    pub design: bool,
    /// Absatz- und Zeichenvorlagen mit farbiger Randmarke hervorheben.
    pub spot_para: bool,
    pub spot_char: bool,
    /// Ansichtslayout „Mehrere Seiten“: Seiten je Reihe (0 = automatisch so viele wie passen).
    pub page_cols: u32,
    /// Textmarken als Fähnchen bzw. Klammern zeigen.
    pub bookmarks: bool,
}

impl Default for View {
    fn default() -> View {
        View { zoom: 1.0, zoom_mode: ZoomMode::Manual, page_view: 0, web: false, bars: [true, true, true, true, false, false, false, false, false, false, false, false, false, false, false, false, false, false], statusbar: true, rulers: true, ruler_v: false, text_bounds: true, table_bounds: true, show_images: true, show_comments: true, marks: false, field_shading: true, field_names: false, hidden_paras: false, sidebar: false, deck: Deck::Props, fullscreen: false, preview: false, read_only: false, auto_spell: true, auto_correct: true, show_changes: true, spot_para: false, spot_char: false, page_cols: 0, hide_ws: false, web_w: 0.0, design: false, bookmarks: false }
    }
}

impl View {
    pub fn bar(&self, b: Bar) -> bool {
        self.bars[b as usize]
    }
}

/// Suchen und Ersetzen (Suchleiste und Dialog teilen sich den Zustand).
#[derive(Clone, Debug, Default)]
pub struct Find {
    /// Suchleiste sichtbar.
    pub open: bool,
    /// Eingabefeld beim nächsten Bild fokussieren.
    pub focus: bool,
    pub q: String,
    pub with: String,
    pub o: FindOpts,
    /// Treffer in Lesereihenfolge (gültig für `rev`).
    pub hits: Vec<(Pos, Pos)>,
    /// Aktueller Treffer.
    pub at: usize,
    /// „Alle suchen“: alle Treffer bleiben hervorgehoben, solange die Suche gleich bleibt.
    pub mark_all: bool,
    pub(crate) rev: u64,
    pub(crate) key: String,
}

/// Lage der Seiten auf dem Bildschirm (von der Dokumentansicht jedes Bild gesetzt; Lineale lesen sie).
#[derive(Clone, Debug)]
pub struct Geo {
    /// Bildschirmpunkte je pt.
    pub k: f32,
    /// Sichtbarer Bereich der Dokumentansicht.
    pub view: Rect,
    /// Bildschirm-Rechteck jeder Seite.
    pub pages: Vec<Rect>,
    /// Sichtbarer Ausschnitt jeder Seite bei „Leerraum ausblenden“ (leer = ganze Seiten).
    pub vis: Vec<Rect>,
}

impl Default for Geo {
    fn default() -> Geo {
        Geo { k: 1.0, view: Rect::NOTHING, pages: Vec::new(), vis: Vec::new() }
    }
}

impl Geo {
    /// Seitenkoordinate (pt) → Bildschirm (Gegenprobe in den Tests).
    #[cfg(test)]
    pub fn to_screen(&self, page: usize, x: f32, y: f32) -> Pos2 {
        let t = self.pages.get(page).map(|r| r.min).unwrap_or(Pos2::ZERO);
        Pos2::new(t.x + x * self.k, t.y + y * self.k)
    }

    /// Rechteck in Seitenkoordinaten → Bildschirm (Gegenprobe in den Tests).
    #[cfg(test)]
    pub fn rect(&self, page: usize, r: &owndraw_core::ownwrite::layout::Rect) -> Rect {
        Rect::from_min_max(self.to_screen(page, r.x, r.y), self.to_screen(page, r.x + r.w, r.y + r.h))
    }

    /// Bildschirm → (Seite, x, y) in pt; nimmt die nächstgelegene Seite.
    pub fn to_page(&self, p: Pos2) -> (usize, f32, f32) {
        let mut best = (0usize, f32::MAX);
        for (i, r) in self.pages.iter().enumerate() {
            let d = self.vis.get(i).unwrap_or(r).distance_to_pos(p);
            if d < best.1 {
                best = (i, d);
            }
        }
        let t = self.pages.get(best.0).map(|r| r.min).unwrap_or(Pos2::ZERO);
        let k = if self.k > 0.0 { self.k } else { 1.0 };
        (best.0, (p.x - t.x) / k, (p.y - t.y) / k)
    }
}

/// Ein Dialog. `show` liefert `false`, wenn er geschlossen werden soll.
pub trait Dialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool;
}

/// Formelleiste: Zelle (Story der Tabelle, Block, Zeile, Spalte) und Eingabetext.
#[derive(Clone, Debug)]
pub struct FormulaBar {
    pub cell: (u32, usize, usize, usize),
    pub text: String,
    /// Eingabefeld beim nächsten Bild fokussieren.
    pub focus: bool,
    /// Story der Zelle, deren Inhalt `text` zeigt (zum Erkennen eines Zellwechsels).
    pub shown: u32,
}

/// Offene Eingabe eines Formularfelds im Blatt (Textfeld, Liste, Kalender …).
#[derive(Clone, Debug)]
pub struct CtlEdit {
    /// Steuerelement (Position des Zeichens).
    pub pos: Pos,
    /// Eingabetext (Textfelder) bzw. gewählter Eintrag.
    pub text: String,
    /// Fläche des Felds auf dem Bildschirm.
    pub anchor: egui::Rect,
    /// Eingabefeld beim nächsten Bild fokussieren.
    pub focus: bool,
    /// Fehlermeldung der letzten Eingabe.
    pub err: String,
    /// Angezeigter Monat im Kalender (Jahr, Monat 1..12).
    pub cal: (i32, u32),
    /// Rich-Text-Inhaltssteuerelement: Bearbeitungspuffer mit Auszeichnung.
    pub rich: Option<widgets::RichBuf>,
    /// Tabellen-Steuerelement: Zeilen im Bearbeiten.
    pub grid: Vec<Vec<String>>,
}

pub struct Writer {
    /// Datei-Hülle (Name, Bilder, Vorschaubild); der Text liegt in `d`.
    pub doc: Document,
    /// Das Textdokument.
    pub d: Doc,
    engine: Engine,
    lay: Layout,
    /// Änderungszähler (Satz neu berechnen, wenn `lay_rev != rev`).
    pub(crate) rev: u64,
    lay_rev: u64,
    pub autosave: Autosave,

    // ---- Auswahl (siehe ops.rs) ----
    /// Schreibmarke und Anker der Textauswahl (gleiche Story).
    pub cur: Pos,
    pub anchor: Pos,
    /// Wo die Auswahl begann (kann in einer anderen Story liegen als `anchor`).
    pub(crate) origin: Pos,
    /// Ausgewählter Zellbereich.
    pub cells: Option<CellSel>,
    /// Ausgewähltes Objekt (Bild, Rahmen, Form …).
    pub frame: Option<u32>,
    /// Weitere gewählte Objekte (Umschalt+Klick) neben `frame`: für Ausrichten, Verteilen und Gruppieren.
    pub frame_extra: Vec<u32>,
    /// Betretene Gruppe (Gruppennummer; 0 = keine): darin lassen sich einzelne Objekte bearbeiten.
    pub group_open: u32,
    /// Bild für den Aufzählungspunkt, bis zum Bestätigen im Listendialog.
    pub bullet_img: Option<String>,
    /// Gewählte Bilddatei für eine Bildfläche (Name im Bildordner), wird vom Flächen-Editor abgeholt.
    pub fill_img: Option<String>,
    /// Wunsch-x für Pfeil hoch/runter.
    pub(crate) goal_x: Option<f32>,
    /// Format für den nächsten getippten Text (Fett ohne Auswahl usw.).
    pub pend: Option<Attr>,
    /// 0 Standard, 1 Erweitern (F8), 2 Ergänzen.
    pub sel_mode: i32,
    pub overwrite: bool,
    /// IME-Vorschlag im Text.
    pub(crate) preedit: Option<(Pos, Pos)>,

    // ---- Verlauf ----
    pub(crate) undo: Vec<ops::Snap>,
    pub(crate) redo: Vec<ops::Snap>,
    pub(crate) last: (Edit, f64, Pos),
    /// Letzter wiederholbarer Befehl („Letzten Befehl wiederholen“).
    pub(crate) last_cmd: Option<Cmd>,

    // ---- Zwischenablage, Format übertragen ----
    /// Zuletzt kopierter Ausschnitt mit seinem reinen Text (zum Wiedererkennen beim Einfügen).
    pub(crate) clip: Option<(String, Fragment)>,
    /// „Format übertragen“ aktiv: aufgenommenes Zeichenformat und Absatzvorlage.
    pub brush: Option<(Attr, String)>,
    /// „Format übertragen“ bleibt nach dem Anwenden aktiv (Doppelklick auf den Pinsel; Esc beendet).
    pub brush_multi: bool,
    /// Mit aufgenommene direkte Absatzeigenschaften (fehlt bei Strg = nur Zeichen).
    pub brush_para: Option<ParaProps>,
    /// „Verketten“ aktiv: Quellrahmen; der nächste Klick auf einen Textrahmen verkettet.
    pub(crate) chain_from: Option<u32>,

    // ---- Ansicht ----
    pub view: View,
    pub find: Find,
    pub geo: Geo,
    /// Schreibmarke beim nächsten Bild in den sichtbaren Bereich rollen.
    pub reveal: bool,
    /// Beim nächsten Bild zu dieser Seite rollen.
    pub goto_page: Option<usize>,
    /// Befehlssuche offen (Suchtext).
    pub palette: Option<String>,
    /// Name wird gerade bearbeitet.
    pub rename: Option<String>,
    pub dlg: Option<Box<dyn Dialog>>,
    /// Name für Kommentare und Änderungen.
    pub author: String,
    /// Seriendruck-Vorschau: gezeigter Datensatz.
    pub merge_row: Option<usize>,
    /// Datensatz-Navigationsleiste im Formular: Nummer des gezeigten Datensatzes (`None` = Leiste aus).
    pub form_rec: Option<usize>,
    /// Datensatz-Navigation läuft über eine Navigationsleiste im Text (die schwebende Leiste bleibt dann weg).
    pub form_inline: bool,
    /// Zwischenstand von Medien, Literatur und Adressbuch (siehe `objekte`).
    pub objekt: objekte::State,
    /// Form, die als Nächstes auf der Seite aufgezogen wird („Rahmen aufziehen“, Formen).
    pub draw_tool: Option<ops::DrawTool>,
    /// Polygon/Kurve im Entstehen: Knoten in Seitenkoordinaten (pt) und Seite.
    pub poly: Vec<owndraw_core::ownwrite::gfx::PathNode>,
    pub poly_page: usize,
    /// „Punkte bearbeiten“: Rahmen und gewählter Knoten.
    pub edit_pts: Option<(u32, usize)>,
    /// Eigene Ersetzungen der AutoKorrektur (Kürzel, Ersatz); `None` = noch nicht aus den Einstellungen gelesen.
    pub ac_user: Option<Vec<(String, String)>>,
    /// Eigene Ersetzungen je Sprache: (Sprachcode, Kürzel, Ersatz).
    pub ac_lang: Vec<(String, String, String)>,
    /// Persönliche Einstellungen (Optionen, ausgeblendete Knöpfe, Tastenkürzel).
    pub opts: opts::Opts,
    /// Eingeklappte Kapitel: Blockindizes der Überschriften im Haupttext (nur Bildschirm).
    pub folds: Vec<usize>,
    /// Direkthilfe aktiv: Klick auf ein Bedienelement erklärt es.
    pub whats_this: bool,
    /// Schalter der AutoKorrektur (aus den Einstellungen).
    pub ac: owndraw_core::ownwrite::lang::AcOpts,
    /// Beim nächsten Bild den Tipp des Tages zeigen.
    pub tip_due: bool,
    /// Tipp des Tages als Karte am Rand (blockiert das Dokument nicht, anders als `dlg`).
    pub tip: Option<Box<dyn Dialog>>,
    /// Zeitpunkt der ersten ungespeicherten Änderung (für das Speicherintervall).
    pub(crate) pending_save: Option<f64>,
    /// Auftrag „Serienbrief als E-Mail speichern“: (Adressfeld, Betreff, Absender, Datensätze von–bis).
    pub(crate) mail_job: Option<(String, String, String, Option<(usize, usize)>)>,
    /// Das Blatt soll die Tastatur zurückbekommen (z. B. nach dem Schließen der Suchleiste).
    pub refocus: bool,
    /// Bild, das gerade zugeschnitten wird (Griffe schneiden statt zu skalieren).
    pub crop: Option<u32>,
    /// Zuletzt benutzte Farben: Schrift, Hervorhebung, Absatzhintergrund, Zellhintergrund (0 = automatisch/keine).
    pub last_colors: [u32; 4],
    /// Nächstes Einfügen aus der Zwischenablage ohne Formate.
    pub(crate) paste_plain: bool,
    /// Die Dokumentansicht hat den Tastaturfokus (setzt die Dokumentansicht jedes Bild).
    pub doc_focus: bool,
    /// Formelleiste (F2 in einer Tabelle).
    pub formula_bar: Option<FormulaBar>,
    /// Offene Eingabe eines Formularfelds.
    pub ctl_edit: Option<CtlEdit>,
    /// Steuerelement, für das gerade eine Datei/ein Bild gewählt wird.
    pub ctl_pick: Option<Pos>,
    /// Stand von `rev`, für den die Formeln zuletzt berechnet wurden.
    pub(crate) calc_rev: u64,
    /// Zelle, in der die Schreibmarke zuletzt stand (Story), `rev` beim letzten Prüfen, Eingabe offen?
    pub(crate) cell_watch: Option<(u32, u64, bool)>,
    /// Hinweis, den das nächste Bild als Meldung zeigt (gesperrte Zelle, Schutz …).
    pub notice: Option<String>,
    fmt_cache: std::cell::RefCell<Option<(ops::FmtKey, std::rc::Rc<ops::Fmt>)>>,
    /// Demo: Befehle für das erste Bild, erzwungene Seitenleiste.
    pub(crate) demo_cmds: Vec<Cmd>,
    pub(crate) demo_side: Option<bool>,
    started: bool,
    /// Bearbeitungszeit: noch nicht verbuchte Sekunden und Zeit der letzten Änderung.
    pub(crate) edit_acc: f64,
    pub(crate) edit_last: f64,
    /// Höchste Rahmen-/Tabellenkennung, die die automatische Beschriftung schon gesehen hat (`None` = noch nicht gestartet).
    pub(crate) ac_seen: Option<u32>,
    /// Die nächste Änderung darf geschützte Bereiche ändern (Verzeichnis aktualisieren, Bereichsverknüpfung).
    pub(crate) prot_ok: bool,
    /// `begin` wurde seit dem letzten `changed` aufgerufen (nur dann wird auf geschützte Bereiche geprüft).
    pub(crate) began: bool,
    /// Hinweis, dass eine Änderung in einem geschützten Bereich zurückgenommen wurde.
    pub(crate) prot_hint: Option<String>,
    /// Gelesene Konkordanzdatei (Name, Inhalt) für den offenen Verzeichnisdialog.
    pub(crate) concord_in: Option<(String, String)>,

    /// Zusatzzustand: Mehrfachauswahl, Blockauswahl, Name des laufenden Befehls.
    pub zu: auswahl::Zusatz,
    /// Zuletzt benutzte Dokumente (Name, Datei); die App hält sie aktuell.
    pub recent_docs: Vec<(String, crate::platform::FileRef)>,
    pub canvas: canvas::State,
    pub side: sidebar::State,
    pub menu: menubar::State,
    pub rulers: ruler::State,
    /// Anpassung (Aufzeichnung, Fensterliste, Kommentar-Bearbeitung).
    pub cu: custom::State,
    /// Zweite Ansicht desselben Dokuments (geteilt nebeneinander).
    pub pane: Option<Box<fenster::Pane>>,
    /// Die aktive Ansicht sitzt rechts (nach Klick in die zweite Ansicht).
    pub pane_flip: bool,
    /// Live-Zusammenarbeit (nur bei Dokumenten auf dem Server).
    pub live: Option<live::WLive>,
}

impl Writer {
    /// Öffnet ein Textdokument; `file` = Ziel für Autosave.
    pub fn open(doc: Document, file: Option<FileRef>) -> Writer {
        let mut doc = doc;
        let mut d = doc.text.take().map(|v| Doc::from_json(&v)).unwrap_or_default();
        d.repair();
        // gebundene Tabellen-Steuerelemente zeigen den Stand der Datenquelle (still, ohne Dialog)
        owndraw_core::ownwrite::forms::sync_bound(&mut d);
        let start = owndraw_core::ownwrite::nav::story_start(&d, owndraw_core::ownwrite::BODY);
        let mut autosave = Autosave::new(file);
        if doc.meta.read_only {
            autosave.set_read_only(true);
        }
        Writer {
            doc,
            d,
            engine: Engine::new(),
            lay: Layout::default(),
            rev: 1,
            lay_rev: 0,
            autosave,
            cur: start,
            anchor: start,
            origin: start,
            cells: None,
            frame: None,
            frame_extra: Vec::new(),
            group_open: 0,
            bullet_img: None,
            fill_img: None,
            goal_x: None,
            pend: None,
            sel_mode: 0,
            overwrite: false,
            preedit: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: (Edit::Other, 0.0, start),
            last_cmd: None,
            clip: None,
            brush: None,
            brush_multi: false,
            brush_para: None,
            chain_from: None,
            view: View::default(),
            find: Find::default(),
            geo: Geo::default(),
            reveal: false,
            goto_page: None,
            palette: None,
            rename: None,
            dlg: None,
            author: "Ich".into(),
            merge_row: None,
            form_rec: None,
            form_inline: false,
            objekt: Default::default(),
            draw_tool: None,
            poly: Vec::new(),
            poly_page: 0,
            edit_pts: None,
            ac_user: None,
            ac_lang: Vec::new(),
            opts: Default::default(),
            folds: Vec::new(),
            whats_this: false,
            ac: Default::default(),
            tip_due: false,
            tip: None,
            pending_save: None,
            mail_job: None,
            refocus: false,
            crop: None,
            last_colors: [0xFFC9211E, 0xFFFFFF00, 0, 0],
            paste_plain: false,
            doc_focus: false,
            fmt_cache: Default::default(),
            demo_cmds: Vec::new(),
            demo_side: None,
            formula_bar: None,
            ctl_edit: None,
            ctl_pick: None,
            calc_rev: 0,
            cell_watch: None,
            notice: None,
            started: false,
            zu: Default::default(),
            recent_docs: Vec::new(),
            edit_acc: 0.0,
            edit_last: 0.0,
            ac_seen: None,
            prot_ok: false,
            began: false,
            prot_hint: None,
            concord_in: None,
            canvas: Default::default(),
            side: Default::default(),
            menu: Default::default(),
            rulers: Default::default(),
            cu: Default::default(),
            pane: None,
            pane_flip: false,
            live: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.doc.meta.name
    }

    pub fn file(&self) -> Option<&FileRef> {
        self.autosave.target()
    }

    /// Dokument mit aktuellem Text (Speichern, Kopie).
    pub fn snapshot_doc(&self) -> Document {
        let mut d = self.doc.clone();
        d.text = Some(self.d.to_json());
        d
    }

    /// Umgebung für Satz und Felder.
    pub fn cx(&self) -> Cx {
        let now = session::rfc3339_now();
        Cx {
            today: now.get(0..10).unwrap_or("2026-01-01").to_string(),
            now: now.get(11..19).unwrap_or("12:00:00").to_string(),
            file_name: self.doc.meta.name.clone(),
            show_changes: self.view.show_changes,
            show_hidden: self.view.hidden_paras || self.view.marks,
            field_names: self.view.field_names,
            merge_row: self.merge_row,
            user: self.opts.user.sender_parts(),
            collapse_spacing: !self.opts.compat.add_spacing,
            keep_top_space: self.opts.compat.top_spacing,
            tabs_from_margin: !self.opts.compat.tabs_relative,
            ..Cx::default()
        }
    }

    /// Umgebung für den Bildschirmsatz (mit Weblayout).
    pub fn screen_cx(&self) -> Cx {
        Cx { web: (self.view.web && self.view.web_w >= 60.0).then_some(self.view.web_w), ..self.cx() }
    }

    /// Satz für Druck und Export: im Weblayout ein eigener Satz mit Seiten, sonst der Bildschirmsatz.
    pub fn print_layout(&mut self) -> Layout {
        // Objekte mit „Nicht drucken“ bleiben an ihrem Platz, werden aber nicht gezeichnet
        if self.view.web || self.d.frames.values().any(|f| f.no_print) {
            owndraw_core::ownwrite::layout::layout(&self.d, &Cx { print: true, ..self.cx() })
        } else {
            self.layout().clone()
        }
    }

    fn job(&mut self) -> crate::autosave::Job {
        self.doc.meta.modified = session::rfc3339_now();
        // Bearbeitungszeit und Versionsnummer beim Speichern fortschreiben
        let secs = self.edit_acc.floor().max(0.0);
        self.edit_acc -= secs;
        self.d.meta.edit_secs = self.d.meta.edit_secs.saturating_add(secs as u64);
        self.d.meta.revision = self.d.meta.revision.saturating_add(1);
        let mut d = self.doc.clone();
        let td = self.d.clone();
        let cx = self.cx();
        // Nach „Speichern unter“ bzw. bei verschlüsselt geöffneten Dateien: im fremden Format weiterspeichern
        if let Some(f) = self.zu.sec.save_fmt {
            let (xo, pw, name) = (self.zu.xo.clone(), self.zu.sec.open_pw.clone(), self.doc.meta.name.clone());
            return crate::autosave::Job(Box::new(move || files::encode_doc(&td, &d.images.files, f, &name, &xo, &pw).unwrap_or_default()));
        }
        // Vorschaubild und JSON entstehen im Hintergrund
        crate::autosave::Job(Box::new(move || {
            let lay = owndraw_core::ownwrite::layout::layout(&td, &cx);
            d.thumb = owndraw_core::ownwrite::render::thumb(&td, &lay, &d.images.files);
            d.text = Some(td.to_json());
            session::serialize(&d).unwrap_or_default()
        }))
    }

    pub fn flush(&mut self, sh: &mut Shared) {
        if self.pending_save.take().is_some() {
            self.autosave.mark_changed(sh.now);
        }
        if self.autosave.is_dirty() {
            let job = self.job();
            self.autosave.flush(sh.now, || job, &*sh.platform);
        }
        if let Some(e) = self.autosave.error() {
            sh.toast_for(e, 4.0);
        }
    }

    fn tick(&mut self, sh: &mut Shared) {
        if let Some(t) = self.pending_save {
            if sh.now - t >= self.opts.autosave_secs as f64 {
                self.pending_save = None;
                self.autosave.mark_changed(sh.now);
            }
        }
        if self.autosave.next_due(sh.now).is_some_and(|t| t <= sh.now) {
            let job = self.job();
            self.autosave.tick(sh.now, || job, &*sh.platform);
        }
    }

    pub fn rename_to(&mut self, name: String, now: f64) {
        if !name.trim().is_empty() && name != self.doc.meta.name {
            self.doc.meta.name = name.trim().to_string();
            self.touch(now);
        }
    }

    /// Aktueller Satz (wird bei Bedarf neu berechnet).
    pub fn layout(&mut self) -> &Layout {
        if self.lay_rev != self.rev {
            // Bildschirmsatz (Weblayout) auch für die eingeklappte Gliederung
            let mut cx = self.screen_cx();
            self.lay = match extra::folded_view(&self.d, &self.folds) {
                Some(fd) => {
                    cx.show_hidden = false;
                    self.engine.layout(&fd, &cx)
                }
                None => self.engine.layout(&self.d, &cx),
            };
            self.lay_rev = self.rev;
        }
        &self.lay
    }

    /// Der zuletzt berechnete Satz, ohne neu zu rechnen (kann ein Bild alt sein).
    pub fn lay(&self) -> &Layout {
        &self.lay
    }

    /// Satz verwerfen (Ansichtsschalter, die den Satz ändern: Feldnamen, Änderungen anzeigen …).
    pub fn relayout(&mut self) {
        self.rev += 1;
    }

    /// Dokument wurde geändert (ohne Auswahlkorrektur): neu setzen und speichern.
    pub(crate) fn touch(&mut self, now: f64) {
        self.rev += 1;
        // Pausen über 5 Minuten zählen nicht zur Bearbeitungszeit
        let gap = now - self.edit_last;
        if self.edit_last > 0.0 && gap > 0.0 && gap < 300.0 {
            self.edit_acc += gap;
        }
        self.edit_last = now;
        if self.opts.autosave_secs == 0 {
            self.autosave.mark_changed(now);
        } else if self.pending_save.is_none() {
            self.pending_save = Some(now);
        }
        if !matches!(self.file(), Some(FileRef::Uri(u)) if u.starts_with("srv:")) {
            crate::platform::note_unsaved(true);
        }
    }

    /// Dokument schreibgeschützt (Datei, Bearbeitungsmodus aus, Druckvorschau oder Dokumentschutz)?
    pub fn read_only(&self) -> bool {
        self.doc.meta.read_only || self.view.read_only || self.view.preview || self.live.as_ref().is_some_and(|l| l.view_only()) || (self.protected() && self.d.set.protect_mode != 2)
    }

    /// Ist das Dokument geschützt („Dokument schützen“)?
    pub fn protected(&self) -> bool {
        !self.d.set.protect.is_empty()
    }

    /// Schutzstufe, falls geschützt: 0 nur lesen, 1 nur Kommentare, 2 nur Änderungen aufzeichnen, 3 nur Formulare.
    pub fn protect_mode(&self) -> Option<u8> {
        self.protected().then_some(self.d.set.protect_mode.min(3))
    }

    /// Dürfen Formularfelder ausgefüllt werden (nicht bei Datei-/Ansichtsschreibschutz, Vorschau, „nur lesen“ und
    /// „nur Kommentare“)?
    pub fn forms_ok(&self) -> bool {
        !(self.doc.meta.read_only || self.view.read_only || self.view.preview) && matches!(self.protect_mode(), None | Some(2) | Some(3))
    }

    /// Prüft Zellschutz und Formelzellen an der Schreibmarke (und im Zellbereich). `true` = gesperrt; setzt dann einen
    /// Hinweis.
    pub fn cell_locked(&mut self) -> bool {
        let mut stories: Vec<u32> = vec![self.cur.s];
        if self.has_text_sel() {
            stories.push(self.anchor.s);
        }
        if let Some(cs) = self.cells {
            let (r0, c0, r1, c1) = cs.rect();
            if let Some(t) = self.d.table(cs.story, cs.b) {
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        if let Some(x) = t.cell(r, c) {
                            stories.push(x.story);
                        }
                    }
                }
            }
        }
        let lock = stories.iter().filter_map(|s| owndraw_core::ownwrite::table::cell_lock(&self.d, *s)).min_by_key(|l| !*l);
        match lock {
            Some(true) => {
                self.notice = Some("Die Zelle ist geschützt. Hebe den Schutz auf: Tabelle ▸ Zellschutz aufheben.".into());
                true
            }
            Some(false) => {
                self.notice = Some("Die Zelle enthält eine Formel. Bearbeite sie in der Formelleiste (F2).".into());
                true
            }
            None => false,
        }
    }

    /// Zellen pflegen: Eingabe beim Verlassen einer Zelle übernehmen (Zahlen erkennen und formatieren), Formeln neu
    /// berechnen. Läuft einmal je Bild vor dem Zeichnen; ändert das Dokument ohne eigenen Verlaufsschritt.
    pub(crate) fn tick_tables(&mut self, now: f64) {
        use owndraw_core::ownwrite::table;
        let cur_cell = table::cell_pos(&self.d, self.cur.s).map(|_| self.cur.s);
        let mut changed = false;
        if let Some((s, rev0, dirty)) = self.cell_watch {
            let mut dirty = dirty;
            if self.rev != rev0 && self.d.stories.contains_key(&s) && cur_cell == Some(s) {
                // während der Eingabe zählt der Text, nicht der alte Wert
                dirty = true;
                changed |= table::clear_val(&mut self.d, s);
            }
            if cur_cell != Some(s) {
                if dirty && self.d.stories.contains_key(&s) {
                    changed |= table::clear_val(&mut self.d, s);
                    let rec = self.d.set.num_recognize;
                    changed |= table::commit_cell(&mut self.d, s, rec);
                }
                self.cell_watch = None;
            } else {
                self.cell_watch = Some((s, self.rev, dirty));
            }
        }
        if self.cell_watch.is_none() {
            if let Some(s) = cur_cell {
                self.cell_watch = Some((s, self.rev, false));
            }
        }
        if changed {
            self.rev += 1;
        }
        if self.rev != self.calc_rev || changed {
            if table::recalc_all(&mut self.d) {
                self.rev += 1;
                changed = true;
            }
            self.calc_rev = self.rev;
        }
        if changed {
            if let Some((s, _, d)) = self.cell_watch {
                self.cell_watch = Some((s, self.rev, d));
            }
            self.fix_sel();
            self.touch_quiet(now);
        }
    }

    /// Wie `touch`, ohne den Zähler zu erhöhen (wurde schon erhöht): nur Autosave vormerken.
    fn touch_quiet(&mut self, now: f64) {
        self.autosave.mark_changed(now);
    }

    fn start(&mut self, sh: &mut Shared, ctx: &egui::Context) {
        if self.started {
            return;
        }
        self.started = true;
        self.opts = opts::Opts::load(sh);
        self.author = ops::author(sh);
        if !self.opts.user.full_name().is_empty() {
            self.author = self.opts.user.full_name();
        }
        self.apply_opts(sh, ctx);
        // Neues leeres Dokument: Grundschriften aus den Optionen übernehmen
        let fresh = self.d.body().blocks.len() == 1 && self.d.body().para(0).is_some_and(|p| p.text().is_empty());
        if fresh && !self.read_only() && self.demo_cmds.is_empty() && self.opts.fonts.iter().any(|f| !f.name.trim().is_empty() || f.size > 0.0) {
            self.apply_base_fonts(sh.now);
        }
        // verknüpfte Bilder neu lesen (nicht im Schreibschutz und nicht in Vorführungen)
        if !self.read_only() && self.demo_cmds.is_empty() && self.d.frames.values().any(|f| matches!(&f.kind, owndraw_core::ownwrite::FrameKind::Image(im) if !im.src.is_empty())) {
            let (ok, bad) = files::update_links(self, sh);
            if bad > 0 {
                sh.toast(&format!("{bad} verknüpfte Bilder nicht lesbar – das eingebettete Bild wird gezeigt."));
            }
            let _ = ok;
        }
        self.tip_due = self.opts.tip_start && self.demo_cmds.is_empty() && self.demo_side.is_none() && !self.read_only();
        self.view.sidebar = self.demo_side.unwrap_or(!narrow(ctx) && ctx.content_rect().width() >= 1100.0);
        let demo = !self.demo_cmds.is_empty();
        for c in std::mem::take(&mut self.demo_cmds) {
            self.run(c, sh, ctx);
        }
        if !std::mem::replace(&mut self.cu.opened, true) && !self.read_only() {
            custom::fire(self, custom::Event::Open, sh, ctx);
            if !demo {
                globaldok::fire_load(self, sh, ctx);
            }
        }
        // XML-Formular: Datennavigator in der Seitenleiste bereitlegen (öffnet keinen Dialog)
        if !demo && !self.d.xforms.is_empty() {
            self.view.deck = Deck::XForms;
        }
        // Formular: im Entwurfsmodus öffnen bzw. gleich zum ersten Steuerelement
        if !demo {
            if self.d.set.form.open_design {
                self.view.design = true;
            } else if self.d.set.form.auto_focus && !self.read_only() {
                canvas::forms::focus_first(self);
            }
        }
    }

    /// Ein Bild des Textdokuments.
    pub fn ui(&mut self, ui: &mut egui::Ui, sh: &mut Shared) {
        canvas::ensure_fonts(ui.ctx());
        let ctx = ui.ctx().clone();
        self.start(sh, &ctx);
        self.tick(sh);
        globaldok::tick(self, sh);
        signatur::tick(self, sh);
        self.tick_tables(sh.now);
        // Bilder des Dokuments für den Flächen-Editor bereitstellen (nur bei Änderung neu kopieren)
        {
            let sig = (self.doc.images.files.len(), self.doc.images.files.values().map(|b| b.len()).sum::<usize>());
            let key = egui::Id::new("w-doc-images-sig");
            if ctx.data(|d| d.get_temp::<(usize, usize)>(key)) != Some(sig) {
                ctx.data_mut(|d| {
                    d.insert_temp(key, sig);
                    d.insert_temp(egui::Id::new("w-doc-images"), std::sync::Arc::new(self.doc.images.files.clone()));
                });
            }
        }
        // Bildfläche: Dateiwunsch des Flächen-Editors an die Shell, gewählten Namen zurückgeben
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("w-fill-img-pick"))).unwrap_or(false) {
            sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(files::Pick::FillImage), kinds: vec![FileKind::Image] });
        }
        if let Some(n) = self.fill_img.take() {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("w-fill-img-new"), n));
        }
        if let Some(t) = self.notice.take() {
            sh.toast(&t);
        }
        if self.ac_user.is_none() {
            self.ac_user = Some(dialogs::format::autocorrect_entries(sh));
            self.ac_lang = dialogs::format::autocorrect_lang_entries(sh);
            self.ac = dialogs::format::autocorrect_opts(sh);
            dialogs::tools::load_spell_settings(sh);
        }
        if self.dlg.is_none() && self.palette.is_none() && self.rename.is_none() {
            exec::shortcuts(self, &ctx, sh);
        }
        let chrome = !self.view.fullscreen;
        menubar::show(self, ui, sh);
        if chrome || self.view.preview {
            toolbar::show(self, ui, sh);
        }
        if self.view.statusbar && chrome {
            statusbar::show(self, ui, sh);
        }
        toolbar::formula_bar(self, ui, sh);
        toolbar::find_bar(self, ui, sh);
        if chrome && !self.view.preview {
            sidebar::show(self, ui, sh);
        }
        if self.view.rulers && chrome && !self.view.preview && !self.view.web {
            ruler::show(self, ui, sh);
        }
        let p = crate::style::pal();
        let desk = if p.dark { 0xFF1B1C20 } else { 0xFFEEF0F4 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::style::c(desk))).show(ui, |ui| fenster::central(self, ui, sh));
        // Live-Zusammenarbeit: abgleichen, fremde Schreibmarken, Teilen-Dialog
        live::frame(self, &ctx, sh);
        menubar::palette(self, &ctx, sh);
        if std::mem::take(&mut self.tip_due) && self.dlg.is_none() {
            self.tip = Some(dialogs::tools::tip_card(self));
        }
        if let Some(mut t) = self.tip.take() {
            // solange ein Dialog offen ist, wartet die Karte
            if (self.dlg.is_some() || t.show(&ctx, self, sh)) && self.tip.is_none() {
                self.tip = Some(t);
            }
        }
        if let Some(mut d) = self.dlg.take() {
            if d.show(&ctx, self, sh) && self.dlg.is_none() {
                self.dlg = Some(d);
            }
        }
        if self.pending_save.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        ziehen::finish(self, &ctx, sh);
        dialogs::insert::auto_caption(self, sh);
        if let Some(m) = self.prot_hint.take() {
            sh.toast_for(&m, 3.5);
        }
        if let Some(t) = self.autosave.next_due(sh.now) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((t - sh.now).clamp(0.05, 5.0)));
        }
    }

    /// Führt einen Befehl aus.
    pub fn run(&mut self, c: Cmd, sh: &mut Shared, ctx: &egui::Context) {
        exec::run(self, c, sh, ctx);
    }

    /// Ergebnis eines System-Dialogs.
    pub fn apply_pick(&mut self, sh: &mut Shared, purpose: PickPurpose, f: FileRef) {
        files::apply_pick(self, sh, purpose, f);
    }

    /// Demo-Zustände für Bildschirmfotos (`OWNDRAW_DEMO`).
    pub fn demo(&mut self, tokens: &[&str]) {
        demo::apply(self, tokens);
    }
}

/// Dateiarten für „Öffnen“ auf der Startseite (Word-Dateien nur, wenn nicht gesperrt).
pub fn open_kinds() -> Vec<FileKind> {
    let mut v = vec![FileKind::Owndraw, FileKind::Xopp];
    if !crate::locks::locked(owndraw_core::features::OFFICE) && !crate::locks::locked(owndraw_core::features::OFFICE_WORD) {
        v.push(FileKind::TextDoc);
    }
    v
}

#[cfg(test)]
mod shots {
    /// Rendert Bildschirmfotos von OwnWrite ohne Fenster (nur von Hand: `--ignored`).
    /// `WSHOT` = `name=bausteine[@BREITExHÖHE][!dunkel]` mit `;` getrennt, `WSHOT_DIR` = Zielordner.
    #[test]
    #[ignore]
    fn bild() {
        use crate::app::App;
        use crate::settings::{Settings, Theme};
        use crate::softraster::SoftPainter;
        let dir_out = std::env::var("WSHOT_DIR").unwrap_or_else(|_| "/tmp/wshot".into());
        std::fs::create_dir_all(&dir_out).unwrap();
        let spec = std::env::var("WSHOT").unwrap_or_else(|_| "writer=wfull".into());
        for one in spec.split(';').filter(|s| !s.trim().is_empty()) {
            let (name, rest) = one.split_once('=').unwrap_or((one, "wfull"));
            let dark = rest.contains("!dunkel");
            let rest = rest.replace("!dunkel", "");
            let (tokens, size) = rest.split_once('@').unwrap_or((&rest, "1280x800"));
            let (wd, ht) = size.split_once('x').map(|(a, b)| (a.parse::<f32>().unwrap_or(1280.0), b.parse::<f32>().unwrap_or(800.0))).unwrap_or((1280.0, 800.0));
            std::env::set_var("OWNDRAW_DEMO", tokens);
            let dir = tempfile::tempdir().unwrap();
            let mut st = Settings::default();
            st.theme = if dark { Theme::Dark } else { Theme::Light };
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), st, None);
            let ctx = egui::Context::default();
            app.open_writer_demo(&ctx, super::demo::sample(true), false);
            let mut sp = SoftPainter::new();
            let scale = 2.0;
            for i in 0..8 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(wd, ht))),
                    viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() })).collect(),
                    time: Some(0.05 * i as f64),
                    focused: true,
                    ..Default::default()
                };
                let mut o = ctx.run_ui(raw, |ui| app.frame_ui(ui));
                let prims = ctx.tessellate(std::mem::take(&mut o.shapes), o.pixels_per_point);
                sp.paint((wd * o.pixels_per_point) as usize, (ht * o.pixels_per_point) as usize, egui::Color32::WHITE, &prims, o.pixels_per_point, &mut o.textures_delta);
            }
            let ppp = ctx.pixels_per_point();
            let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| *p).collect();
            image::RgbaImage::from_raw((wd * ppp) as u32, (ht * ppp) as u32, flat).unwrap().save(format!("{dir_out}/{name}.png")).unwrap();
        }
    }
}
