//! Querverweis: Auswahl von Ziel und Darstellung (auch eingebettet im Felddialog).

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{caption, head_label, headings, pick_list, snippet, width};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use owndraw_core::ownwrite::numbering::Numbers;
use owndraw_core::ownwrite::{fields, notes, Block, Field, Inline, Pos, RefShow, RefTarget, BODY};

/// Art des Ziels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Heading,
    Numbered,
    Bookmark,
    Footnote,
    Endnote,
    Figure,
    Table,
}

/// Arten in der Reihenfolge der Liste.
pub const KINDS: [(Kind, &str); 7] = [
    (Kind::Heading, "Überschriften"),
    (Kind::Numbered, "Nummerierte Absätze"),
    (Kind::Bookmark, "Textmarken"),
    (Kind::Footnote, "Fußnoten"),
    (Kind::Endnote, "Endnoten"),
    (Kind::Figure, "Abbildungen"),
    (Kind::Table, "Tabellen"),
];

/// Ziel in der Liste.
#[derive(Clone, Debug, PartialEq)]
pub enum Tgt {
    /// Absatz (Story, Block).
    Para(u32, usize),
    Bookmark(String),
    Note(u32),
}

/// Auswahl eines Querverweises: links Art, in der Mitte Liste mit Suche, rechts „Einfügen als“.
pub struct RefPick {
    pub kind: Kind,
    items: Vec<(String, Tgt)>,
    sel: Option<usize>,
    filter: String,
    pub show: RefShow,
}

impl RefPick {
    /// Neue Auswahl, zuerst Überschriften.
    pub fn new(w: &Writer) -> RefPick {
        let mut p = RefPick { kind: Kind::Heading, items: Vec::new(), sel: None, filter: String::new(), show: RefShow::Text };
        p.load(w);
        p
    }

    /// Liste der Ziele zur gewählten Art neu aufbauen.
    pub fn load(&mut self, w: &Writer) {
        let d = &w.d;
        let nums = Numbers::new(d);
        let mut v: Vec<(String, Tgt)> = Vec::new();
        match self.kind {
            Kind::Heading => {
                for h in headings(w) {
                    v.push((head_label(&h), Tgt::Para(BODY, h.b)));
                }
            }
            Kind::Numbered => {
                for (b, blk) in d.body().blocks.iter().enumerate() {
                    if let Block::Para(p) = blk {
                        if let Some(n) = nums.number(BODY, b) {
                            if d.styles.outline_level(p) == 0 {
                                v.push((format!("{n}  {}", snippet(&p.text(), 60)), Tgt::Para(BODY, b)));
                            }
                        }
                    }
                }
            }
            Kind::Bookmark => {
                for (n, _) in notes::bookmarks(d) {
                    v.push((n.clone(), Tgt::Bookmark(n)));
                }
            }
            Kind::Footnote | Kind::Endnote => {
                for id in notes::notes_in_order(d, self.kind == Kind::Endnote) {
                    let t = d.notes.get(&id).and_then(|n| d.story(n.story).para(0)).map(|p| p.text()).unwrap_or_default();
                    v.push((format!("{}  {}", nums.note(id), snippet(&t, 60)), Tgt::Note(id)));
                }
            }
            Kind::Figure | Kind::Table => {
                let cat = if self.kind == Kind::Figure { "Abbildung" } else { "Tabelle" };
                for (s, b) in d.reading_order() {
                    let Some(p) = d.story(s).para(b) else { continue };
                    if p.inlines().into_iter().any(|(_, i)| matches!(i, Inline::Field(Field::Seq { cat: c2 }) if c2 == cat)) {
                        v.push((snippet(&fields::display_text(d, &nums, s, b), 70), Tgt::Para(s, b)));
                    }
                }
            }
        }
        self.items = v;
        self.sel = None;
        self.fix_show();
    }

    /// Ist die Darstellung für diese Art erlaubt?
    fn allowed(&self, s: RefShow) -> bool {
        match s {
            RefShow::Label | RefShow::Caption => matches!(self.kind, Kind::Figure | Kind::Table),
            RefShow::Number => matches!(self.kind, Kind::Heading | Kind::Numbered | Kind::Figure | Kind::Table),
            _ => true,
        }
    }

    fn fix_show(&mut self) {
        if !self.allowed(self.show) {
            self.show = RefShow::Text;
        }
    }

    /// Wählt das Ziel eines vorhandenen Querverweises vor.
    pub fn preselect(&mut self, w: &Writer, target: &RefTarget, show: RefShow) {
        for (k, _) in KINDS {
            self.kind = k;
            self.load(w);
            let pos = self.items.iter().position(|(_, t)| match (t, target) {
                (Tgt::Para(s, b), RefTarget::Para(id)) => w.d.para(Pos::new(*s, *b, 0)).is_some_and(|p| p.id == *id),
                (Tgt::Bookmark(a), RefTarget::Bookmark(b)) => a == b,
                (Tgt::Note(a), RefTarget::Note(b)) => a == b && (k == Kind::Footnote || k == Kind::Endnote),
                _ => false,
            });
            if pos.is_some() {
                self.sel = pos;
                self.show = show;
                return;
            }
        }
        self.kind = Kind::Heading;
        self.load(w);
    }

    /// Hat die Auswahl ein Ziel?
    pub fn has_target(&self) -> bool {
        self.sel.is_some()
    }

