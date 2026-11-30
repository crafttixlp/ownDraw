//! Literaturverweis und Literaturdatenbank.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{pick_list, snippet, width};
use crate::app::Shared;
use owndraw_core::ownwrite::index::{cite_text, source_entry};
use owndraw_core::ownwrite::{fields, Field, Inline, Pos, Source};

const KINDS: [&str; 8] = ["Buch", "Zeitschriftenartikel", "Aufsatz im Sammelband", "Konferenzbeitrag", "Bericht", "Abschlussarbeit", "Webseite", "Sonstiges"];

/// Formular für eine Quelle.
fn source_form(ui: &mut egui::Ui, s: &mut Source) {
    widgets::group(ui, "Quelle", |ui| {
        widgets::row(ui, "Kurzbezeichnung", |ui| widgets::text(ui, &mut s.key, "z. B. Mül20"));
        widgets::row(ui, "Art", |ui| {
            let items: Vec<String> = KINDS.iter().map(|k| k.to_string()).collect();
            let mut k = if s.kind.is_empty() { KINDS[0].to_string() } else { s.kind.clone() };
            if widgets::combo_edit(ui, "w-src-kind", &mut k, &items, 220.0) {
                s.kind = k;
            }
        });
        widgets::row(ui, "Autor", |ui| widgets::text(ui, &mut s.author, "Vorname Nachname"));
        widgets::row(ui, "Titel", |ui| widgets::text(ui, &mut s.title, "Titel des Werks"));
        widgets::row(ui, "Jahr", |ui| widgets::text(ui, &mut s.year, "2020"));
        widgets::row(ui, "Verlag", |ui| widgets::text(ui, &mut s.publisher, ""));
        widgets::row(ui, "Ort", |ui| widgets::text(ui, &mut s.place, ""));
        widgets::row(ui, "Seiten", |ui| widgets::text(ui, &mut s.pages, "z. B. 12–18"));
        widgets::row(ui, "Adresse (URL)", |ui| widgets::text(ui, &mut s.url, "https://"));
    });
    egui::CollapsingHeader::new("Weitere Angaben").id_salt("w-src-more").default_open(!(s.editor.is_empty() && s.journal.is_empty() && s.isbn.is_empty() && s.doi.is_empty() && s.note.is_empty())).show(ui, |ui| {
        widgets::row(ui, "Herausgeber", |ui| widgets::text(ui, &mut s.editor, ""));
        widgets::row(ui, "Zeitschrift", |ui| widgets::text(ui, &mut s.journal, "Name der Zeitschrift"));
        widgets::row(ui, "Reihe", |ui| widgets::text(ui, &mut s.series, ""));
        widgets::row(ui, "Band", |ui| widgets::text(ui, &mut s.volume, "z. B. 12"));
        widgets::row(ui, "Monat", |ui| widgets::text(ui, &mut s.month, "z. B. März"));
        widgets::row(ui, "Auflage", |ui| widgets::text(ui, &mut s.edition, "z. B. 2"));
        widgets::row(ui, "Institution", |ui| widgets::text(ui, &mut s.institution, "Hochschule, Behörde …"));
        widgets::row(ui, "ISBN", |ui| widgets::text(ui, &mut s.isbn, "978-…"));
        widgets::row(ui, "DOI", |ui| widgets::text(ui, &mut s.doi, "10.…"));
        widgets::row(ui, "Anmerkung", |ui| widgets::text(ui, &mut s.note, ""));
    });
}

