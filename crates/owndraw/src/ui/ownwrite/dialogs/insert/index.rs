//! Verzeichnisse (Inhalt, Stichwort, Abbildungen, Tabellen, Literatur, eigene) und Verzeichniseinträge.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{caption, width};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use egui::{pos2, Align2};
use owndraw_core::ownwrite::{index, notes, Block, Doc, IndexDef, IndexKind, Inline, Layout, Pos, OBJ};

const KINDS: [(IndexKind, &str); 6] = [
    (IndexKind::Toc, "Inhaltsverzeichnis"),
    (IndexKind::Alphabetical, "Stichwortverzeichnis"),
    (IndexKind::Figures, "Abbildungsverzeichnis"),
    (IndexKind::Tables, "Tabellenverzeichnis"),
    (IndexKind::Bibliography, "Literaturverzeichnis"),
    (IndexKind::User, "Benutzerdefiniert"),
];

fn kind_title(k: IndexKind) -> &'static str {
    KINDS.iter().find(|(x, _)| *x == k).map(|(_, t)| *t).unwrap_or("Verzeichnis")
}

/// Dialog „Verzeichnis“ (einfügen oder bearbeiten).
pub struct IndexDlg {
    def: IndexDef,
    orig: IndexDef,
    sec: Option<u32>,
    cols: i32,
    orig_cols: i32,
    pos: Pos,
    lay: Layout,
    tab: usize,
    add_style: String,
    add_level: i32,
    preview: Vec<String>,
    key: Option<(IndexDef, i32)>,
}

impl IndexDlg {
    /// Bearbeitet das Verzeichnis an der Schreibmarke, sonst neues.
    pub fn new(w: &mut Writer) -> IndexDlg {
        let sec = index::index_at(&w.d, w.cur);
        let (def, cols) = match sec.and_then(|s| w.d.sections.get(&s)) {
            Some(s) => (s.index.clone().unwrap_or_default(), s.cols.n.max(1) as i32),
            None => (IndexDef::default(), 1),
        };
        let lay = w.layout().clone();
        IndexDlg { orig: def.clone(), def, sec, cols, orig_cols: cols, pos: w.cur, lay, tab: 0, add_style: String::new(), add_level: 1, preview: Vec::new(), key: None }
    }

    /// Erzeugt den Text des Verzeichnisses in einer Kopie des Dokuments.
    fn build(&self, doc: &Doc) -> Vec<String> {
        let mut d = doc.clone();
        let id = match self.sec {
            Some(id) => {
                if let Some(s) = d.sections.get_mut(&id) {
                    s.index = Some(self.def.clone());
                }
                index::update_index(&mut d, id, &self.lay);
                id
            }
            None => index::insert_index(&mut d, self.pos, self.def.clone(), &self.lay),
        };
        let mut out = Vec::new();
        for st in d.stories.values() {
            for b in &st.blocks {
                if b.sec() == id {
                    if let Block::Para(p) = b {
                        out.push(p.text().replace(OBJ, "").replace('\t', "   ···   "));
                    }
                }
            }
        }
        out
    }

    fn leveled(&self) -> bool {
        matches!(self.def.kind, IndexKind::Toc | IndexKind::User)
    }
}

