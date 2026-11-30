//! Feldbefehle (einfügen und bearbeiten) und Seriendruckfeld.

use super::super::super::widgets::{self, Done};
use super::super::super::{Cmd, Dialog, Writer};
use super::refs::RefPick;
use super::{caption, pick_list, width};
use crate::app::Shared;
use owndraw_core::ownwrite::cond::NUM_FORMATS;
use owndraw_core::ownwrite::fields::{self, DATE_FORMATS, SENDER_PARTS, TIME_FORMATS};
use owndraw_core::ownwrite::{ChapterShow, Field, Info, Inline, PlaceholderKind, Pos, Stat, UserField};

const DOC: [&str; 11] = ["Seitennummer", "Seitenanzahl", "Datum", "Uhrzeit", "Autor", "Dateiname", "Kapitel", "Statistik", "Formel", "Absender", "Vorlage"];
const FUNC: [&str; 8] = ["Versteckter Text", "Eingabefeld", "Platzhalter", "Bedingter Text", "Versteckter Absatz", "Eingabeliste", "Kombinierte Zeichen", "Makro ausführen"];
const INFO: [(Info, &str); 10] = [
    (Info::Title, "Titel"),
    (Info::Subject, "Thema"),
    (Info::Keywords, "Schlüsselwörter"),
    (Info::Description, "Beschreibung"),
    (Info::Created, "Erstellt"),
    (Info::Modified, "Geändert"),
    (Info::EditTime, "Bearbeitungszeit"),
    (Info::Printed, "Gedruckt"),
    (Info::Revision, "Versionsnummer"),
    (Info::Template, "Dokumentvorlage"),
];
/// Letzter Eintrag der Dokumentinfo-Liste: benutzerdefinierte Eigenschaft.
const INFO_CUSTOM: usize = INFO.len();
const VARS: [&str; 6] = ["Variable setzen", "Variable anzeigen", "Nummernkreis", "Benutzerfeld", "Seitenvariable setzen", "Seitenvariable anzeigen"];
const DB: [&str; 5] = ["Seriendruckfeld", "Datensatznummer", "Nächster Datensatz", "Beliebiger Datensatz", "Datenbankname"];
const TABS: [&str; 6] = ["Dokument", "Querverweise", "Funktionen", "Dokumentinfo", "Variablen", "Datenbank"];
const COND_HINT: &str = "Bedingung, z. B. Anzahl > 3 AND Ort == \"Bonn\". Namen sind Variablen, Eingabefelder, Benutzerfelder, eigene Dokumenteigenschaften und im Seriendruck die Spalten. Vergleiche: == != < > <= >=, verknüpft mit AND, OR, NOT.";

/// Dialog „Feldbefehle“ (einfügen) bzw. „Feldbefehl bearbeiten“.
pub struct FieldsDlg {
    edit: bool,
    pos: Pos,
    tab: usize,
    /// Das bearbeitete Feld ist ein Literaturverweis (öffnet „Literaturverweis bearbeiten“).
    cite: bool,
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
    /// Zahlenformat für Variablen, Formel und Benutzerfeld.
    fmt: String,
    hid_text: String,
    hid_hidden: bool,
    hid_cond: String,
    in_hint: String,
    in_text: String,
    in_var: String,
    ph_hint: String,
    ph_kind: PlaceholderKind,
    cond: String,
    then: String,
    other: String,
    dd_name: String,
    dd_items: String,
    dd_value: String,
    comb: String,
    sender: usize,
    custom: String,
    var_name: String,
    var_value: String,
    var_show: bool,
    uf_num: bool,
    pv_on: bool,
    pv_offset: i32,
    cat: String,
    db_name: String,
    db_filter: String,
    db_sel: Option<usize>,
    rec_cond: String,
    rec_num: i32,
    /// Makro ausführen: Name, Befehlsfolge (Kopie) und angezeigter Text.
    mac_name: String,
    mac_cmds: Vec<String>,
    mac_text: String,
}

