//! „Wörter zählen“ und „Eigenschaften“ (mit Zählwerten, benutzerdefinierten Feldern, verwendeten und eingebetteten
//! Schriften und der Karte „Sicherheit“: Kennwort zum Öffnen, Schreibschutz-Kennwort).

use super::*;
use owndraw_core::ownwrite::layout::Item;
use owndraw_core::ownwrite::stats::{self, Stats};
use owndraw_core::ownwrite::{Block, Meta, Pos, OBJ};
use std::collections::BTreeMap;

/// Zählwerte für Dokument und Auswahl.
#[derive(Clone, Default)]
pub struct Counts {
    doc: Stats,
    sel: Option<Stats>,
    lines: usize,
    sel_lines: usize,
}

/// Berechnet die Zählwerte (Seiten und Zeilen kommen aus dem Satz).
fn counts(w: &mut Writer) -> Counts {
    let mut doc = stats::doc_stats(&w.d);
    let (a, b) = w.sel();
    let has = w.has_text_sel();
    let mut sel = has.then(|| stats::range_stats(&w.d, a, b));
    let lay = w.layout();
    doc.pages = lay.pages.len();
    let (mut lines, mut sel_lines) = (0, 0);
    for p in &lay.pages {
        for it in &p.items {
            if let Item::Line(l) = it {
                if l.root == 0 {
                    lines += 1;
                }
                if has && l.story == a.s && (l.b, l.end) > (a.b, a.o) && (l.b, l.start) < (b.b, b.o) {
                    sel_lines += 1;
                }
            }
        }
    }
    if let Some(s) = sel.as_mut() {
        s.pages = if a.s == b.s { lay.page_of(b).saturating_sub(lay.page_of(a)) + 1 } else { 0 };
    }
    Counts { doc, sel, lines, sel_lines }
}

/// Tabelle „Auswahl | Dokument“.
fn table(ui: &mut egui::Ui, id: &str, k: &Counts) {
    let strong = |t: &str| RichText::new(t).size(fs::SMALL).strong().color(c(pal().dim));
    egui::Grid::new(id).num_columns(3).striped(true).spacing([sp::L, 6.0]).min_col_width(70.0).show(ui, |ui| {
        ui.label("");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(strong("Auswahl")));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(strong("Dokument")));
        ui.end_row();
        let row = |ui: &mut egui::Ui, label: &str, s: Option<usize>, d: usize| {
            ui.label(RichText::new(label).size(fs::BODY).color(c(pal().text)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(s.map(thousands).unwrap_or_else(|| "–".into())).size(fs::BODY).color(c(pal().dim))));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(thousands(d)).size(fs::BODY).strong().color(c(pal().text))));
            ui.end_row();
        };
        let s = k.sel.as_ref();
        row(ui, "Wörter", s.map(|s| s.words), k.doc.words);
        row(ui, "Zeichen (mit Leerzeichen)", s.map(|s| s.chars), k.doc.chars);
        row(ui, "Zeichen (ohne Leerzeichen)", s.map(|s| s.chars_no_spaces), k.doc.chars_no_spaces);
        row(ui, "Absätze", s.map(|s| s.paras), k.doc.paras);
        row(ui, "Zeilen", s.map(|_| k.sel_lines), k.lines);
        row(ui, "Seiten", s.map(|s| s.pages), k.doc.pages);
        row(ui, "Tabellen", s.map(|s| s.tables), k.doc.tables);
        row(ui, "Bilder", s.map(|s| s.images), k.doc.images);
        row(ui, "Andere Objekte", s.map(|s| s.objects), k.doc.objects);
        row(ui, "Fußnoten und Endnoten", s.map(|s| s.notes), k.doc.notes);
        row(ui, "Kommentare", s.map(|s| s.comments), k.doc.comments);
        let np = |n: usize| format!("{:.1}", n as f32 / 1800.0).replace('.', ",");
        ui.label(RichText::new("Normseiten (1800 Zeichen)").size(fs::BODY).color(c(pal().text)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(s.map(|s| np(s.chars)).unwrap_or_else(|| "–".into())).size(fs::BODY).color(c(pal().dim))));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(np(k.doc.chars)).size(fs::BODY).strong().color(c(pal().text))));
        ui.end_row();
    });
}

