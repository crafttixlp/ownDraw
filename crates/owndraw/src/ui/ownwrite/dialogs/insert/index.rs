//! Verzeichnisse (Inhalt, Stichwort, Abbildungen, Tabellen, Literatur, eigene) und Verzeichniseinträge.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{caption, width};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use egui::{pos2, Align2};
use owndraw_core::ownwrite::index::{default_structure, parse_structure, structure_for, structure_text, Token};
use owndraw_core::ownwrite::{index, notes, Block, Doc, IndexDef, IndexKind, Inline, Layout, Pos, OBJ};

const KINDS: [(IndexKind, &str); 7] = [
    (IndexKind::Toc, "Inhaltsverzeichnis"),
    (IndexKind::Alphabetical, "Stichwortverzeichnis"),
    (IndexKind::Figures, "Abbildungsverzeichnis"),
    (IndexKind::Tables, "Tabellenverzeichnis"),
    (IndexKind::Bibliography, "Literaturverzeichnis"),
    (IndexKind::User, "Benutzerdefiniert"),
    (IndexKind::Objects, "Objektverzeichnis"),
];

/// Bausteine für den Eintragsaufbau: (Baustein, Knopf, Erklärung).
const TOKENS: [(&str, &str, &str); 6] = [
    ("E#", "E#", "Kapitelnummer"),
    ("E", "E", "Eintrag"),
    ("T.", "T", "Tabulator mit Füllzeichen"),
    ("#", "#", "Seitenzahl"),
    ("LS", "LS", "Hyperlink Anfang"),
    ("LE", "LE", "Hyperlink Ende"),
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
    /// Hintergrundfarbe des Verzeichnisbereichs (0 = keine).
    bg: u32,
    /// Ebene, deren Eintragsaufbau bearbeitet wird (1..=10).
    st_level: i32,
    /// Fester Text für den nächsten Baustein.
    st_text: String,
}