impl FieldsDlg {
    /// `edit`: Feld an der Schreibmarke ändern.
    pub fn new(w: &Writer, edit: bool) -> FieldsDlg {
        let iso = crate::session::rfc3339_now();
        let mut d = FieldsDlg {
            edit,
            pos: w.cur,
            tab: 0,
            cite: false,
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
            fmt: String::new(),
            hid_text: String::new(),
            hid_hidden: true,
            hid_cond: String::new(),
            in_hint: String::new(),
            in_text: String::new(),
            in_var: String::new(),
            ph_hint: "Hier klicken".into(),
            ph_kind: PlaceholderKind::Text,
            cond: String::new(),
            then: String::new(),
            other: String::new(),
            dd_name: String::new(),
            dd_items: String::new(),
            dd_value: String::new(),
            comb: String::new(),
            sender: 0,
            custom: w.d.meta.custom.first().map(|(k, _)| k.clone()).unwrap_or_default(),
            var_name: String::new(),
            var_value: String::new(),
            var_show: false,
            uf_num: false,
            pv_on: true,
            pv_offset: 0,
            cat: "Abbildung".into(),
            db_name: String::new(),
            db_filter: String::new(),
            db_sel: None,
            rec_cond: String::new(),
            rec_num: 1,
            mac_name: w.opts.custom.macros.first().map(|m| m.name.clone()).unwrap_or_default(),
            mac_cmds: w.opts.custom.macros.first().map(|m| m.cmds.clone()).unwrap_or_default(),
            mac_text: String::new(),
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
        // Karte und Listeneintrag wählen
        let t = |d: &mut FieldsDlg, tab: usize, i: usize| {
            d.tab = tab;
            d.sel[tab] = i;
        };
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
            Field::Info(i) => t(self, 3, INFO.iter().position(|(x, _)| x == i).unwrap_or(0)),
            Field::Chapter { level, show } => {
                self.sel[0] = 6;
                self.level = *level as i32;
                self.chapter = *show;
            }
            Field::Stat(s) => {
                self.sel[0] = 7;
                self.stat = *s;
            }
            Field::Formula { expr, fmt } => {
                self.sel[0] = 8;
                self.formula = expr.clone();
                self.fmt = fmt.clone();
            }
            Field::Sender { part } => {
                self.sel[0] = 9;
                self.sender = SENDER_PARTS.iter().position(|(k, _)| k == part).unwrap_or(0);
            }
            Field::Ref { target, show } => {
                self.tab = 1;
                self.pick.preselect(w, target, *show);
            }
            Field::Hidden { text, hidden, cond } => {
                t(self, 2, 0);
                self.hid_text = text.clone();
                self.hid_hidden = *hidden;
                self.hid_cond = cond.clone();
            }
            Field::Input { hint, text, var } => {
                t(self, 2, 1);
                self.in_hint = hint.clone();
                self.in_text = text.clone();
                self.in_var = var.clone();
            }
            Field::Placeholder { hint, kind } => {
                t(self, 2, 2);
                self.ph_hint = hint.clone();
                self.ph_kind = *kind;
            }
            Field::Cond { cond, then, other } => {
                t(self, 2, 3);
                self.cond = cond.clone();
                self.then = then.clone();
                self.other = other.clone();
            }
            Field::HiddenPara { cond } => {
                t(self, 2, 4);
                self.cond = cond.clone();
            }
            Field::DropDown { name, items, value } => {
                t(self, 2, 5);
                self.dd_name = name.clone();
                self.dd_items = items.join("\n");
                self.dd_value = value.clone();
            }
            Field::Combined { text } => {
                t(self, 2, 6);
                self.comb = text.clone();
            }
            Field::CustomInfo { name } => {
                t(self, 3, INFO_CUSTOM);
                self.custom = name.clone();
            }
            Field::SetVar { name, value, show, fmt } => {
                t(self, 4, 0);
                self.var_name = name.clone();
                self.var_value = value.clone();
                self.var_show = *show;
                self.fmt = fmt.clone();
            }
            Field::GetVar { name, fmt } => {
                t(self, 4, 1);
                self.var_name = name.clone();
                self.fmt = fmt.clone();
            }
            Field::Seq { cat } => {
                t(self, 4, 2);
                self.cat = cat.clone();
            }
            Field::User { name } => {
                t(self, 4, 3);
                self.var_name = name.clone();
                if let Some(u) = w.d.user_fields.iter().find(|u| u.name == *name) {
                    self.var_value = u.value.clone();
                    self.uf_num = u.num;
                    self.fmt = u.fmt.clone();
                }
            }
            Field::PageVarSet { on, offset } => {
                t(self, 4, 4);
                self.pv_on = *on;
                self.pv_offset = *offset;
            }
            Field::PageVarGet => t(self, 4, 5),
            Field::Merge { name } => {
                t(self, 5, 0);
                self.db_name = name.clone();
            }
            Field::RecordNumber => t(self, 5, 1),
            Field::NextRecord { cond } => {
                t(self, 5, 2);
                self.rec_cond = cond.clone();
            }
            Field::AnyRecord { cond, num } => {
                t(self, 5, 3);
                self.rec_cond = cond.clone();
                self.rec_num = (*num as i32).max(1);
            }
            Field::DbName => t(self, 5, 4),
            Field::Macro { name, cmds, text } => {
                t(self, 2, 7);
                self.mac_name = name.clone();
                self.mac_cmds = cmds.clone();
                self.mac_text = text.clone();
            }
            Field::Cite { .. } => self.cite = true,
        }
    }