/// Dialog „Wörter zählen“: bleibt offen und rechnet bei jeder Änderung neu.
#[derive(Default)]
pub struct WordCountDlg {
    cache: Option<(u64, Pos, Pos, Counts)>,
}

impl Dialog for WordCountDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, _sh: &mut Shared) -> bool {
        let (a, b) = w.sel();
        let key = (w.rev, a, b);
        if self.cache.as_ref().map(|k| (k.0, k.1, k.2)) != Some(key) {
            self.cache = Some((key.0, a, b, counts(w)));
        }
        let k = self.cache.as_ref().map(|k| k.3.clone()).unwrap_or_default();
        !float(ctx, "wordcount", "Wörter zählen", 380.0, |ui| {
            table(ui, "wc-grid", &k);
            if k.sel.is_none() {
                widgets::hint(ui, "Markiere Text, um nur die Auswahl zu zählen.");
            }
        })
    }
}

/// Größe in Byte als „12 KB“.
fn fmt_size(n: usize) -> String {
    if n < 1024 {
        format!("{n} Byte")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.0).replace('.', ",")
    }
}

/// Dialog „Eigenschaften“.
pub struct DocPropsDlg {
    tab: usize,
    meta: Meta,
    orig: Meta,
    name: String,
    orig_name: String,
    size: usize,
    counts: Counts,
    fonts: Vec<(String, usize)>,
    /// Schriften einbetten (Dokumenteinstellung).
    embed: bool,
    /// Sicherheit: Kennwort zum Öffnen (zweimal), Schreibschutz-Kennwort (zweimal), Kennwort zum Aufheben, Fehler.
    open_pw: [String; 2],
    modify_pw: [String; 2],
    lift_pw: String,
    remove_modify: bool,
    err: String,
}

impl DocPropsDlg {
    /// Liest Werte, Größe, Zählwerte und Schriften des Dokuments.
    pub fn new(w: &mut Writer) -> Self {
        let size = w.d.to_json().to_string().len() + w.doc.images.files.values().map(|v| v.len()).sum::<usize>();
        let mut map: BTreeMap<String, usize> = BTreeMap::new();
        for st in w.d.stories.values() {
            for blk in &st.blocks {
                if let Block::Para(p) = blk {
                    for r in &p.runs {
                        let n = r.t.chars().filter(|ch| *ch != OBJ).count();
                        if n > 0 {
                            *map.entry(w.d.styles.char_fmt(&p.style, &r.a).font).or_insert(0) += n;
                        }
                    }
                }
            }
        }
        let mut fonts: Vec<(String, usize)> = map.into_iter().collect();
        fonts.sort_by(|a, b| b.1.cmp(&a.1));
        let meta = w.d.meta.clone();
        let name = w.name().to_string();
        let pw = w.zu.sec.open_pw.clone();
        DocPropsDlg { tab: 0, orig: meta.clone(), meta, orig_name: name.clone(), name, size, counts: counts(w), fonts, embed: w.d.set.embed_fonts, open_pw: [pw.clone(), pw], modify_pw: [String::new(), String::new()], lift_pw: String::new(), remove_modify: false, err: String::new() }
    }

    /// Öffnet gleich die Karte „Sicherheit“.
    pub fn security(w: &mut Writer) -> Self {
        DocPropsDlg { tab: 5, ..Self::new(w) }
    }

    /// Prüft die Kennwortfelder; Fehlertext oder leer.
    fn check_pw(&self) -> String {
        if self.open_pw[0] != self.open_pw[1] {
            return "Die beiden Kennwörter zum Öffnen stimmen nicht überein.".into();
        }
        if self.modify_pw[0] != self.modify_pw[1] {
            return "Die beiden Schreibschutz-Kennwörter stimmen nicht überein.".into();
        }
        String::new()
    }
}