impl IndexDlg {
    /// Bearbeitet das Verzeichnis an der Schreibmarke, sonst neues.
    pub fn new(w: &mut Writer) -> IndexDlg {
        let sec = index::index_at(&w.d, w.cur);
        let (def, cols, bg) = match sec.and_then(|s| w.d.sections.get(&s)) {
            Some(s) => (s.index.clone().unwrap_or_default(), s.cols.n.max(1) as i32, s.bg),
            None => (IndexDef::default(), 1, 0),
        };
        let lay = w.layout().clone();
        IndexDlg { orig: def.clone(), def, sec, cols, orig_cols: cols, pos: w.cur, lay, tab: 0, add_style: String::new(), add_level: 1, preview: Vec::new(), key: None, bg, st_level: 1, st_text: String::new() }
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

    /// Zahl der Ebenen, deren Aufbau sich einstellen lässt.
    fn struct_levels(&self) -> i32 {
        match self.def.kind {
            IndexKind::Toc | IndexKind::User => self.def.levels.clamp(1, 10) as i32,
            IndexKind::Alphabetical => 3,
            _ => 1,
        }
    }
}

impl Dialog for IndexDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        // Konkordanzdatei aus „Datei laden …“
        if let Some((name, text)) = w.concord_in.take() {
            self.def.concordance = text;
            self.def.concordance_name = name;
        }
        let cur_key = (self.def.clone(), self.cols);
        if self.key.as_ref() != Some(&cur_key) {
            self.preview = self.build(&w.d);
            self.key = Some(cur_key);
        }
        let styles: Vec<String> = w.d.styles.para.iter().map(|s| s.name.clone()).collect();
        let narrow = super::super::super::narrow(ctx);
        let title = if self.sec.is_some() { "Verzeichnis bearbeiten" } else { "Verzeichnis einfügen" };
        let r = widgets::Dlg::new("w-index", title).width(width(ctx, 600.0)).ok(if self.sec.is_some() { "Übernehmen" } else { "Einfügen" }).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Verzeichnis", "Erzeugen aus", "Einträge", "Vorlagen", "Hintergrund"]);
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
                            widgets::check(ui, &mut self.def.case_sensitive, "Groß- und Kleinschreibung unterscheiden");
                            widgets::check(ui, &mut self.def.main_bold, "Seitenzahl von Haupteinträgen fett");
                            widgets::check(ui, &mut self.def.no_merge, "Gleiche Einträge nicht zusammenfassen");
                            widgets::check(ui, &mut self.def.pages_ff, "Aufeinanderfolgende Seiten als „f.“ und „ff.“");
                            widgets::check(ui, &mut self.def.keys_as_entries, "Schlüssel als eigene Einträge");
                            widgets::row(ui, "Schreibweise", |ui| widgets::combo(ui, "idx-keycase", &mut self.def.key_case, &[(0u8, "Wie eingegeben"), (1, "Anfangsbuchstabe groß"), (2, "Nur Kleinbuchstaben")]));
                            ui.add_space(4.0);
                            caption(ui, "Konkordanzdatei: je Zeile „Suchbegriff;Eintrag;1. Schlüssel;2. Schlüssel;Groß/Klein (0/1);Ganze Wörter (0/1)“. Beim Aktualisieren werden alle Fundstellen markiert.");
                            ui.horizontal_wrapped(|ui| {
                                if crate::style::outline_btn(ui, "Datei laden …", 28.0).clicked() {
                                    sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(super::super::super::files::Pick::Concordance), kinds: vec![crate::platform::FileKind::Any] });
                                }
                                if !self.def.concordance.is_empty() && crate::style::plain_btn(ui, "Leeren", 28.0).clicked() {
                                    self.def.concordance.clear();
                                    self.def.concordance_name.clear();
                                }
                                if !self.def.concordance_name.is_empty() {
                                    caption(ui, &self.def.concordance_name);
                                }
                            });
                            widgets::text_multi(ui, &mut self.def.concordance, "Haus;Haus;Gebäude;;0;1", 4);
                        }
                        IndexKind::Objects => {
                            widgets::check(ui, &mut self.def.objects[0], "Formeln");
                            widgets::check(ui, &mut self.def.objects[1], "Diagramme");
                            widgets::check(ui, &mut self.def.objects[2], "Zeichnungen und Formen");
                            widgets::hint(ui, "Aufgeführt werden die Objekte mit ihrem Namen (Kontextmenü ▸ Name und Beschreibung).");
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
                3 => {
                    widgets::group(ui, "Absatzvorlage je Ebene", |ui| {
                        let n = match self.def.kind {
                            IndexKind::Toc => if self.def.levels == 0 { 10 } else { self.def.levels.min(10) as usize },
                            IndexKind::Alphabetical => 3,
                            _ => 1,
                        };
                        let mut items: Vec<String> = vec![String::new()];
                        items.extend(styles.iter().cloned());
                        let base = match self.def.kind {
                            IndexKind::Toc => "Inhaltsverzeichnis",
                            IndexKind::Alphabetical => "Stichwortverzeichnis",
                            IndexKind::Figures | IndexKind::Objects => "Abbildungsverzeichnis",
                            IndexKind::Tables => "Tabellenverzeichnis",
                            IndexKind::User => "Benutzerverzeichnis",
                            IndexKind::Bibliography => "Literaturverzeichnis",
                        };
                        if self.def.level_styles.len() < n {
                            self.def.level_styles.resize(n, String::new());
                        }
                        for lv in 0..n {
                            widgets::row(ui, &format!("Ebene {}", lv + 1), |ui| {
                                widgets::combo_str(ui, &format!("w-index-ls-{lv}"), &mut self.def.level_styles[lv], &items, 240.0);
                                if self.def.level_styles[lv].is_empty() {
                                    ui.label(egui::RichText::new(format!("Standard: {base} {}", if self.def.kind == IndexKind::Alphabetical || n == 1 && self.def.kind != IndexKind::Toc { 1 } else { lv + 1 })).size(fs::SMALL).color(c(pal().dim)));
                                }
                            });
                        }
                        while self.def.level_styles.last().is_some_and(|s| s.is_empty()) {
                            self.def.level_styles.pop();
                        }
                        caption(ui, "Welche Absatzvorlage die Einträge der Ebene bekommen. Leer = die mitgelieferte Vorlage. Die Vorlagen selbst (Einzug, Schrift) pflegst du in der Seitenleiste unter „Formatvorlagen“.");
                    });
                }
                4 => {
                    widgets::group(ui, "Hintergrund", |ui| {
                        widgets::row(ui, "Farbe", |ui| {
                            let mut o = if self.bg == 0 { None } else { Some(self.bg) };
                            if widgets::color_btn(ui, "w-index-bg", &mut o, "Keine Füllung") {
                                self.bg = o.unwrap_or(0);
                            }
                        });
                        caption(ui, "Füllt den ganzen Verzeichnisbereich hinter dem Text.");
                    });
                }
                _ => {
                    if self.def.kind != IndexKind::Bibliography {
                        widgets::group(ui, "Struktur je Ebene", |ui| {
                            let n = self.struct_levels();
                            if n > 1 {
                                widgets::row(ui, "Ebene", |ui| widgets::int(ui, &mut self.st_level, 1..=n));
                            }
                            let lv = self.st_level.clamp(1, n) as u8;
                            let i = (lv - 1) as usize;
                            let mut cur = structure_text(&structure_for(&self.def, lv));
                            let before = cur.clone();
                            widgets::text(ui, &mut cur, "LS E# E T. # LE");
                            ui.horizontal_wrapped(|ui| {
                                for (tok, btn, tip) in TOKENS {
                                    if ui.button(btn).on_hover_text(tip).clicked() {
                                        cur = format!("{} {tok}", cur.trim()).trim().to_string();
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                widgets::text(ui, &mut self.st_text, "fester Text");
                                if ui.add_enabled_ui(!self.st_text.is_empty(), |ui| ui.button("Text anfügen")).inner.clicked() {
                                    cur = format!("{} \"{}\"", cur.trim(), self.st_text.replace('"', "'")).trim().to_string();
                                    self.st_text.clear();
                                }
                                if crate::style::plain_btn(ui, "Standard", 28.0).clicked() {
                                    cur = structure_text(&default_structure(&self.def));
                                }
                            });
                            if cur != before {
                                if self.def.structure.len() <= i {
                                    self.def.structure.resize(i + 1, String::new());
                                }
                                let norm = structure_text(&parse_structure(&cur));
                                self.def.structure[i] = if norm == structure_text(&default_structure(&self.def)) { String::new() } else { cur };
                                while self.def.structure.last().is_some_and(|s| s.is_empty()) {
                                    self.def.structure.pop();
                                }
                            }
                            caption(ui, "E# Kapitelnummer, E Eintrag, T Tabulator (T. mit Punkten, T- mit Strichen), # Seitenzahl, LS/LE Anfang und Ende des Hyperlinks, Text in Anführungszeichen.");
                            if structure_for(&self.def, lv).iter().filter(|t| matches!(t, Token::LinkStart)).count() != structure_for(&self.def, lv).iter().filter(|t| matches!(t, Token::LinkEnd)).count() {
                                widgets::hint(ui, "LS und LE gehören zusammen; ein fehlendes LE reicht den Link bis zum Ende.");
                            }
                        });
                    }
                    widgets::group(ui, "Aufbau der Einträge", |ui| {
                        if matches!(self.def.kind, IndexKind::Bibliography | IndexKind::Alphabetical) {
                            widgets::hint(ui, if self.def.kind == IndexKind::Bibliography { "Diese Art hat einen festen Aufbau." } else { "Die Seitenzahlen folgen dem Eintrag; Haupteinträge sind fett, wenn eingestellt." });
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
                        widgets::hint(ui, "Das Aussehen je Ebene kommt von den Verzeichnisvorlagen („Verzeichnis 1“ bis „Verzeichnis 10“ in den Formatvorlagen).");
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
                let (def, cols, lay, bg) = (self.def.clone(), self.cols.clamp(1, 6) as u8, self.lay.clone(), self.bg);
                let pos = self.pos;
                w.prot_ok = true;
                let id = match self.sec {
                    Some(id) => {
                        w.apply(sh.now, |d| {
                            if let Some(s) = d.sections.get_mut(&id) {
                                s.protect = def.protect;
                                s.cols.n = cols;
                                s.bg = bg;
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
                            s.bg = bg;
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
                if let Some(s) = self.sec.and_then(|id| w.d.sections.get(&id)) {
                    self.bg = s.bg;
                }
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
    key2: String,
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
        let mut d = IndexMarkDlg { edit, pos: w.cur, targets, target: 0, entry: String::new(), key: String::new(), key2: String::new(), level: 1, main: false, all: false };
        if edit {
            if let Some((p, Inline::IndexMark { entry, key, index, level, key2, main })) = w.inline_near() {
                d.pos = p;
                d.entry = entry.clone();
                d.key = key.clone();
                d.key2 = key2.clone();
                d.level = (*level as i32).max(1);
                d.main = *main || (index.is_empty() && *level > 0);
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
                        ui.add_enabled_ui(!self.key.trim().is_empty(), |ui| widgets::row(ui, "2. Schlüssel", |ui| widgets::text(ui, &mut self.key2, "Unterbegriff (freiwillig)")));
                        widgets::check(ui, &mut self.main, "Haupteintrag (Seitenzahl fett)");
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
                let level = if toc { self.level.clamp(1, 10) as u8 } else { 0 };
                let (entry, key) = (self.entry.trim().to_string(), if alpha { self.key.trim().to_string() } else { String::new() });
                let key2 = if alpha && !key.is_empty() { self.key2.trim().to_string() } else { String::new() };
                let main = alpha && self.main;
                if self.edit {
                    let pos = self.pos;
                    w.apply(sh.now, |d| replace_inline(d, pos, Inline::IndexMark { entry, key, index: index_id, level, key2, main }));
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
                            notes::insert_index_mark_ex(d, p, &entry, &key, &key2, main, &index_id, level);
                            n += 1;
                        }
                    }
                    if n == 0 {
                        notes::insert_index_mark_ex(d, at, &entry, &key, &key2, main, &index_id, level);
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
