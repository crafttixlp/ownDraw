//! Dialoge der Gruppe „Format“: Zeichen, Absatz, Aufzählung und Nummerierung, Formatvorlagen, Kapitel- und
//! Zeilennummerierung, Sprache, AutoKorrektur, AutoText.
//!
//! Gemeinsames Prinzip: Ein Dialog zeigt den aufgelösten Wert der Auswahl (`w.fmt()`), merkt sich aber in `Ed::set`
//! nur die Felder, die der Mensch angefasst hat. Nur diese werden bei „OK“ geschrieben (`Ed::unset` = zurückgesetzt).

/// Feld mit Wertregler: `fld!(ed, size, 12.0, |v| widgets::num(ui, &mut v, ..).changed())` – `v` ist der aktuelle
/// Wert (gemischt = Vorgabe); bei Änderung landet er in `cur` (Anzeige) und `set` (wird geschrieben).
macro_rules! fld {
    ($ed:expr, $f:ident, $def:expr, |$v:ident| $body:expr) => {{
        let mut $v = $ed.cur.$f.clone().unwrap_or($def);
        if $body {
            $ed.cur.$f = Some($v.clone());
            $ed.set.$f = Some($v);
            true
        } else {
            false
        }
    }};
}

/// Schalter: Kästchen, bei gemischtem Wert Dreifach-Kästchen.
macro_rules! flag {
    ($ui:expr, $ed:expr, $f:ident, $label:expr) => {{
        match $ed.cur.$f {
            Some(mut b) => {
                if widgets::check($ui, &mut b, $label) {
                    $ed.cur.$f = Some(b);
                    $ed.set.$f = Some(b);
                }
            }
            None => {
                let mut t = None;
                if widgets::tri($ui, &mut t, $label) {
                    $ed.cur.$f = t;
                    $ed.set.$f = t;
                }
            }
        }
    }};
}

mod autotext;
mod chars;
mod lists;
mod misc;
pub use misc::{add_autocorrect, autocorrect_entries, autocorrect_lang_entries, autocorrect_opts};
pub use autotext::lookup as autotext_lookup;
mod para;
mod styles;

use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use crate::ui::ownwrite::widgets;
use egui::Ui;
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{CharProps, ParaProps};

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    match c {
        Cmd::CharDialog => Some(Box::new(chars::CharDlg::new(w))),
        Cmd::ParaDialog => Some(Box::new(para::ParaDlg::new(w))),
        Cmd::BulletsDialog => Some(Box::new(lists::BulletsDlg::new(w))),
        Cmd::EditStyle | Cmd::NewStyle => Some(Box::new(styles::StyleDlg::new(w, c == Cmd::NewStyle))),
        Cmd::OutlineNumbering => Some(Box::new(lists::OutlineDlg::new(w))),
        Cmd::LineNumbering => Some(Box::new(misc::LineNumDlg::new(w))),
        Cmd::LangSelection | Cmd::LangPara | Cmd::LangAll => Some(Box::new(misc::LangDlg::new(w, c))),
        Cmd::AutoCorrectDialog => Some(Box::new(misc::AutoCorrectDlg::new(sh))),
        Cmd::AutoText => Some(Box::new(autotext::AutoTextDlg::new(w, sh))),
        _ => None,
    }
}

/// Wunschbreite eines Dialogs: am Handy ganze Breite (der Rahmen begrenzt auf den Bildschirm).
pub(super) fn dw(ctx: &egui::Context, w: f32) -> f32 {
    if crate::ui::ownwrite::narrow(ctx) { 4000.0 } else { w }
}

/// Eigenschaften, die ein Dialog bearbeitet (Zeichen oder Absatz).
pub trait Props: Clone + Default + PartialEq {
    /// Übernimmt die in `o` gesetzten Felder.
    fn put(&mut self, o: &Self);
    /// Löscht die in `o` gesetzten Felder.
    fn del(&mut self, o: &Self);
}
impl Props for CharProps {
    fn put(&mut self, o: &Self) {
        self.apply(o)
    }
    fn del(&mut self, o: &Self) {
        self.unset(o)
    }
}
impl Props for ParaProps {
    fn put(&mut self, o: &Self) {
        self.apply(o)
    }
    fn del(&mut self, o: &Self) {
        self.unset(o)
    }
}

/// Bearbeitungsstand: `cur` = Anzeige, `set` = angefasste Felder, `unset` = zurückgesetzte Felder, `orig` = beim Öffnen.
#[derive(Clone)]
pub struct Ed<P: Props> {
    pub cur: P,
    pub set: P,
    pub unset: P,
    pub orig: P,
}

impl<P: Props> Ed<P> {
    /// Neuer Stand mit den aufgelösten Werten `cur`.
    pub fn new(cur: P) -> Self {
        Ed { orig: cur.clone(), cur, set: P::default(), unset: P::default() }
    }
    /// Alles auf den Stand beim Öffnen.
    pub fn reset(&mut self) {
        self.cur = self.orig.clone();
        self.set = P::default();
        self.unset = P::default();
    }
}