impl Dialog for DocPropsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let modified = if w.doc.meta.modified.is_empty() { self.meta.modified.clone() } else { w.doc.meta.modified.clone() };
        let done = widgets::Dlg::new("w-props", "Eigenschaften").width(560.0).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Allgemein", "Beschreibung", "Benutzerdefiniert", "Statistik", "Schrift", "Sicherheit"]);
            match self.tab {
                0 => {
                    widgets::group(ui, "Datei", |ui| {
                        field(ui, "Name", &mut self.name, "Dokumentname");
                        for (l, v) in [("Typ", "OwnDraw-Textdokument".to_string()), ("Größe", fmt_size(self.size)), ("Erstellt", fmt_time(&self.meta.created)), ("Geändert", fmt_time(&modified)), ("Bearbeitungszeit", "nicht erfasst".to_string())] {
                            widgets::row(ui, l, |ui| ui.label(RichText::new(v).size(fs::BODY).color(c(pal().text))));
                        }
                    });
                }
                1 => {
                    widgets::group(ui, "Beschreibung", |ui| {
                        field(ui, "Titel", &mut self.meta.title, "");
                        field(ui, "Thema", &mut self.meta.subject, "");
                        field(ui, "Schlüsselwörter", &mut self.meta.keywords, "durch Komma getrennt");
                        widgets::row(ui, "Kommentar", |ui| widgets::text_multi(ui, &mut self.meta.description, "", 4));
                        field(ui, "Autor", &mut self.meta.author, "");
                    });
                }
                2 => {
                    widgets::group(ui, "Eigene Eigenschaften", |ui| {
                        let mut del = None;
                        for (i, (n, v)) in self.meta.custom.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = sp::S;
                                let half = (ui.available_width() - 28.0 - 2.0 * sp::S) / 2.0;
                                ui.allocate_ui(egui::vec2(half, 28.0), |ui| widgets::text(ui, n, "Name"));
                                ui.allocate_ui(egui::vec2(half, 28.0), |ui| widgets::text(ui, v, "Wert"));
                                if widgets::icon_btn(ui, cmd::Icon::Close, "Eigenschaft entfernen", false, true).clicked() {
                                    del = Some(i);
                                }
                            });
                        }
                        if let Some(i) = del {
                            self.meta.custom.remove(i);
                        }
                        if self.meta.custom.is_empty() {
                            widgets::hint(ui, "Noch keine eigenen Eigenschaften, z. B. „Kunde“ oder „Aktenzeichen“.");
                        }
                        if btn(ui, "Eigenschaft hinzufügen", false, true) {
                            self.meta.custom.push((String::new(), String::new()));
                        }
                    });
                }
                3 => {
                    widgets::group(ui, "Zählwerte", |ui| table(ui, "dp-grid", &self.counts));
                }
                5 => {
                    let locked = !w.d.set.modify_pw.is_empty() && !w.zu.sec.modify_ok;
                    widgets::group(ui, "Kennwort zum Öffnen", |ui| {
                        super::pw_field(ui, "Kennwort", &mut self.open_pw[0], "leer = ohne Kennwort");
                        super::pw_field(ui, "Wiederholen", &mut self.open_pw[1], "");
                        widgets::hint(ui, "Gilt beim Speichern als ODT oder Word (.docx): die Datei wird verschlüsselt (ODT: AES-256, Word: AES-256 nach ECMA-376). Ohne Kennwort lässt sie sich nicht mehr öffnen – es gibt keinen Weg zurück. Das Kennwort bleibt nur bis zum Schließen im Speicher.");
                    });
                    widgets::group(ui, "Schreibschutz", |ui| {
                        if locked {
                            widgets::hint(ui, "Das Dokument ist schreibgeschützt. Gib das Kennwort ein, um es zu bearbeiten.");
                            super::pw_field(ui, "Kennwort", &mut self.lift_pw, "Schreibschutz-Kennwort");
                        } else {
                            if !w.d.set.modify_pw.is_empty() {
                                widgets::check(ui, &mut self.remove_modify, "Schreibschutz-Kennwort entfernen");
                            }
                            if !self.remove_modify {
                                super::pw_field(ui, if w.d.set.modify_pw.is_empty() { "Kennwort" } else { "Neues Kennwort" }, &mut self.modify_pw[0], "leer = unverändert");
                                super::pw_field(ui, "Wiederholen", &mut self.modify_pw[1], "");
                            }
                            widgets::hint(ui, "Mit Schreibschutz-Kennwort öffnet das Dokument nur zum Lesen (auch in ODT und Word). Bearbeiten erst nach Eingabe des Kennworts.");
                        }
                    });
                    if !self.err.is_empty() {
                        ui.label(RichText::new(&self.err).size(fs::SMALL).color(c(pal().danger_text)));
                    }
                }
                _ => {
                    widgets::group(ui, "Einbetten", |ui| {
                        widgets::check(ui, &mut self.embed, "Schriften beim Speichern als ODT oder Word einbetten");
                        widgets::hint(ui, "Die Datei wird größer (etwa 250 KB je Schriftfamilie), sieht dafür auf jedem Rechner gleich aus. Eingebettet werden die OwnDraw-Schriften (SIL Open Font License).");
                        if !w.d.set.embedded_fonts.is_empty() {
                            dim(ui, &format!("In der geöffneten Datei eingebettet: {}", w.d.set.embedded_fonts.join(", ")));
                        }
                    });
                    widgets::group(ui, "Verwendete Schriften", |ui| {
                        if self.fonts.is_empty() {
                            widgets::hint(ui, "Das Dokument enthält noch keinen Text.");
                        }
                        let total: usize = self.fonts.iter().map(|f| f.1).sum::<usize>().max(1);
                        for (f, n) in &self.fonts {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(f).size(fs::BODY).color(c(pal().text)));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| dim(ui, &format!("{} Zeichen ({} %)", thousands(*n), n * 100 / total)));
                            });
                        }
                    });
                }
            }
        });
        match done {
            widgets::Done::Ok => {
                self.err = self.check_pw();
                if !self.err.is_empty() {
                    self.tab = 5;
                    return true;
                }
                let locked = !w.d.set.modify_pw.is_empty() && !w.zu.sec.modify_ok;
                if locked && !self.lift_pw.is_empty() {
                    if owndraw_core::ownwrite::io::encrypt::modify_check(&w.d.set.modify_pw, &self.lift_pw) {
                        w.zu.sec.modify_ok = true;
                        w.view.read_only = false;
                        sh.toast("Schreibschutz für diese Sitzung aufgehoben.");
                    } else {
                        self.err = owndraw_core::ownwrite::io::encrypt::WRONG_PASSWORD.into();
                        self.tab = 5;
                        return true;
                    }
                }
                w.zu.sec.open_pw = self.open_pw[0].clone();
                let new_modify = if self.remove_modify {
                    Some(String::new())
                } else if !self.modify_pw[0].is_empty() && !locked {
                    Some(owndraw_core::ownwrite::io::encrypt::modify_hash(&self.modify_pw[0]))
                } else {
                    None
                };
                if w.read_only() && (new_modify.is_some() || self.embed != w.d.set.embed_fonts) {
                    sh.toast("Das Dokument ist schreibgeschützt – Schrift- und Schutzeinstellungen bleiben unverändert.");
                } else {
                    if let Some(h) = new_modify {
                        w.zu.sec.modify_ok = true;
                        w.apply(sh.now, |d| d.set.modify_pw = h);
                    }
                    if self.embed != w.d.set.embed_fonts {
                        let e = self.embed;
                        w.apply(sh.now, |d| d.set.embed_fonts = e);
                    }
                }
                if self.meta != self.orig {
                    let m = self.meta.clone();
                    w.apply(sh.now, |d| d.meta = m);
                }
                if self.name != self.orig_name {
                    w.rename_to(self.name.clone(), sh.now);
                }
                false
            }
            widgets::Done::Extra(_) => {
                self.meta = self.orig.clone();
                self.name = self.orig_name.clone();
                true
            }
            widgets::Done::Cancel => false,
            widgets::Done::Open => true,
        }
    }
}