    /// Das Feld, das die Eingaben beschreiben.
    fn field(&self, w: &mut Writer) -> Option<Field> {
        let s = |i: usize| self.sel[i];
        let name = self.var_name.trim().to_string();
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
                8 => Field::Formula { expr: self.formula.clone(), fmt: self.fmt.clone() },
                9 => Field::Sender { part: SENDER_PARTS[self.sender.min(SENDER_PARTS.len() - 1)].0.into() },
                _ => Field::Info(Info::Template),
            },
            1 => return self.pick.field(w),
            2 => match s(2) {
                0 => Field::Hidden { text: self.hid_text.clone(), hidden: self.hid_hidden, cond: self.hid_cond.trim().into() },
                1 => Field::Input { hint: self.in_hint.clone(), text: self.in_text.clone(), var: self.in_var.trim().into() },
                2 => Field::Placeholder { hint: self.ph_hint.clone(), kind: self.ph_kind },
                3 => Field::Cond { cond: self.cond.trim().into(), then: self.then.clone(), other: self.other.clone() },
                4 => Field::HiddenPara { cond: self.cond.trim().into() },
                5 => {
                    let items = dd_list(&self.dd_items);
                    if items.is_empty() {
                        return None;
                    }
                    let value = if items.contains(&self.dd_value) { self.dd_value.clone() } else { items[0].clone() };
                    Field::DropDown { name: self.dd_name.trim().into(), items, value }
                }
                6 => Field::Combined { text: self.comb.chars().take(6).collect() },
                _ => {
                    if self.mac_name.trim().is_empty() && self.mac_cmds.is_empty() {
                        return None;
                    }
                    Field::Macro { name: self.mac_name.trim().into(), cmds: self.mac_cmds.clone(), text: self.mac_text.clone() }
                }
            },
            3 if s(3) >= INFO_CUSTOM => {
                if self.custom.trim().is_empty() {
                    return None;
                }
                Field::CustomInfo { name: self.custom.trim().into() }
            }
            3 => Field::Info(INFO[s(3).min(INFO.len() - 1)].0),
            4 => match s(4) {
                0 if !name.is_empty() => Field::SetVar { name, value: self.var_value.clone(), show: self.var_show, fmt: self.fmt.clone() },
                1 if !name.is_empty() => Field::GetVar { name, fmt: self.fmt.clone() },
                2 if !self.cat.trim().is_empty() => Field::Seq { cat: self.cat.trim().into() },
                3 if !name.is_empty() => Field::User { name },
                4 => Field::PageVarSet { on: self.pv_on, offset: self.pv_offset },
                5 => Field::PageVarGet,
                _ => return None,
            },
            _ => match s(5) {
                1 => Field::RecordNumber,
                2 => Field::NextRecord { cond: self.rec_cond.trim().into() },
                3 => Field::AnyRecord { cond: self.rec_cond.trim().into(), num: self.rec_num.max(1) as u32 },
                4 => Field::DbName,
                _ => {
                    if self.db_name.trim().is_empty() {
                        return None;
                    }
                    Field::Merge { name: self.db_name.trim().into() }
                }
            },
        })
    }

    fn can_ok(&self) -> bool {
        match self.tab {
            1 => self.pick.has_target(),
            2 if self.sel[2] == 5 => !dd_list(&self.dd_items).is_empty(),
            2 if self.sel[2] == 6 => !self.comb.trim().is_empty(),
            2 if self.sel[2] == 7 => !self.mac_name.trim().is_empty() || !self.mac_cmds.is_empty(),
            3 if self.sel[3] >= INFO_CUSTOM => !self.custom.trim().is_empty(),
            4 => match self.sel[4] {
                0 | 1 | 3 => !self.var_name.trim().is_empty(),
                2 => !self.cat.trim().is_empty(),
                _ => true,
            },
            5 if self.sel[5] == 0 => !self.db_name.trim().is_empty(),
            _ => true,
        }
    }
}