/// Knopf „Auf Vorlage zurücksetzen“ für die Felder in `mask` (Felder beliebig gesetzt = betroffen).
pub fn reset_btn<P: Props>(ui: &mut Ui, ed: &mut Ed<P>, mask: P, label: &str) {
    let mut t = ed.unset.clone();
    t.put(&mask);
    let done = t == ed.unset;
    ui.horizontal_wrapped(|ui| {
        if style::outline_btn(ui, label, 30.0).on_hover_text("Nimmt die eigene Formatierung dieser Karte zurück").clicked() {
            ed.unset.put(&mask);
            ed.set.del(&mask);
        }
        if done {
            widgets::hint(ui, "Wird beim Bestätigen zurückgesetzt.");
        }
    });
}

/// Farbfeld für „0 = automatisch/keine“.
pub fn color0(ui: &mut Ui, id: &str, v: &mut u32, none: &str) -> bool {
    let mut o = if *v == 0 { None } else { Some(*v) };
    if widgets::color_btn(ui, id, &mut o, none) {
        *v = o.unwrap_or(0);
        true
    } else {
        false
    }
}

/// Auswahl eines Vorlagennamens; leerer Name = `none`.
pub fn name_combo(ui: &mut Ui, id: &str, v: &mut String, names: &[String], none: &str) -> bool {
    let mut items = vec![none.to_string()];
    items.extend(names.iter().cloned());
    let mut shown = if v.is_empty() { none.to_string() } else { v.clone() };
    if widgets::combo_str(ui, id, &mut shown, &items, 220.0) {
        *v = if shown == none { String::new() } else { shown };
        true
    } else {
        false
    }
}

/// Sprachen zur Auswahl: (BCP-47, Anzeigename).
pub const LANGS: &[(&str, &str)] = &[
    ("de-DE", "Deutsch (Deutschland)"),
    ("de-AT", "Deutsch (Österreich)"),
    ("de-CH", "Deutsch (Schweiz)"),
    ("en-US", "Englisch (USA)"),
    ("en-GB", "Englisch (Großbritannien)"),
    ("fr-FR", "Französisch"),
    ("es-ES", "Spanisch"),
    ("it-IT", "Italienisch"),
    ("nl-NL", "Niederländisch"),
    ("pt-PT", "Portugiesisch"),
    ("pl-PL", "Polnisch"),
    ("cs-CZ", "Tschechisch"),
    ("tr-TR", "Türkisch"),
    ("ru-RU", "Russisch"),
    ("zxx", "Keine (Rechtschreibung nicht prüfen)"),
];

/// Sprachauswahl; leer = „wie das Dokument“.
pub fn lang_combo(ui: &mut Ui, id: &str, code: &mut String) -> bool {
    let mut items: Vec<(usize, &str)> = vec![(0, "Wie das Dokument")];
    items.extend(LANGS.iter().enumerate().map(|(i, (_, l))| (i + 1, *l)));
    let mut i = if code.is_empty() { 0 } else { LANGS.iter().position(|(c, _)| c == code).map(|i| i + 1).unwrap_or(0) };
    if widgets::combo(ui, id, &mut i, &items) {
        *code = if i == 0 { String::new() } else { LANGS[i - 1].0.to_string() };
        true
    } else {
        false
    }
}

/// Namen der Vorlagen, die Karten zur Auswahl brauchen.
#[derive(Clone, Default)]
pub struct Names {
    pub para: Vec<String>,
    pub chr: Vec<String>,
    pub page: Vec<String>,
    pub list: Vec<String>,
    /// Bilder des Dokuments (für Bildflächen).
    pub imgs: std::sync::Arc<owndraw_core::ownwrite::io::Images>,
}

impl Names {
    /// Liest die Namen aus dem Dokument.
    pub fn of(w: &Writer) -> Names {
        let d = &w.d;
        Names { para: styleops::names(d, StyleKind::Para), chr: styleops::names(d, StyleKind::Char), page: styleops::names(d, StyleKind::Page), list: styleops::names(d, StyleKind::List), imgs: std::sync::Arc::new(w.doc.images.files.clone()) }
    }
}

/// Graue Zeile für Funktionen, die der Kern (noch) nicht kennt.
pub fn unavailable(ui: &mut Ui, what: &str) {
    ui.add_enabled_ui(false, |ui| {
        ui.label(egui::RichText::new(format!("{what} – noch nicht verfügbar")).size(fs::SMALL).color(c(pal().disabled)));
    });
}

/// Abstand zwischen Blöcken.
pub fn gap(ui: &mut Ui) {
    ui.add_space(sp::S);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ownwrite::demo;

    /// Alle Dialoge dieser Gruppe lassen sich öffnen und zeichnen.
    #[test]
    fn dialoge_oeffnen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let (sh, _, _) = app.parts();
        let mut w = Writer::open(demo::sample(true), None);
        let ctx = egui::Context::default();
        let cmds = [Cmd::CharDialog, Cmd::ParaDialog, Cmd::BulletsDialog, Cmd::EditStyle, Cmd::NewStyle, Cmd::OutlineNumbering, Cmd::LineNumbering, Cmd::LangSelection, Cmd::LangPara, Cmd::LangAll, Cmd::AutoCorrectDialog, Cmd::AutoText];
        for c in cmds {
            let mut d = open(c, &mut w, sh).unwrap_or_else(|| panic!("{c:?} öffnet nicht"));
            for _ in 0..2 {
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))), ..Default::default() };
                let mut out_ = ctx.run_ui(raw, |ui| {
                    d.show(ui.ctx(), &mut w, sh);
                });
                out_.textures_delta.clear();
            }
        }
        assert!(open(Cmd::Bold, &mut w, sh).is_none());
    }
}