    /// Das Feld zur Auswahl (vergibt bei Bedarf die Kennung des Zielabsatzes).
    pub fn field(&self, w: &mut Writer) -> Option<Field> {
        let (_, t) = self.items.get(self.sel?)?;
        let target = match t {
            Tgt::Para(s, b) => {
                let pos = Pos::new(*s, *b, 0);
                let have = w.d.para(pos)?.id;
                let id = if have != 0 {
                    have
                } else {
                    let id = w.d.id();
                    w.d.para_mut(pos)?.id = id;
                    id
                };
                RefTarget::Para(id)
            }
            Tgt::Bookmark(n) => RefTarget::Bookmark(n.clone()),
            Tgt::Note(i) => RefTarget::Note(*i),
        };
        Some(Field::Ref { target, show: self.show })
    }

    /// Zeichnet die drei Spalten (am Handy untereinander). Rückgabe: Doppelklick auf ein Ziel.
    pub fn ui(&mut self, ui: &mut egui::Ui, w: &Writer, narrow: bool) -> bool {
        let mut dbl = false;
        let mut kind_changed = false;
        let list_h = if narrow { 150.0 } else { 240.0 };
        let total = ui.available_width();
        if narrow {
            widgets::group(ui, "Art", |ui| {
                let mut k = self.kind;
                if widgets::combo(ui, "w-ref-kind", &mut k, &KINDS) {
                    self.kind = k;
                    kind_changed = true;
                }
            });
            if kind_changed {
                self.load(w);
            }
            widgets::group(ui, "Auswahl", |ui| dbl = self.list(ui, list_h));
            widgets::group(ui, "Verweis einfügen als", |ui| self.shows(ui));
            return dbl;
        }
        let (wl, wr) = (140.0, 190.0);
        let wm = (total - wl - wr - 24.0).max(160.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui(egui::vec2(wl, list_h + 30.0), |ui| {
                ui.set_width(wl);
                caption(ui, "Art");
                let labels: Vec<String> = KINDS.iter().map(|(_, l)| l.to_string()).collect();
                let mut i = KINDS.iter().position(|(k, _)| *k == self.kind).unwrap_or(0);
                if widgets::list_box(ui, "w-ref-kinds", &labels, &mut i, list_h + 4.0).0 {
                    self.kind = KINDS[i].0;
                    kind_changed = true;
                }
            });
            ui.allocate_ui(egui::vec2(wm, list_h + 40.0), |ui| {
                ui.set_width(wm);
                caption(ui, "Auswahl");
                if kind_changed {
                    self.load(w);
                }
                dbl = self.list(ui, list_h);
            });
            ui.allocate_ui(egui::vec2(wr, list_h + 40.0), |ui| {
                ui.set_width(wr);
                caption(ui, "Verweis einfügen als");
                self.shows(ui);
            });
        });
        dbl
    }

    fn list(&mut self, ui: &mut egui::Ui, h: f32) -> bool {
        let labels: Vec<String> = self.items.iter().map(|(l, _)| l.clone()).collect();
        let (_, dbl) = pick_list(ui, "w-ref-items", &labels, &mut self.sel, &mut self.filter, h);
        dbl && self.sel.is_some()
    }

    fn shows(&mut self, ui: &mut egui::Ui) {
        let head = matches!(self.kind, Kind::Heading);
        let opts: [(RefShow, &str); 6] = [
            (RefShow::Text, "Referenztext"),
            (RefShow::Page, "Seite"),
            (RefShow::Number, if head { "Kapitel (Nummer)" } else { "Nummer" }),
            (RefShow::AboveBelow, "Oberhalb/unterhalb"),
            (RefShow::Label, "Kategorie und Nummer"),
            (RefShow::Caption, "Beschriftungstext"),
        ];
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (s, l) in opts {
                let ok = self.allowed(s);
                ui.add_enabled_ui(ok, |ui| {
                    widgets::radio(ui, &mut self.show, s, l);
                });
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new(match self.show {
                RefShow::Text => "Der Text des Ziels.",
                RefShow::Page => "Die Seitenzahl des Ziels.",
                RefShow::Number => "Die Nummer des Ziels.",
                RefShow::AboveBelow => "„oben“ oder „unten“, je nach Lage.",
                RefShow::Label => "z. B. „Abbildung 3“.",
                RefShow::Caption => "Die ganze Beschriftung.",
            }).size(fs::CAPTION).color(c(pal().dim)));
        });
    }
}

/// Dialog „Querverweis“.
pub struct CrossRefDlg {
    pick: RefPick,
}

impl CrossRefDlg {
    /// Neuer Dialog, Überschriften zuerst.
    pub fn new(w: &Writer) -> CrossRefDlg {
        CrossRefDlg { pick: RefPick::new(w) }
    }
}

impl Dialog for CrossRefDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let narrow = super::super::super::narrow(ctx);
        let mut dbl = false;
        let r = widgets::Dlg::new("w-crossref", "Querverweis").width(width(ctx, 720.0)).ok("Einfügen").cancel("Schließen").ok_enabled(self.pick.has_target()).show(ctx, |ui| {
            dbl = self.pick.ui(ui, w, narrow);
        });
        if r == Done::Ok || dbl {
            if let Some(f) = self.pick.field(w) {
                w.insert_field(f, sh.now);
                sh.toast("Querverweis eingefügt");
            }
            return true;
        }
        r == Done::Open
    }
}
