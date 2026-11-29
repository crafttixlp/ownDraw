//! Feldbefehle (einfügen und bearbeiten) und Seriendruckfeld.

use super::super::super::widgets::{self, Done};
use super::super::super::{Cmd, Dialog, Writer};
use super::refs::RefPick;
use super::{caption, pick_list, width};
use crate::app::Shared;
use owndraw_core::ownwrite::fields::{self, DATE_FORMATS, TIME_FORMATS};
use owndraw_core::ownwrite::{ChapterShow, Field, Info, Inline, Pos, Stat};

const DOC: [&str; 9] = ["Seitennummer", "Seitenanzahl", "Datum", "Uhrzeit", "Autor", "Dateiname", "Kapitel", "Statistik", "Formel"];
const FUNC: [&str; 3] = ["Versteckter Text", "Eingabefeld", "Platzhalter"];
const INFO: [(Info, &str); 6] = [(Info::Title, "Titel"), (Info::Subject, "Thema"), (Info::Keywords, "Schlüsselwörter"), (Info::Description, "Beschreibung"), (Info::Created, "Erstellt"), (Info::Modified, "Geändert")];
const VARS: [&str; 3] = ["Variable setzen", "Variable anzeigen", "Nummernkreis"];
const TABS: [&str; 6] = ["Dokument", "Querverweise", "Funktionen", "Dokumentinfo", "Variablen", "Datenbank"];

/// Dialog „Feldbefehle“ (einfügen) bzw. „Feldbefehl bearbeiten“.
pub struct FieldsDlg {
    edit: bool,
    pos: Pos,
    tab: usize,
    unsupported: bool,
    sel: [usize; 6],
    pick: RefPick,
    today: String,
    now: String,
    offset: i32,
    date_fmt: String,
    time_fmt: String,
    fixed: bool,
    fixed_val: Option<String>,
    level: i32,
    chapter: ChapterShow,
    stat: Stat,
    formula: String,
    hid_text: String,
    hid_hidden: bool,
    in_hint: String,
    in_text: String,
    ph_hint: String,
    var_name: String,
    var_value: String,
    var_show: bool,
    cat: String,
    db_name: String,
    db_filter: String,
    db_sel: Option<usize>,
}

impl FieldsDlg {
    /// `edit`: Feld an der Schreibmarke ändern.
    pub fn new(w: &Writer, edit: bool) -> FieldsDlg {
        let iso = crate::session::rfc3339_now();
        let mut d = FieldsDlg {
            edit,
            pos: w.cur,
            tab: 0,
            unsupported: false,
            sel: [0; 6],
            pick: RefPick::new(w),
            today: iso.get(0..10).unwrap_or("2026-01-01").to_string(),
            now: iso.get(11..19).unwrap_or("12:00:00").to_string(),
            offset: 0,
            date_fmt: DATE_FORMATS[0].into(),
            time_fmt: TIME_FORMATS[0].into(),
            fixed: false,
            fixed_val: None,
            level: 1,
            chapter: ChapterShow::Name,
            stat: Stat::Words,
            formula: "=".into(),
            hid_text: String::new(),
            hid_hidden: true,
            in_hint: String::new(),
            in_text: String::new(),
            ph_hint: "Hier klicken".into(),
            var_name: String::new(),
            var_value: String::new(),
            var_show: false,
            cat: "Abbildung".into(),
            db_name: String::new(),
            db_filter: String::new(),
            db_sel: None,
        };
        if edit {
            if let Some((p, Inline::Field(f))) = w.inline_near() {
                d.pos = p;
                d.load(w, f);
            }
        }
        d
    }