/// Einträge einer Eingabeliste (eine Zeile je Eintrag, leere Zeilen fallen weg).
fn dd_list(s: &str) -> Vec<String> {
    s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// Liste mit Namen (Auswahl über Index).
fn names(ui: &mut egui::Ui, id: &str, items: &[&str], sel: &mut usize, h: f32) {
    let v: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    widgets::list_box(ui, id, &v, sel, h);
}

/// Auswahl des Zahlenformats.
fn num_format(ui: &mut egui::Ui, id: &str, fmt: &mut String) {
    widgets::row(ui, "Zahlenformat", |ui| {
        let items: Vec<(usize, &str)> = NUM_FORMATS.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
        let mut i = NUM_FORMATS.iter().position(|(f, _)| f == fmt).unwrap_or(usize::MAX);
        let known = i != usize::MAX;
        if !known {
            i = 0;
        }
        if widgets::combo(ui, id, &mut i, &items) {
            *fmt = NUM_FORMATS[i.min(NUM_FORMATS.len() - 1)].0.into();
        }
    });
    widgets::row(ui, "Eigenes Format", |ui| widgets::text(ui, fmt, "z. B. #.##0,00 €"));
}

impl Dialog for FieldsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        if self.cite {
            w.run(Cmd::EditCite, sh, ctx);
            return false;
        }
        let narrow = super::super::super::narrow(ctx);
        let var_names: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for (_, f) in fields::fields_in_order(&w.d) {
                let n = match f {
                    Field::SetVar { name, .. } | Field::DropDown { name, .. } => name,
                    Field::Input { var, .. } => var,
                    _ => continue,
                };
                if !n.trim().is_empty() && !v.contains(&n) {
                    v.push(n);
                }
            }
            v
        };
        let user_names: Vec<String> = w.d.user_fields.iter().map(|u| u.name.clone()).collect();
        let custom_names: Vec<String> = w.d.meta.custom.iter().map(|(k, _)| k.clone()).collect();
        let cols: Vec<String> = w.d.merge.as_ref().map(|m| m.head.clone()).unwrap_or_default();
        let ok = self.can_ok();
        let mut set_ref = false;
        let title = if self.edit { "Feldbefehl bearbeiten" } else { "Feldbefehle" };
        let r = widgets::Dlg::new("w-fields", title).width(width(ctx, 640.0)).ok(if self.edit { "Übernehmen" } else { "Einfügen" }).cancel(if self.edit { "Abbrechen" } else { "Schließen" }).ok_enabled(ok).enter_ok(false).show(ctx, |ui| {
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
                            num_format(ui, "w-f-fmlfmt", &mut self.fmt);
                        }),
                        9 => widgets::group(ui, "Absender", |ui| {
                            let items: Vec<(usize, &str)> = SENDER_PARTS.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
                            widgets::row(ui, "Angabe", |ui| widgets::combo(ui, "w-f-sender", &mut self.sender, &items));
                            let v = fields::sender(&w.cx(), SENDER_PARTS[self.sender.min(SENDER_PARTS.len() - 1)].0);
                            caption(ui, &if v.is_empty() { "Noch nicht eingetragen – Extras ▸ Benutzerdaten …".to_string() } else { format!("Zurzeit: {v}") });
                        }),
                        10 => widgets::group(ui, "Vorlage", |ui| {
                            let t = w.d.meta.template.trim().to_string();
                            caption(ui, &if t.is_empty() { "Das Dokument stammt aus keiner Dokumentvorlage.".to_string() } else { format!("Dokumentvorlage: {t}") });
                        }),
                        _ => {}
                    }
                }
                1 => {
                    self.pick.ui(ui, w, narrow);
                    set_ref = self.pick.set_ui(ui);
                }
                2 => {
                    widgets::group(ui, "Funktion", |ui| names(ui, "w-f-fn", &FUNC, &mut self.sel[2], 150.0));
                    match self.sel[2] {
                        0 => widgets::group(ui, "Versteckter Text", |ui| {
                            widgets::row(ui, "Text", |ui| widgets::text(ui, &mut self.hid_text, "Dieser Text kann ausgeblendet werden"));
                            widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.hid_cond, "leer = Schalter unten"));
                            ui.add_enabled_ui(self.hid_cond.trim().is_empty(), |ui| widgets::check(ui, &mut self.hid_hidden, "Text verbergen"));
                            caption(ui, &format!("Mit Bedingung ist der Text verborgen, solange sie erfüllt ist. {COND_HINT}"));
                        }),
                        1 => widgets::group(ui, "Eingabefeld", |ui| {
                            widgets::row(ui, "Hinweis", |ui| widgets::text(ui, &mut self.in_hint, "Was soll eingegeben werden?"));
                            widgets::row(ui, "Vorgabe", |ui| widgets::text(ui, &mut self.in_text, "Vorgabetext"));
                            widgets::row(ui, "Setzt Variable", |ui| widgets::combo_edit(ui, "w-f-invar", &mut self.in_var, &var_names, 240.0));
                            caption(ui, "Mit Variablennamen gilt der eingegebene Wert danach als Variable (für „Variable anzeigen“ und Bedingungen).");
                        }),
                        2 => widgets::group(ui, "Platzhalter", |ui| {
                            let kinds: Vec<(PlaceholderKind, &str)> = PlaceholderKind::ALL.iter().map(|k| (*k, k.label())).collect();
                            widgets::row(ui, "Art", |ui| widgets::combo(ui, "w-f-phkind", &mut self.ph_kind, &kinds));
                            widgets::row(ui, "Hinweis", |ui| widgets::text(ui, &mut self.ph_hint, "Hier klicken"));
                            caption(ui, "Ein Klick auf den Platzhalter wählt ihn zum Überschreiben aus (Text) bzw. fügt an seiner Stelle eine Tabelle, ein Bild, einen Rahmen oder ein Objekt ein.");
                        }),
                        3 => widgets::group(ui, "Bedingter Text", |ui| {
                            widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.cond, "z. B. Anrede == \"Frau\""));
                            widgets::row(ui, "Dann", |ui| widgets::text(ui, &mut self.then, "Text, wenn erfüllt"));
                            widgets::row(ui, "Sonst", |ui| widgets::text(ui, &mut self.other, "Text, wenn nicht erfüllt"));
                            caption(ui, COND_HINT);
                        }),
                        4 => widgets::group(ui, "Versteckter Absatz", |ui| {
                            widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.cond, "leer = immer ausblenden"));
                            caption(ui, &format!("Blendet den ganzen Absatz aus, solange die Bedingung erfüllt ist; Ansicht ▸ Ausgeblendete Absätze zeigt ihn trotzdem. {COND_HINT}"));
                        }),
                        5 => widgets::group(ui, "Eingabeliste", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.dd_name, "z. B. Zahlungsart (optional)"));
                            caption(ui, "Einträge, je Zeile einer:");
                            widgets::text_multi(ui, &mut self.dd_items, "Überweisung\nLastschrift\nBar", 4);
                            let items = dd_list(&self.dd_items);
                            if !items.is_empty() {
                                if !items.contains(&self.dd_value) {
                                    self.dd_value = items[0].clone();
                                }
                                widgets::row(ui, "Ausgewählt", |ui| widgets::combo_str(ui, "w-f-ddval", &mut self.dd_value, &items, 220.0));
                            }
                            caption(ui, "Ein Klick auf das Feld im Text öffnet die Auswahl. Mit Namen gilt die Auswahl als Variable.");
                        }),
                        7 => widgets::group(ui, "Makro ausführen", |ui| {
                            let names: Vec<String> = w.opts.custom.macros.iter().map(|m| m.name.clone()).collect();
                            if names.is_empty() {
                                widgets::hint(ui, "Es gibt noch keine Makros. Zeichne eins auf unter Extras ▸ Makros ▸ Befehle aufzeichnen.");
                            } else {
                                let before = self.mac_name.clone();
                                widgets::row(ui, "Makro", |ui| widgets::combo_str(ui, "w-f-macro", &mut self.mac_name, &names, 240.0));
                                if self.mac_name != before || self.mac_cmds.is_empty() {
                                    if let Some(m) = w.opts.custom.macro_by(&self.mac_name) {
                                        self.mac_cmds = m.cmds.clone();
                                    }
                                }
                            }
                            widgets::row(ui, "Angezeigter Text", |ui| widgets::text(ui, &mut self.mac_text, "leer = Makroname"));
                            if !self.mac_cmds.is_empty() {
                                caption(ui, &format!("Befehle: {}", self.mac_cmds.join(" › ")));
                            }
                            caption(ui, "Doppelklick auf das Feld (bzw. Strg+Klick, im Lesemodus Klick) führt die Befehlsfolge aus. Sie wird ins Dokument kopiert und läuft so auch auf anderen Geräten.");
                        }),
                        _ => widgets::group(ui, "Kombinierte Zeichen", |ui| {
                            widgets::row(ui, "Zeichen", |ui| widgets::text(ui, &mut self.comb, "bis zu 6 Zeichen"));
                            let n = self.comb.chars().count();
                            if n > 6 {
                                widgets::hint(ui, "Nur die ersten 6 Zeichen werden verwendet.");
                            }
                            caption(ui, "Die Zeichen stehen in halber Größe auf zwei Zeilen übereinander (obere Hälfte zuerst).");
                        }),
                    }
                }
                3 => {
                    widgets::group(ui, "Dokumentinfo", |ui| {
                        let mut l: Vec<&str> = INFO.iter().map(|(_, n)| *n).collect();
                        l.push("Benutzerdefiniert");
                        names(ui, "w-f-info", &l, &mut self.sel[3], 200.0);
                        caption(ui, "Die Werte stehen unter Datei ▸ Eigenschaften. Bearbeitungszeit und Versionsnummer zählen beim Speichern weiter, „Gedruckt“ beim Drucken.");
                    });
                    if self.sel[3] >= INFO_CUSTOM {
                        widgets::group(ui, "Benutzerdefinierte Eigenschaft", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::combo_edit(ui, "w-f-custom", &mut self.custom, &custom_names, 240.0));
                            if custom_names.is_empty() {
                                widgets::hint(ui, "Das Dokument hat noch keine eigenen Eigenschaften (Datei ▸ Eigenschaften ▸ Benutzerdefiniert).");
                            }
                        });
                    }
                }
                4 => {
                    widgets::group(ui, "Art", |ui| names(ui, "w-f-var", &VARS, &mut self.sel[4], 150.0));
                    match self.sel[4] {
                        0 => widgets::group(ui, "Variable setzen", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.var_name, "z. B. Kunde"));
                            widgets::row(ui, "Wert", |ui| widgets::text(ui, &mut self.var_value, "Wert"));
                            widgets::check(ui, &mut self.var_show, "Wert im Text zeigen");
                            num_format(ui, "w-f-setfmt", &mut self.fmt);
                        }),
                        1 => widgets::group(ui, "Variable anzeigen", |ui| {
                            widgets::row(ui, "Name", |ui| widgets::combo_edit(ui, "w-f-varname", &mut self.var_name, &var_names, 240.0));
                            if var_names.is_empty() {
                                widgets::hint(ui, "Noch keine Variable gesetzt. Setze sie zuerst mit „Variable setzen“.");
                            }
                            num_format(ui, "w-f-getfmt", &mut self.fmt);
                        }),
                        2 => widgets::group(ui, "Nummernkreis", |ui| {
                            let items: Vec<String> = ["Abbildung", "Tabelle", "Text", "Zeichnung"].iter().map(|s| s.to_string()).collect();
                            widgets::row(ui, "Kategorie", |ui| widgets::combo_edit(ui, "w-f-cat", &mut self.cat, &items, 240.0));
                            caption(ui, "Zählt fortlaufend, z. B. für Beschriftungen. Zählart und Kapitelnummer stellst du unter Einfügen ▸ Beschriftung ein.");
                        }),
                        3 => widgets::group(ui, "Benutzerfeld", |ui| {
                            let before = self.var_name.clone();
                            widgets::row(ui, "Name", |ui| widgets::combo_edit(ui, "w-f-ufname", &mut self.var_name, &user_names, 240.0));
                            if self.var_name != before {
                                if let Some(u) = w.d.user_fields.iter().find(|u| u.name == self.var_name.trim()) {
                                    self.var_value = u.value.clone();
                                    self.uf_num = u.num;
                                    self.fmt = u.fmt.clone();
                                }
                            }
                            widgets::row(ui, "Wert", |ui| widgets::text(ui, &mut self.var_value, "Wert für das ganze Dokument"));
                            widgets::check(ui, &mut self.uf_num, "Wert ist eine Zahl");
                            if self.uf_num {
                                num_format(ui, "w-f-uffmt", &mut self.fmt);
                            }
                            caption(ui, "Ein Benutzerfeld hat im ganzen Dokument denselben Wert; ändert man ihn, ändern sich alle Stellen.");
                        }),
                        4 => widgets::group(ui, "Seitenvariable setzen", |ui| {
                            widgets::check(ui, &mut self.pv_on, "Zählung ab dieser Seite einschalten");
                            widgets::row(ui, "Versatz", |ui| widgets::int(ui, &mut self.pv_offset, -999..=999));
                            caption(ui, "„Seitenvariable anzeigen“ zeigt danach die Seiten ab hier: 1 auf dieser Seite, 2 auf der nächsten (plus Versatz).");
                        }),
                        _ => widgets::group(ui, "Seitenvariable anzeigen", |ui| {
                            caption(ui, "Zeigt die Seitennummer gezählt ab dem letzten „Seitenvariable setzen“ davor; ohne dieses bleibt das Feld leer.");
                        }),
                    }
                }
                _ => {
                    widgets::group(ui, "Art", |ui| names(ui, "w-f-dbkind", &DB, &mut self.sel[5], 120.0));
                    match self.sel[5] {
                        0 => widgets::group(ui, "Seriendruckfeld", |ui| {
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
                        }),
                        1 => widgets::group(ui, "Datensatznummer", |ui| caption(ui, "Zeigt im Serienbrief die Nummer des aktuellen Datensatzes (1, 2, 3 …).")),
                        2 => widgets::group(ui, "Nächster Datensatz", |ui| {
                            widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.rec_cond, "leer = immer"));
                            caption(ui, &format!("Alle Seriendruckfelder dahinter zeigen den nächsten Datensatz (z. B. mehrere Etiketten auf einer Seite). {COND_HINT}"));
                        }),
                        3 => widgets::group(ui, "Beliebiger Datensatz", |ui| {
                            widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut self.rec_cond, "leer = immer"));
                            widgets::row(ui, "Datensatz", |ui| widgets::int(ui, &mut self.rec_num, 1..=100000));
                            caption(ui, "Ist die Bedingung erfüllt, zeigen die Seriendruckfelder dahinter den Datensatz mit dieser Nummer.");
                        }),
                        _ => widgets::group(ui, "Datenbankname", |ui| caption(ui, "Zeigt den Namen der Datenquelle (Dateiname der Tabelle).")),
                    }
                }
            }
        });
        if set_ref {
            self.pick.apply_set(w, sh);
            return true;
        }
        match r {
            Done::Ok => {
                let Some(f) = self.field(w) else { return true };
                // Benutzerfeld: Wert im Dokument ablegen
                if let Field::User { name } = &f {
                    let uf = UserField { name: name.clone(), value: self.var_value.clone(), num: self.uf_num, fmt: if self.uf_num { self.fmt.clone() } else { String::new() } };
                    let pos = self.pos;
                    let edit = self.edit;
                    let f2 = f.clone();
                    w.apply(sh.now, |d| {
                        match d.user_fields.iter_mut().find(|u| u.name == uf.name) {
                            Some(u) => *u = uf,
                            None => d.user_fields.push(uf),
                        }
                        if edit {
                            fields::set_field(d, pos, f2);
                        }
                    });
                    if !edit {
                        w.insert_field(f, sh.now);
                        sh.toast("Feld eingefügt");
                    }
                    return !self.edit;
                }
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