fn source_label(s: &Source) -> String {
    let rest = [s.author.trim(), s.title.trim()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(": ");
    format!("{}   {}", cite_text(s), snippet(&rest, 60))
}

/// Dialog „Literaturverweis“: Quelle wählen oder neu anlegen.
pub struct CiteDlg {
    tab: usize,
    sel: Option<usize>,
    filter: String,
    new: Source,
}

impl CiteDlg {
    /// Ohne Quellen in der Datenbank beginnt der Dialog mit „Neue Quelle“.
    pub fn new(w: &Writer) -> CiteDlg {
        CiteDlg { tab: usize::from(w.d.sources.is_empty()), sel: if w.d.sources.is_empty() { None } else { Some(0) }, filter: String::new(), new: Source { kind: KINDS[0].into(), ..Source::default() } }
    }
}

impl Dialog for CiteDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let labels: Vec<String> = w.d.sources.iter().map(source_label).collect();
        let ok = if self.tab == 0 { self.sel.is_some() } else { !self.new.key.trim().is_empty() || !self.new.title.trim().is_empty() };
        let mut dbl = false;
        let r = widgets::Dlg::new("w-cite", "Literaturverweis").width(width(ctx, 540.0)).ok("Einfügen").enter_ok(self.tab == 0).ok_enabled(ok).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Aus der Datenbank", "Neue Quelle"]);
            if self.tab == 0 {
                widgets::group(ui, "Quelle wählen", |ui| {
                    dbl = pick_list(ui, "w-cite-list", &labels, &mut self.sel, &mut self.filter, 220.0).1;
                });
                if let Some(s) = self.sel.and_then(|i| w.d.sources.get(i)) {
                    widgets::hint(ui, &source_entry(s));
                }
            } else {
                source_form(ui, &mut self.new);
            }
        });
        if r == Done::Ok || (dbl && self.tab == 0) {
            let id = if self.tab == 0 {
                self.sel.and_then(|i| w.d.sources.get(i)).map(|s| s.id)
            } else {
                let mut s = self.new.clone();
                s.id = w.d.id();
                if s.key.trim().is_empty() {
                    s.key = format!("Q{}", w.d.sources.len() + 1);
                }
                let id = s.id;
                w.d.sources.push(s);
                Some(id)
            };
            if let Some(id) = id {
                w.insert_field(Field::Cite { source: id }, sh.now);
            }
            return false;
        }
        r == Done::Open
    }
}

/// Dialog „Literaturdatenbank“: alle Quellen mit Formular.
pub struct SourcesDlg {
    list: Vec<Source>,
    orig: Vec<Source>,
    sel: Option<usize>,
    filter: String,
}

impl SourcesDlg {
    /// Kopie der Quellen des Dokuments.
    pub fn new(w: &Writer) -> SourcesDlg {
        SourcesDlg { list: w.d.sources.clone(), orig: w.d.sources.clone(), sel: if w.d.sources.is_empty() { None } else { Some(0) }, filter: String::new() }
    }
}