    fn load(&mut self, w: &Writer, f: &Field) {
        match f {
            Field::PageNumber { offset } => {
                self.offset = *offset;
            }
            Field::PageCount => self.sel[0] = 1,
            Field::Date { fixed, fmt } => {
                self.sel[0] = 2;
                self.fixed = fixed.is_some();
                self.fixed_val = fixed.clone();
                self.date_fmt = fmt.clone();
            }
            Field::Time { fixed, fmt } => {
                self.sel[0] = 3;
                self.fixed = fixed.is_some();
                self.fixed_val = fixed.clone();
                self.time_fmt = fmt.clone();
            }
            Field::Info(Info::Author) => self.sel[0] = 4,
            Field::Info(Info::FileName) => self.sel[0] = 5,
            Field::Info(i) => {
                self.tab = 3;
                self.sel[3] = INFO.iter().position(|(x, _)| x == i).unwrap_or(0);
            }
            Field::Chapter { level, show } => {
                self.sel[0] = 6;
                self.level = *level as i32;
                self.chapter = *show;
            }
            Field::Stat(s) => {
                self.sel[0] = 7;
                self.stat = *s;
            }
            Field::Formula { expr } => {
                self.sel[0] = 8;
                self.formula = expr.clone();
            }
            Field::Ref { target, show } => {
                self.tab = 1;
                self.pick.preselect(w, target, *show);
            }
            Field::Hidden { text, hidden } => {
                self.tab = 2;
                self.sel[2] = 0;
                self.hid_text = text.clone();
                self.hid_hidden = *hidden;
            }
            Field::Input { hint, text } => {
                self.tab = 2;
                self.sel[2] = 1;
                self.in_hint = hint.clone();
                self.in_text = text.clone();
            }
            Field::Placeholder { hint } => {
                self.tab = 2;
                self.sel[2] = 2;
                self.ph_hint = hint.clone();
            }
            Field::SetVar { name, value, show } => {
                self.tab = 4;
                self.sel[4] = 0;
                self.var_name = name.clone();
                self.var_value = value.clone();
                self.var_show = *show;
            }
            Field::GetVar { name } => {
                self.tab = 4;
                self.sel[4] = 1;
                self.var_name = name.clone();
            }
            Field::Seq { cat } => {
                self.tab = 4;
                self.sel[4] = 2;
                self.cat = cat.clone();
            }
            Field::Merge { name } => {
                self.tab = 5;
                self.db_name = name.clone();
            }
            Field::Cite { .. } => self.unsupported = true,
        }
    }

    /// Das Feld, das die Eingaben beschreiben.
    fn field(&self, w: &mut Writer) -> Option<Field> {
        let s = |i: usize| self.sel[i];
        Some(match self.tab {
            0 => match s(0) {
                0 => Field::PageNumber { offset: self.offset },
                1 => Field::PageCount,
                2 => Field::Date { fixed: self.fixed.then(|| self.fixed_val.clone().unwrap_or_else(|| self.today.clone())), fmt: self.date_fmt.clone() },
                3 => Field::Time { fixed: self.fixed.then(|| self.fixed_val.clone().unwrap_or_else(|| self.now.clone())), fmt: self.time_fmt.clone() },
                4 => Field::Info(Info::Author),
                5 => Field::Info(Info::FileName),
                6 => Field::Chapter { level: self.level.clamp(1, 10) as u8, show: self.chapter },
                7 => Field::Stat(self.stat),
                _ => Field::Formula { expr: self.formula.clone() },
            },
            1 => return self.pick.field(w),
            2 => match s(2) {
                0 => Field::Hidden { text: self.hid_text.clone(), hidden: self.hid_hidden },
                1 => Field::Input { hint: self.in_hint.clone(), text: self.in_text.clone() },
                _ => Field::Placeholder { hint: self.ph_hint.clone() },
            },
            3 => Field::Info(INFO[s(3).min(INFO.len() - 1)].0),
            4 => match s(4) {
                0 if !self.var_name.trim().is_empty() => Field::SetVar { name: self.var_name.trim().into(), value: self.var_value.clone(), show: self.var_show },
                1 if !self.var_name.trim().is_empty() => Field::GetVar { name: self.var_name.trim().into() },
                2 if !self.cat.trim().is_empty() => Field::Seq { cat: self.cat.trim().into() },
                _ => return None,
            },
            _ => {
                if self.db_name.trim().is_empty() {
                    return None;
                }
                Field::Merge { name: self.db_name.trim().into() }
            }
        })
    }