impl Dialog for IndexDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let cur_key = (self.def.clone(), self.cols);
        if self.key.as_ref() != Some(&cur_key) {
            self.preview = self.build(&w.d);
            self.key = Some(cur_key);
        }
        let styles: Vec<String> = w.d.styles.para.iter().map(|s| s.name.clone()).collect();
        let narrow = super::super::super::narrow(ctx);
        let title = if self.sec.is_some() { "Verzeichnis bearbeiten" } else { "Verzeichnis einfügen" };
        let r = widgets::Dlg::new("w-index", title).width(width(ctx, 600.0)).ok(if self.sec.is_some() { "Übernehmen" } else { "Einfügen" }).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Verzeichnis", "Erzeugen aus", "Einträge"]);
            match self.tab {
                0 => {
                    widgets::group(ui, "Verzeichnis", |ui| {
                        widgets::row(ui, "Art", |ui| {
                            let old = self.def.kind;
                            if widgets::combo(ui, "w-index-kind", &mut self.def.kind, &KINDS) {
                                if self.def.title.trim().is_empty() || self.def.title == kind_title(old) || (old == IndexKind::User && self.def.title == "Verzeichnis") {
                                    self.def.title = kind_title(self.def.kind).to_string();
                                }
                            }
                        });
                        widgets::row(ui, "Titel", |ui| widgets::text(ui, &mut self.def.title, "Überschrift des Verzeichnisses"));
                        if self.def.kind == IndexKind::User {
                            widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.def.name, "Name des eigenen Verzeichnisses"));
                        }
                        widgets::check(ui, &mut self.def.protect, "Vor manuellen Änderungen schützen");
                    });
                    widgets::group(ui, "Umfang", |ui| {
                        if self.leveled() {
                            widgets::row(ui, "Ebenen bis", |ui| {
                                let mut l = self.def.levels.clamp(1, 10) as i32;
                                if widgets::int(ui, &mut l, 1..=10).changed() {
                                    self.def.levels = l as u8;
                                }
                            });
                        }
                        widgets::row(ui, "Spalten", |ui| widgets::int(ui, &mut self.cols, 1..=6));
                    });
                }
                1 => {
                    widgets::group(ui, "Erzeugen aus", |ui| match self.def.kind {
                        IndexKind::Toc | IndexKind::User => {
                            widgets::check(ui, &mut self.def.from_outline, "Gliederung (Überschriften)");
                            widgets::check(ui, &mut self.def.from_marks, "Verzeichnismarkierungen");
                            widgets::hint(ui, "Zusätzliche Absatzvorlagen, die als Eintrag zählen:");
                            let mut del = None;
                            for (i, (n, l)) in self.def.from_styles.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(format!("{n}: Ebene {l}")).size(fs::BODY).color(c(pal().text)));
                                    if crate::style::plain_btn(ui, "Entfernen", 28.0).clicked() {
                                        del = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = del {
                                self.def.from_styles.remove(i);
                            }
                            ui.horizontal_wrapped(|ui| {
                                widgets::combo_str(ui, "w-index-style", &mut self.add_style, &styles, 200.0);
                                widgets::int(ui, &mut self.add_level, 1..=10);
                                if crate::style::outline_btn(ui, "Hinzufügen", 28.0).clicked() && !self.add_style.is_empty() && !self.def.from_styles.iter().any(|(n, _)| *n == self.add_style) {
                                    self.def.from_styles.push((self.add_style.clone(), self.add_level.clamp(1, 10) as u8));
                                }
                            });
                        }
                        IndexKind::Alphabetical => {
                            widgets::hint(ui, "Das Stichwortverzeichnis entsteht aus deinen Verzeichniseinträgen (Einfügen > Verzeichniseintrag).");
                        }
                        IndexKind::Figures | IndexKind::Tables => {
                            let items: Vec<String> = ["Abbildung", "Tabelle", "Text", "Zeichnung"].iter().map(|s| s.to_string()).collect();
                            widgets::row(ui, "Kategorie", |ui| {
                                let mut cat = if self.def.cat.is_empty() { if self.def.kind == IndexKind::Figures { "Abbildung".to_string() } else { "Tabelle".to_string() } } else { self.def.cat.clone() };
                                if widgets::combo_edit(ui, "w-index-cat", &mut cat, &items, 200.0) {
                                    self.def.cat = cat;
                                }
                            });
                            widgets::hint(ui, "Es werden alle Beschriftungen dieser Kategorie aufgeführt.");
                        }
                        IndexKind::Bibliography => widgets::hint(ui, "Das Literaturverzeichnis zeigt alle Quellen aus der Literaturdatenbank (Einfügen > Literaturdatenbank)."),
                    });
                }
                _ => {
                    widgets::group(ui, "Aufbau der Einträge", |ui| {
                        if matches!(self.def.kind, IndexKind::Bibliography | IndexKind::Alphabetical) {
                            widgets::hint(ui, "Diese Art hat einen festen Aufbau.");
                        } else {
                            widgets::check(ui, &mut self.def.page_numbers, "Seitenzahl");
                            ui.add_enabled_ui(self.def.page_numbers, |ui| {
                                widgets::row(ui, "Füllzeichen", |ui| {
                                    let items = [('.', "Punkte"), ('-', "Striche"), ('_', "Linie"), (' ', "Keine")];
                                    widgets::combo(ui, "w-index-leader", &mut self.def.leader, &items);
                                });
                            });
                            widgets::check(ui, &mut self.def.links, "Einträge als Link (Klick springt zur Stelle)");
                        }
                        widgets::hint(ui, "Aufbau und Aussehen je Ebene kommen von den Verzeichnisvorlagen („Verzeichnis 1“ bis „Verzeichnis 10“ in den Formatvorlagen).");
                    });
                }
            }
            widgets::group(ui, "Vorschau", |ui| {
                let (rect, p) = widgets::preview(ui, egui::vec2(ui.available_width(), if narrow { 120.0 } else { 150.0 }));
                let mut y = rect.top() + 8.0;
                for l in &self.preview {
                    if y > rect.bottom() - 10.0 {
                        break;
                    }
                    p.text(pos2(rect.left() + 10.0, y), Align2::LEFT_TOP, l, egui::FontId::proportional(fs::SMALL + 1.0), c(pal().text));
                    y += 16.0;
                }
                if self.preview.is_empty() {
                    p.text(rect.center(), Align2::CENTER_CENTER, "Noch keine Einträge", egui::FontId::proportional(fs::SMALL), c(pal().dim));
                }
            });
        });
        match r {
            Done::Ok => {
                let (def, cols, lay) = (self.def.clone(), self.cols.clamp(1, 6) as u8, self.lay.clone());
                let pos = self.pos;
                let id = match self.sec {
                    Some(id) => {
                        w.apply(sh.now, |d| {
                            if let Some(s) = d.sections.get_mut(&id) {
                                s.protect = def.protect;
                                s.cols.n = cols;
                                s.index = Some(def);
                            }
                            index::update_index(d, id, &lay);
                        });
                        id
                    }
                    None => w.apply(sh.now, |d| {
                        let id = index::insert_index(d, pos, def, &lay);
                        if let Some(s) = d.sections.get_mut(&id) {
                            s.cols.n = cols;
                        }
                        id
                    }),
                };
                // zweiter Durchgang: Seitenzahlen verschieben sich durch das Verzeichnis selbst
                w.relayout();
                let lay2 = w.layout().clone();
                index::update_index(&mut w.d, id, &lay2);
                w.relayout();
                false
            }
            Done::Extra(_) => {
                self.def = self.orig.clone();
                self.cols = self.orig_cols;
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

/// Ersetzt das eingebettete Element an `pos`.
fn replace_inline(d: &mut Doc, pos: Pos, inl: Inline) {
    let Some(p) = d.para_mut(pos) else { return };
    let mut rest = pos.o;
    for r in &mut p.runs {
        let n = r.len();
        if rest < n {
            if r.a.inl.is_some() {
                r.a.inl = Some(inl);
            }
            return;
        }
        rest -= n;
    }
}

/// Dialog „Verzeichniseintrag“ (einfügen oder bearbeiten); bleibt beim Einfügen offen.
pub struct IndexMarkDlg {
    edit: bool,
    pos: Pos,
    /// Verzeichnisse: (Kennung im Eintrag, Name).
    targets: Vec<(String, String)>,
    target: usize,
    entry: String,
    key: String,
    level: i32,
    main: bool,
    all: bool,
}

impl IndexMarkDlg {
    /// `edit`: Eintrag an der Schreibmarke ändern.
    pub fn new(w: &Writer, edit: bool) -> IndexMarkDlg {
        let mut targets = vec![(String::new(), "Stichwortverzeichnis".to_string()), ("toc".to_string(), "Inhaltsverzeichnis".to_string())];
        for (_, d) in index::indexes(&w.d) {
            if d.kind == IndexKind::User && !d.name.is_empty() && !targets.iter().any(|(k, _)| *k == d.name) {
                targets.push((d.name.clone(), d.name.clone()));
            }
        }
        let mut d = IndexMarkDlg { edit, pos: w.cur, targets, target: 0, entry: String::new(), key: String::new(), level: 1, main: false, all: false };
        if edit {
            if let Some((p, Inline::IndexMark { entry, key, index, level })) = w.inline_near() {
                d.pos = p;
                d.entry = entry.clone();
                d.key = key.clone();
                d.level = (*level as i32).max(1);
                d.main = *level > 0;
                d.target = match d.targets.iter().position(|(k, _)| k == index) {
                    Some(i) => i,
                    None => {
                        d.targets.push((index.clone(), index.clone()));
                        d.targets.len() - 1
                    }
                };
            }
        } else if w.has_text_sel() {
            let (a, b) = w.sel();
            if a.s == b.s && a.b == b.b {
                d.entry = owndraw_core::ownwrite::edit::text_of(&w.d, a, b);
            }
        }
        d
    }
}

impl Dialog for IndexMarkDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let toc = self.targets.get(self.target).is_some_and(|(k, _)| k == "toc");
        let alpha = self.target == 0;
        let r = widgets::Dlg::new("w-indexmark", if self.edit { "Verzeichniseintrag bearbeiten" } else { "Verzeichniseintrag" })
            .width(width(ctx, 480.0))
            .ok(if self.edit { "Übernehmen" } else { "Einfügen" })
            .cancel(if self.edit { "Abbrechen" } else { "Schließen" })
            .ok_enabled(!self.entry.trim().is_empty())
            .show(ctx, |ui| {
                widgets::group(ui, "Eintrag", |ui| {
                    widgets::row(ui, "Verzeichnis", |ui| {
                        let items: Vec<(usize, &str)> = self.targets.iter().enumerate().map(|(i, (_, n))| (i, n.as_str())).collect();
                        widgets::combo(ui, "w-indexmark-target", &mut self.target, &items);
                    });
                    widgets::row(ui, "Eintrag", |ui| widgets::text(ui, &mut self.entry, "Text im Verzeichnis"));
                    if alpha {
                        widgets::row(ui, "1. Schlüssel", |ui| widgets::text(ui, &mut self.key, "Oberbegriff (freiwillig)"));
                        widgets::check(ui, &mut self.main, "Haupteintrag");
                    }
                    if toc {
                        widgets::row(ui, "Ebene", |ui| widgets::int(ui, &mut self.level, 1..=10));
                    }
                });
                if !self.edit {
                    widgets::group(ui, "Weitere Stellen", |ui| {
                        widgets::check(ui, &mut self.all, "Auf alle ähnlichen Texte anwenden");
                        caption(ui, "Setzt den Eintrag hinter jede Stelle, an der der Text vorkommt (Groß-/Kleinschreibung egal).");
                    });
                }
            });
        match r {
            Done::Ok => {
                let index_id = self.targets.get(self.target).map(|(k, _)| k.clone()).unwrap_or_default();
                let level = if toc { self.level.clamp(1, 10) as u8 } else if alpha && self.main { 1 } else { 0 };
                let (entry, key) = (self.entry.trim().to_string(), if alpha { self.key.trim().to_string() } else { String::new() });
                if self.edit {
                    let pos = self.pos;
                    w.apply(sh.now, |d| replace_inline(d, pos, Inline::IndexMark { entry, key, index: index_id, level }));
                    return false;
                }
                let at = if w.has_text_sel() { w.sel().1 } else { w.cur };
                let all = self.all;
                let n = w.apply(sh.now, |d| {
                    let mut n = 0;
                    if all {
                        let needle: Vec<char> = entry.chars().flat_map(|ch| ch.to_lowercase()).collect();
                        let mut hits: Vec<Pos> = Vec::new();
                        for (s, b) in d.reading_order() {
                            let Some(p) = d.story(s).para(b) else { continue };
                            let hay: Vec<char> = p.text().chars().map(|ch| ch.to_lowercase().next().unwrap_or(ch)).collect();
                            let nl = needle.len();
                            let mut i = 0;
                            while nl > 0 && i + nl <= hay.len() {
                                if hay[i..i + nl].iter().zip(&needle).all(|(a, b)| a == b) {
                                    hits.push(Pos::new(s, b, i + nl));
                                    i += nl;
                                } else {
                                    i += 1;
                                }
                            }
                        }
                        for p in hits.into_iter().rev() {
                            notes::insert_index_mark(d, p, &entry, &key, &index_id, level);
                            n += 1;
                        }
                    }
                    if n == 0 {
                        notes::insert_index_mark(d, at, &entry, &key, &index_id, level);
                        n = 1;
                    }
                    n
                });
                sh.toast(&if n == 1 { "Verzeichniseintrag eingefügt".to_string() } else { format!("{n} Verzeichniseinträge eingefügt") });
                true
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}