impl Dialog for SourcesDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let narrow = super::super::super::narrow(ctx);
        let labels: Vec<String> = self.list.iter().map(source_label).collect();
        w.objekt.src_dlg = true;
        if let Some(inc) = w.objekt.src_in.take() {
            let n = inc.len();
            let mut inc = inc;
            for s in inc.iter_mut() {
                s.id = w.d.id();
            }
            let (a, r) = owndraw_core::ownwrite::bib::merge(&mut self.list, inc);
            sh.toast(&format!("Literatur übernommen: {a} neu, {r} ersetzt (von {n})"));
            if self.sel.is_none() && !self.list.is_empty() {
                self.sel = Some(0);
            }
        }
        let mut exch = 0u8;
        let r = widgets::Dlg::new("w-sources", "Literaturdatenbank").width(width(ctx, 760.0)).extra(&["Neue Quelle", "Löschen", "Zurücksetzen"]).enter_ok(false).show(ctx, |ui| {
            widgets::group(ui, "Austausch", |ui| {
                ui.horizontal_wrapped(|ui| {
                    if crate::style::outline_btn(ui, "Importieren (BibTeX, RIS) …", 28.0).clicked() {
                        exch = 1;
                    }
                    if crate::style::outline_btn(ui, "Als BibTeX …", 28.0).clicked() {
                        exch = 2;
                    }
                    if crate::style::outline_btn(ui, "Als RIS …", 28.0).clicked() {
                        exch = 3;
                    }
                    if crate::style::outline_btn(ui, "Aus globaler Datenbank …", 28.0).clicked() {
                        exch = 4;
                    }
                    if crate::style::outline_btn(ui, "In globale Datenbank", 28.0).clicked() {
                        exch = 5;
                    }
                });
            });
            let left = |ui: &mut egui::Ui, this: &mut SourcesDlg| {
                pick_list(ui, "w-sources-list", &labels, &mut this.sel, &mut this.filter, if narrow { 140.0 } else { 330.0 });
            };
            if narrow {
                widgets::group(ui, "Quellen", |ui| left(ui, self));
                match self.sel.and_then(|i| self.list.get_mut(i)) {
                    Some(s) => source_form(ui, s),
                    None => widgets::hint(ui, "Lege mit „Neue Quelle“ eine Quelle an."),
                }
            } else {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui(egui::vec2(250.0, 380.0), |ui| {
                        ui.set_width(250.0);
                        left(ui, self);
                    });
                    ui.vertical(|ui| match self.sel.and_then(|i| self.list.get_mut(i)) {
                        Some(s) => source_form(ui, s),
                        None => widgets::hint(ui, "Lege mit „Neue Quelle“ eine Quelle an."),
                    });
                });
            }
        });
        match exch {
            1 => sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(crate::ui::ownwrite::files::Pick::SourcesImport), kinds: vec![crate::platform::FileKind::Any] }),
            2 | 3 => {
                w.objekt.src_out = Some(self.list.clone());
                crate::ui::ownwrite::objekte::sources_export(sh, false, exch == 3);
            }
            4 => {
                let g = crate::ui::ownwrite::objekte::global_sources(sh);
                if g.is_empty() {
                    sh.toast("Die globale Literaturdatenbank ist leer (Extras ▸ Globale Literaturdatenbank).");
                } else {
                    let n = g.len();
                    let mut g = g;
                    for s in g.iter_mut() {
                        s.id = w.d.id();
                    }
                    let (a, r) = owndraw_core::ownwrite::bib::merge(&mut self.list, g);
                    sh.toast(&format!("Aus der globalen Datenbank: {a} neu, {r} ersetzt (von {n})"));
                }
            }
            5 => {
                let mut g = crate::ui::ownwrite::objekte::global_sources(sh);
                let (a, r) = owndraw_core::ownwrite::bib::merge(&mut g, self.list.clone());
                match crate::ui::ownwrite::objekte::save_global_sources(sh, &g) {
                    Ok(()) => sh.toast(&format!("In die globale Datenbank: {a} neu, {r} ersetzt")),
                    Err(e) => sh.toast_for(&format!("Nicht gespeichert: {e}"), 4.0),
                }
            }
            _ => {}
        }
        if matches!(r, Done::Ok | Done::Cancel) {
            w.objekt.src_dlg = false;
        }
        match r {
            Done::Ok => {
                let list = self.list.clone();
                w.apply(sh.now, |d| d.sources = list);
                false
            }
            Done::Extra(0) => {
                let id = w.d.id();
                let n = self.list.len() + 1;
                self.list.push(Source { id, key: format!("Q{n}"), kind: KINDS[0].into(), ..Source::default() });
                self.sel = Some(self.list.len() - 1);
                self.filter.clear();
                true
            }
            Done::Extra(1) => {
                if let Some(i) = self.sel.filter(|i| *i < self.list.len()) {
                    self.list.remove(i);
                    self.sel = if self.list.is_empty() { None } else { Some(i.min(self.list.len() - 1)) };
                }
                true
            }
            Done::Extra(_) => {
                self.list = self.orig.clone();
                self.sel = if self.list.is_empty() { None } else { Some(0) };
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

/// Dialog „Literaturverweis bearbeiten“: andere Quelle wählen oder die Angaben der Quelle ändern.
pub struct EditCiteDlg {
    pos: Pos,
    tab: usize,
    sel: Option<usize>,
    filter: String,
    src: Source,
}

impl EditCiteDlg {
    /// `None`, wenn an der Schreibmarke kein Literaturverweis steht.
    pub fn new(w: &Writer) -> Option<EditCiteDlg> {
        let (pos, id) = match w.inline_near() {
            Some((p, Inline::Field(Field::Cite { source }))) => (p, *source),
            _ => return None,
        };
        let sel = w.d.sources.iter().position(|s| s.id == id);
        let src = sel.and_then(|i| w.d.sources.get(i)).cloned().unwrap_or_else(|| Source { id, key: format!("Q{}", w.d.sources.len() + 1), kind: KINDS[0].into(), ..Source::default() });
        Some(EditCiteDlg { pos, tab: if sel.is_some() { 1 } else { 0 }, sel, filter: String::new(), src })
    }
}

impl Dialog for EditCiteDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let labels: Vec<String> = w.d.sources.iter().map(source_label).collect();
        let before = self.sel;
        let r = widgets::Dlg::new("w-editcite", "Literaturverweis bearbeiten").width(width(ctx, 560.0)).ok("Übernehmen").enter_ok(false).ok_enabled(self.tab == 1 || self.sel.is_some()).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Andere Quelle", "Quelle bearbeiten"]);
            if self.tab == 0 {
                widgets::group(ui, "Quelle wählen", |ui| {
                    pick_list(ui, "w-editcite-list", &labels, &mut self.sel, &mut self.filter, 220.0);
                });
                if let Some(s) = self.sel.and_then(|i| w.d.sources.get(i)) {
                    widgets::hint(ui, &source_entry(s));
                }
            } else {
                source_form(ui, &mut self.src);
                widgets::hint(ui, &format!("Im Text: {}", cite_text(&self.src)));
            }
        });
        // andere Quelle gewählt: deren Angaben bearbeiten
        if self.sel != before {
            if let Some(s) = self.sel.and_then(|i| w.d.sources.get(i)) {
                self.src = s.clone();
            }
        }
        match r {
            Done::Ok => {
                let (pos, mut src) = (self.pos, self.src.clone());
                if src.key.trim().is_empty() {
                    src.key = format!("Q{}", w.d.sources.len() + 1);
                }
                w.apply(sh.now, |d| {
                    match d.sources.iter_mut().find(|s| s.id == src.id) {
                        Some(s) => *s = src.clone(),
                        None => d.sources.push(src.clone()),
                    }
                    fields::set_field(d, pos, Field::Cite { source: src.id })
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}


/// Dialog „Globale Literaturdatenbank“: Quellen für alle Dokumente (in den Einstellungen gespeichert).
pub struct GlobalSourcesDlg {
    list: Vec<Source>,
    sel: Option<usize>,
    filter: String,
}

impl GlobalSourcesDlg {
    pub fn new(sh: &Shared) -> GlobalSourcesDlg {
        let list = crate::ui::ownwrite::objekte::global_sources(sh);
        GlobalSourcesDlg { sel: if list.is_empty() { None } else { Some(0) }, list, filter: String::new() }
    }
}

impl Dialog for GlobalSourcesDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        w.objekt.glob_dlg = true;
        if let Some(inc) = w.objekt.glob_in.take() {
            let n = inc.len();
            let (a, r) = owndraw_core::ownwrite::bib::merge(&mut self.list, inc);
            sh.toast(&format!("Literatur übernommen: {a} neu, {r} ersetzt (von {n})"));
            if self.sel.is_none() && !self.list.is_empty() {
                self.sel = Some(0);
            }
        }
        let labels: Vec<String> = self.list.iter().map(source_label).collect();
        let mut act = 0u8;
        let r = widgets::Dlg::new("w-sources-global", "Globale Literaturdatenbank").width(width(ctx, 780.0)).ok("Speichern").extra(&["Neue Quelle", "Löschen"]).enter_ok(false).show(ctx, |ui| {
            widgets::hint(ui, "Diese Quellen gehören nicht zu einem Dokument, sondern zu deinem Programm. Übernimm sie in das Dokument, um sie dort zu zitieren.");
            widgets::group(ui, "Austausch", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, t) in ["Importieren (BibTeX, RIS) …", "Als BibTeX …", "Als RIS …", "Gewählte ins Dokument", "Alle ins Dokument", "Aus Dokument hinzufügen"].iter().enumerate() {
                        if crate::style::outline_btn(ui, t, 28.0).clicked() {
                            act = i as u8 + 1;
                        }
                    }
                });
            });
            ui.horizontal_top(|ui| {
                ui.allocate_ui(egui::vec2(250.0, 380.0), |ui| {
                    ui.set_width(250.0);
                    super::pick_list(ui, "w-sources-global-list", &labels, &mut self.sel, &mut self.filter, 330.0);
                });
                ui.vertical(|ui| match self.sel.and_then(|i| self.list.get_mut(i)) {
                    Some(s) => source_form(ui, s),
                    None => widgets::hint(ui, "Lege mit „Neue Quelle“ eine Quelle an oder importiere eine Datei."),
                });
            });
        });
        let adopt = |w: &mut Writer, sh: &mut Shared, which: Vec<Source>| {
            if which.is_empty() {
                sh.toast("Es gibt nichts zu übernehmen.");
                return;
            }
            let (a, r) = w.apply(sh.now, |d| {
                let mut which = which;
                for s in which.iter_mut() {
                    s.id = d.id();
                }
                owndraw_core::ownwrite::bib::merge(&mut d.sources, which)
            });
            sh.toast(&format!("Ins Dokument übernommen: {a} neu, {r} ersetzt"));
        };
        match act {
            1 => sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(crate::ui::ownwrite::files::Pick::GlobalSourcesImport), kinds: vec![crate::platform::FileKind::Any] }),
            2 | 3 => {
                // erst speichern, damit der Export den Stand zeigt
                let _ = crate::ui::ownwrite::objekte::save_global_sources(sh, &self.list);
                crate::ui::ownwrite::objekte::sources_export(sh, true, act == 3);
            }
            4 => {
                let one: Vec<Source> = self.sel.and_then(|i| self.list.get(i)).cloned().into_iter().collect();
                adopt(w, sh, one);
            }
            5 => adopt(w, sh, self.list.clone()),
            6 => {
                let (a, r) = owndraw_core::ownwrite::bib::merge(&mut self.list, w.d.sources.clone());
                sh.toast(&format!("Aus dem Dokument: {a} neu, {r} ersetzt"));
            }
            _ => {}
        }
        match r {
            Done::Ok => {
                w.objekt.glob_dlg = false;
                if let Err(e) = crate::ui::ownwrite::objekte::save_global_sources(sh, &self.list) {
                    sh.toast_for(&format!("Nicht gespeichert: {e}"), 4.0);
                }
                false
            }
            Done::Extra(0) => {
                let n = self.list.len() + 1;
                self.list.push(Source { id: n as u32, key: format!("Q{n}"), kind: KINDS[0].into(), ..Source::default() });
                self.sel = Some(self.list.len() - 1);
                self.filter.clear();
                true
            }
            Done::Extra(_) => {
                if let Some(i) = self.sel.filter(|i| *i < self.list.len()) {
                    self.list.remove(i);
                    self.sel = if self.list.is_empty() { None } else { Some(i.min(self.list.len() - 1)) };
                }
                true
            }
            Done::Cancel => {
                w.objekt.glob_dlg = false;
                false
            }
            Done::Open => true,
        }
    }
}