    fn can_ok(&self) -> bool {
        if self.unsupported {
            return false;
        }
        match self.tab {
            1 => self.pick.has_target(),
            4 => match self.sel[4] {
                0 | 1 => !self.var_name.trim().is_empty(),
                _ => !self.cat.trim().is_empty(),
            },
            5 => !self.db_name.trim().is_empty(),
            _ => true,
        }
    }
}

/// Liste mit Namen (Auswahl über Index).
fn names(ui: &mut egui::Ui, id: &str, items: &[&str], sel: &mut usize, h: f32) {
    let v: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    widgets::list_box(ui, id, &v, sel, h);
}

impl Dialog for FieldsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let narrow = super::super::super::narrow(ctx);
        let var_names: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for (_, f) in fields::fields_in_order(&w.d) {
                if let Field::SetVar { name, .. } = f {
                    if !v.contains(&name) {
                        v.push(name);
                    }
                }
            }
            v
        };
        let cols: Vec<String> = w.d.merge.as_ref().map(|m| m.head.clone()).unwrap_or_default();
        let ok = self.can_ok();
        let title = if self.edit { "Feldbefehl bearbeiten" } else { "Feldbefehle" };
        let r = widgets::Dlg::new("w-fields", title).width(width(ctx, 640.0)).ok(if self.edit { "Übernehmen" } else { "Einfügen" }).cancel(if self.edit { "Abbrechen" } else { "Schließen" }).ok_enabled(ok).enter_ok(false).show(ctx, |ui| {
            if self.unsupported {
                widgets::hint(ui, "Dieses Feld ist ein Literaturverweis. Lösche es und füge einen neuen über „Literaturverweis“ ein.");
            }
            widgets::tabs(ui, &mut self.tab, &TABS);
            match self.tab {
                0 => {
                    widgets::group(ui, "Feld", |ui| names(ui, "w-f-doc", &DOC, &mut self.sel[0], 150.0));
                    match self.sel[0] {
                        0 => widgets::group(ui, "Seitennummer", |ui| {
                            widgets::row(ui, "Versatz", |ui| widgets::int(ui, &mut self.offset, -99..=99));
                            caption(ui, "+1 zeigt die Nummer der nächsten Seite, −1 die der vorigen.");
                        }),
                        2 => widgets::group(ui, "Format", |ui| {
                            let labels: Vec<String> = DATE_FORMATS.iter().map(|f| format!("{}   ({f})", fields::format_date(&self.today, f))).collect();
                            let mut i = DATE_FORMATS.iter().position(|f| *f == self.date_fmt).unwrap_or(usize::MAX);
                            if widgets::list_box(ui, "w-f-datefmt", &labels, &mut i, 130.0).0 {
                                self.date_fmt = DATE_FORMATS[i].into();
                            }
                            widgets::row(ui, "Eigenes Format", |ui| widgets::text(ui, &mut self.date_fmt, "TT.MM.JJJJ"));
                            widgets::check(ui, &mut self.fixed, "Festes Datum (ändert sich nicht)");
                        }),
                        3 => widgets::group(ui, "Format", |ui| {
                            let labels: Vec<String> = TIME_FORMATS.iter().map(|f| format!("{}   ({f})", fields::format_time(&self.now, f))).collect();
                            let mut i = TIME_FORMATS.iter().position(|f| *f == self.time_fmt).unwrap_or(usize::MAX);
                            if widgets::list_box(ui, "w-f-timefmt", &labels, &mut i, 100.0).0 {
                                self.time_fmt = TIME_FORMATS[i].into();
                            }
                            widgets::row(ui, "Eigenes Format", |ui| widgets::text(ui, &mut self.time_fmt, "HH:MM"));
                            widgets::check(ui, &mut self.fixed, "Feste Uhrzeit (ändert sich nicht)");
                        }),
                        6 => widgets::group(ui, "Kapitel", |ui| {
                            widgets::row(ui, "Bis Ebene", |ui| widgets::int(ui, &mut self.level, 1..=10));
                            widgets::row(ui, "Zeigen", |ui| widgets::combo(ui, "w-f-chap", &mut self.chapter, &[(ChapterShow::Name, "Name"), (ChapterShow::Number, "Nummer"), (ChapterShow::Both, "Nummer und Name")]));
                        }),
                        7 => widgets::group(ui, "Statistik", |ui| {
                            widgets::row(ui, "Zählen", |ui| widgets::combo(ui, "w-f-stat", &mut self.stat, &[(Stat::Pages, "Seiten"), (Stat::Paras, "Absätze"), (Stat::Words, "Wörter"), (Stat::Chars, "Zeichen"), (Stat::Tables, "Tabellen"), (Stat::Images, "Bilder")]));
                        }),
                        8 => widgets::group(ui, "Formel", |ui| {
                            widgets::text(ui, &mut self.formula, "=3*4");
                            caption(ui, "In Tabellen auch mit Zellen, z. B. =sum(<A1:B2>).");
                        }),
                        _ => {}
                    }
                }
                1 => {
                    self.pick.ui(ui, w, narrow);
                }
                2 => {
                    widgets::group(ui, "Funktion", |ui| names(ui, "w-f-fn", &FUNC, &mut self.sel[2], 100.0));
                    match self.sel[2] {
                        0 => widgets::group(ui, "Versteckter Text", |ui| {
                            widgets::row(ui, "Text", |ui| widgets::text(ui, &mut self.hid_text, "Dieser Text kann ausgeblendet werden"));
                            widgets::check(ui, &mut self.hid_hidden, "Text verbergen");
                        }),
                        1 => widgets::group(ui, "Eingabefeld", |ui| {
                            widgets::row(ui, "Hinweis", |ui| widgets::text(ui, &mut self.in_hint, "Was soll eingegeben werden?"));
                            widgets::row(ui, "Vorgabe", |ui| widgets::text(ui, &mut self.in_text, "Vorgabetext"));
                        }),
                        _ => widgets::group(ui, "Platzhalter", |ui| {
                            widgets::row(ui, "Hinweis", |ui| widgets::text(ui, &mut self.ph_hint, "Hier klicken"));
                        }),
                    }
                }
                3 => {
                    widgets::group(ui, "Dokumentinfo", |ui| {
                        let l: Vec<&str> = INFO.iter().map(|(_, n)| *n).collect();
                        names(ui, "w-f-info", &l, &mut self.sel[3], 170.0);
                        caption(ui, "Die Werte stehen unter Datei > Eigenschaften.");
                    });
                }
                4 => {
                    widgets::group(ui, "Art", |ui| names(ui, "w-f-var", &VARS, &mut self.sel[4], 100.0));
                    match self.sel[4] {
                        0 => widgets::group(ui, "Variable setzen", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.var_name, "z. B. Kunde"));
                            widgets::row(ui, "Wert", |ui| widgets::text(ui, &mut self.var_value, "Wert"));
                            widgets::check(ui, &mut self.var_show, "Wert im Text zeigen");
                        }),
                        1 => widgets::group(ui, "Variable anzeigen", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::combo_edit(ui, "w-f-varname", &mut self.var_name, &var_names, 240.0));
                            if var_names.is_empty() {
                                widgets::hint(ui, "Noch keine Variable gesetzt. Setze sie zuerst mit „Variable setzen“.");
                            }
                        }),
                        _ => widgets::group(ui, "Nummernkreis", |ui| {
                            let items: Vec<String> = ["Abbildung", "Tabelle", "Text", "Zeichnung"].iter().map(|s| s.to_string()).collect();
                            widgets::row(ui, "Kategorie", |ui| widgets::combo_edit(ui, "w-f-cat", &mut self.cat, &items, 240.0));
                            caption(ui, "Zählt fortlaufend, z. B. für Beschriftungen.");
                        }),
                    }
                }
                _ => {
                    widgets::group(ui, "Seriendruckfeld", |ui| {
                        if cols.is_empty() {
                            widgets::hint(ui, "Es ist noch keine Datenquelle gewählt (Extras > Serienbrief > Datenquelle). Du kannst den Spaltennamen auch selbst eintippen.");
                        } else {
                            let before = self.db_sel;
                            pick_list(ui, "w-f-db", &cols, &mut self.db_sel, &mut self.db_filter, 170.0);
                            if self.db_sel != before {
                                if let Some(n) = self.db_sel.and_then(|i| cols.get(i)) {
                                    self.db_name = n.clone();
                                }
                            }
                        }
                        widgets::row(ui, "Spaltenname", |ui| widgets::text(ui, &mut self.db_name, "Name"));
                    });
                }
            }
        });
        match r {
            Done::Ok => {
                let Some(f) = self.field(w) else { return true };
                if self.edit {
                    let pos = self.pos;
                    w.apply(sh.now, |d| fields::set_field(d, pos, f));
                    false
                } else {
                    w.insert_field(f, sh.now);
                    sh.toast("Feld eingefügt");
                    true
                }
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Dialog „Seriendruckfeld“: Spalten der Datenquelle.
pub struct MergeFieldDlg {
    sel: Option<usize>,
    filter: String,
}

impl MergeFieldDlg {
    /// Neuer Dialog.
    pub fn new(_w: &Writer) -> MergeFieldDlg {
        MergeFieldDlg { sel: None, filter: String::new() }
    }
}

impl Dialog for MergeFieldDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let head: Vec<String> = w.d.merge.as_ref().map(|m| m.head.clone()).unwrap_or_default();
        let none = head.is_empty();
        let sample = self.sel.and_then(|i| head.get(i)).and_then(|n| w.d.merge.as_ref().and_then(|m| m.value(0, n))).map(str::to_string);
        let mut dbl = false;
        let mut dlg = widgets::Dlg::new("w-mergefield", "Seriendruckfeld").width(width(ctx, 420.0)).ok("Einfügen").cancel("Schließen").ok_enabled(self.sel.is_some());
        if none {
            dlg = dlg.ok_enabled(false).extra(&["Datenquelle wählen …"]);
        }
        let r = dlg.show(ctx, |ui| {
            widgets::group(ui, "Spalten der Datenquelle", |ui| {
                if none {
                    widgets::hint(ui, "Es ist noch keine Datenquelle gewählt. Wähle eine Tabelle (CSV) mit den Adressen oder Daten.");
                } else {
                    dbl = pick_list(ui, "w-mergefield-list", &head, &mut self.sel, &mut self.filter, 200.0).1;
                    if let Some(s) = &sample {
                        caption(ui, &format!("Erster Datensatz: {s}"));
                    }
                }
            });
        });
        let insert = |this: &mut MergeFieldDlg, w: &mut Writer, sh: &mut Shared| {
            if let Some(n) = this.sel.and_then(|i| head.get(i)) {
                w.insert_field(Field::Merge { name: n.clone() }, sh.now);
            }
        };
        match r {
            Done::Ok => {
                insert(self, w, sh);
                true
            }
            Done::Extra(_) => {
                w.run(Cmd::MergeData, sh, ctx);
                false
            }
            Done::Cancel => false,
            Done::Open => {
                if dbl {
                    insert(self, w, sh);
                }
                true
            }
        }
    }
}
