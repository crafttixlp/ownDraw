//! Kleine Dialoge: Zeilennummerierung, Sprache, AutoKorrektur-Optionen.

use super::{dw, LANGS};
use crate::app::Shared;
use crate::style::{self, c, fs, pal};
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Cmd, Dialog, Writer};
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{edit, nav, CharProps, LineNumOpts, LineNumPos, NumKind};
use serde_json::{json, Value};

/// Dialog „Zeilennummerierung“.
pub struct LineNumDlg {
    on: bool,
    every: i32,
    o: LineNumOpts,
    sep_every: i32,
    styles: Vec<String>,
}

impl LineNumDlg {
    /// Öffnet den Dialog mit den Einstellungen des Dokuments.
    pub fn new(w: &Writer) -> Self {
        let o = w.d.set.line_num.clone();
        let mut styles = vec![String::new()];
        styles.extend(styleops::names(&w.d, StyleKind::Char));
        LineNumDlg { on: w.d.set.line_numbers, every: w.d.set.line_numbers_every.max(1) as i32, sep_every: o.sep_every as i32, o, styles }
    }
}

/// Zahlformate der Zeilennummern.
const LN_NUMS: [(u8, &str); 5] = [(0, "1, 2, 3"), (1, "A, B, C"), (2, "a, b, c"), (3, "I, II, III"), (4, "i, ii, iii")];

fn ln_num_idx(k: &NumKind) -> u8 {
    match k {
        NumKind::AlphaUpper => 1,
        NumKind::AlphaLower => 2,
        NumKind::RomanUpper => 3,
        NumKind::RomanLower => 4,
        _ => 0,
    }
}

fn ln_num_from(i: u8) -> NumKind {
    match i {
        1 => NumKind::AlphaUpper,
        2 => NumKind::AlphaLower,
        3 => NumKind::RomanUpper,
        4 => NumKind::RomanLower,
        _ => NumKind::Arabic,
    }
}

impl Dialog for LineNumDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-linenum", "Zeilennummerierung").width(dw(ctx, 520.0)).show(ctx, |ui| {
            widgets::check(ui, &mut self.on, "Nummerierung einschalten");
            ui.add_enabled_ui(self.on, |ui| {
                widgets::group(ui, "Ansicht", |ui| {
                    widgets::row(ui, "Zeichenvorlage", |ui| {
                        let mut cur = self.o.char_style.clone();
                        if widgets::combo_str(ui, "w-ln-cs", &mut cur, &self.styles, 220.0) {
                            self.o.char_style = cur;
                        }
                    });
                    widgets::row(ui, "Format", |ui| {
                        let mut i = ln_num_idx(&self.o.num);
                        if widgets::combo(ui, "w-ln-num", &mut i, &LN_NUMS) {
                            self.o.num = ln_num_from(i);
                        }
                    });
                    widgets::row(ui, "Position", |ui| widgets::combo(ui, "w-ln-pos", &mut self.o.pos, &[(LineNumPos::Left, "Links"), (LineNumPos::Right, "Rechts"), (LineNumPos::Inner, "Innen"), (LineNumPos::Outer, "Außen")]));
                    widgets::row(ui, "Abstand", |ui| widgets::len(ui, &mut self.o.dist, 0.0..=300.0));
                    widgets::row(ui, "Intervall", |ui| widgets::int(ui, &mut self.every, 1..=99).changed());
                });
                widgets::group(ui, "Trenner", |ui| {
                    widgets::row(ui, "Text", |ui| widgets::text(ui, &mut self.o.sep, "z. B. ·"));
                    widgets::row(ui, "Alle … Zeilen", |ui| widgets::int(ui, &mut self.sep_every, 0..=99).changed());
                    widgets::hint(ui, "Der Trenner steht in Zeilen ohne Nummer; 0 = kein Trenner.");
                });
                widgets::group(ui, "Zählen", |ui| {
                    widgets::check(ui, &mut self.o.count_empty, "Leerzeilen");
                    widgets::check(ui, &mut self.o.count_frames, "Zeilen in Textrahmen");
                    widgets::check(ui, &mut self.o.restart_page, "Auf jeder Seite neu beginnen");
                    widgets::hint(ui, "Einzelne Absätze nimmt der Absatzdialog (Karte „Gliederung und Liste“) aus der Zählung heraus oder lässt sie neu beginnen.");
                });
            });
        });
        match r {
            Done::Ok => {
                let (on, every) = (self.on, self.every.clamp(1, 99) as u8);
                let mut o = self.o.clone();
                o.sep_every = self.sep_every.clamp(0, 99) as u8;
                if !o.dist.is_finite() {
                    o.dist = LineNumOpts::default().dist;
                }
                w.apply(sh.now, |d| {
                    d.set.line_numbers = on;
                    d.set.line_numbers_every = every;
                    d.set.line_num = o;
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Dialog „Sprache“ für Auswahl, Absatz oder gesamten Text.
pub struct LangDlg {
    cmd: Cmd,
    sel: usize,
}

impl LangDlg {
    /// Öffnet den Dialog; die Liste ist mit der Sprache der Auswahl vorbelegt.
    pub fn new(w: &Writer, cmd: Cmd) -> Self {
        let cur = w.fmt().ch.lang.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| w.d.set.lang.clone());
        LangDlg { cmd, sel: LANGS.iter().position(|(c, _)| *c == cur).unwrap_or(0) }
    }
}

impl Dialog for LangDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let (title, target) = match self.cmd {
            Cmd::LangSelection => ("Sprache für Auswahl", "Auswahl"),
            Cmd::LangPara => ("Sprache für Absatz", "Absatz"),
            _ => ("Sprache für gesamten Text", "gesamten Text"),
        };
        let items: Vec<String> = LANGS.iter().map(|(_, l)| l.to_string()).collect();
        let r = widgets::Dlg::new("w-lang", title).width(dw(ctx, 440.0)).show(ctx, |ui| {
            widgets::hint(ui, &format!("Die Sprache gilt für den {target}. Sie bestimmt Rechtschreibung und Silbentrennung."));
            widgets::list_box(ui, "lang-list", &items, &mut self.sel, 260.0);
            if LANGS[self.sel].0 == "zxx" {
                widgets::hint(ui, "Die Rechtschreibung wird hier nicht geprüft.");
            }
        });
        match r {
            Done::Ok => {
                let code = LANGS[self.sel].0.to_string();
                let set = CharProps { lang: Some(code.clone()), ..Default::default() };
                match self.cmd {
                    Cmd::LangSelection => w.set_char(&set, sh.now),
                    Cmd::LangPara => {
                        let pos = w.cur;
                        w.apply(sh.now, |d| {
                            let (a, b) = nav::para_bounds(d, pos);
                            edit::set_char(d, a, b, &set);
                        });
                    }
                    _ => {
                        let pos = w.cur;
                        w.apply(sh.now, |d| {
                            let (a, b) = (nav::story_start(d, pos.s), nav::story_end(d, pos.s));
                            edit::set_char(d, a, b, &set);
                            if code != "zxx" {
                                d.set.lang = code.clone();
                            }
                        });
                    }
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Sprachen der Ersetzungstabellen: (Sprachcode, Name); der erste Eintrag gilt für alle Sprachen.
const TABLE_LANGS: &[(&str, &str)] = &[("", "Alle Sprachen"), ("de", "Deutsch"), ("en", "Englisch"), ("fr", "Französisch"), ("es", "Spanisch"), ("it", "Italienisch"), ("nl", "Niederländisch"), ("pt", "Portugiesisch")];

/// Sprachkennung für die eingebaute Tabelle (leer = Deutsch und Englisch).
fn code_tag(code: &str) -> &str {
    code
}

/// Schalter der Karte „Optionen“: (Schlüssel, Beschriftung, Vorgabe).
const OPTS: &[(&str, &str, bool)] = &[
    ("url", "Internetadressen erkennen und als Link einfügen", true),
    ("bold", "*Fett* und _unterstrichen_ automatisch formatieren", true),
    ("ordinal", "Ordnungszahlen hochstellen (1st, 2nd …)", false),
    ("replace", "Ersetzungstabelle verwenden (Symbole wie (c) und ->, häufige Tippfehler)", true),
    ("dash", "Gedankenstriche ersetzen (-- zu –)", true),
    ("sentence", "Jeden Satz mit Großbuchstaben beginnen", true),
    ("two_caps", "ZWei GRoßbuchstaben am Wortanfang korrigieren", true),
    ("list", "Aufzählung automatisch bei „- “ und „1. “ am Zeilenanfang", false),
    ("rule", "Rahmenlinie bei „---“ und „___“ am Zeilenanfang", false),
];

/// Einstellungen der AutoKorrektur (liegen in `settings.extra["writer_autocorrect"]`).
struct Ac {
    /// Eigene Ersetzungen: (Kürzel, Ersatz, Sprachcode; leer = alle Sprachen).
    entries: Vec<(String, String, String)>,
    abbr: Vec<String>,
    caps: Vec<String>,
    opts: Vec<bool>,
    dbl: bool,
    sgl: bool,
    q: [String; 4],
}

impl Ac {
    fn load(sh: &Shared) -> Ac {
        let v = sh.settings.extra.get("writer_autocorrect").cloned().unwrap_or(Value::Null);
        let strs = |k: &str| v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
        let entries = v.get("entries").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|e| Some((e.get(0)?.as_str()?.to_string(), e.get(1)?.as_str()?.to_string(), e.get(2).and_then(|l| l.as_str()).unwrap_or("").to_string()))).collect()).unwrap_or_default();
        let opts = OPTS.iter().map(|(k, _, d)| v.get("opts").and_then(|o| o.get(*k)).and_then(|b| b.as_bool()).unwrap_or(*d)).collect();
        let q = |k: &str, d: &str| v.get("quotes").and_then(|o| o.get(k)).and_then(|s| s.as_str()).unwrap_or(d).to_string();
        let b = |k: &str| v.get("quotes").and_then(|o| o.get(k)).and_then(|s| s.as_bool()).unwrap_or(true);
        Ac { entries, abbr: strs("abbr"), caps: strs("caps"), opts, dbl: b("dbl"), sgl: b("sgl"), q: [q("do", "„"), q("dc", "“"), q("so", "‚"), q("sc", "‘")] }
    }

    fn save(&self, sh: &mut Shared) {
        let opts: serde_json::Map<String, Value> = OPTS.iter().zip(&self.opts).map(|((k, _, _), b)| (k.to_string(), json!(b))).collect();
        let entries: Vec<Value> = self.entries.iter().filter(|(k, _, _)| !k.is_empty()).map(|(k, v, l)| json!([k, v, l])).collect();
        let v = json!({ "entries": entries, "abbr": self.abbr, "caps": self.caps, "opts": opts, "quotes": { "dbl": self.dbl, "sgl": self.sgl, "do": self.q[0], "dc": self.q[1], "so": self.q[2], "sc": self.q[3] } });
        sh.settings.extra.insert("writer_autocorrect".into(), v);
        let _ = sh.settings.save(&*sh.platform);
    }
}

/// Eigene Ersetzungen der AutoKorrektur aus den Einstellungen (Kürzel, Ersatz), die für alle Sprachen gelten.
pub fn autocorrect_entries(sh: &Shared) -> Vec<(String, String)> {
    Ac::load(sh).entries.into_iter().filter(|(k, _, l)| !k.is_empty() && l.is_empty()).map(|(k, v, _)| (k, v)).collect()
}

/// Eigene Ersetzungen, die nur für eine Sprache gelten: (Sprachcode wie „fr“, Kürzel, Ersatz).
pub fn autocorrect_lang_entries(sh: &Shared) -> Vec<(String, String, String)> {
    Ac::load(sh).entries.into_iter().filter(|(k, _, l)| !k.is_empty() && !l.is_empty()).map(|(k, v, l)| (l, k, v)).collect()
}

/// Trägt ein Paar in die Ersetzungstabelle ein (`lang` leer = alle Sprachen; sonst Sprachcode oder BCP-47-Kennung).
/// Ein vorhandenes Kürzel wird überschrieben. Gespeichert wird sofort.
pub fn add_autocorrect(sh: &mut Shared, lang: &str, from: &str, to: &str) {
    let code = owndraw_core::ownwrite::lang::Lang::from_tag(lang).map(|l| l.code().to_string()).unwrap_or_default();
    let mut a = Ac::load(sh);
    let from = from.trim().to_string();
    if from.is_empty() {
        return;
    }
    match a.entries.iter_mut().find(|(k, _, l)| *k == from && *l == code) {
        Some(e) => e.1 = to.to_string(),
        None => a.entries.push((from, to.to_string(), code)),
    }
    a.save(sh);
}

/// Schalter der AutoKorrektur beim Tippen aus den Einstellungen.
pub fn autocorrect_opts(sh: &Shared) -> owndraw_core::ownwrite::lang::AcOpts {
    let a = Ac::load(sh);
    let on = |k: &str| OPTS.iter().position(|(n, _, _)| *n == k).and_then(|i| a.opts.get(i).copied()).unwrap_or(false);
    let ch = |s: &str, d: char| s.chars().next().unwrap_or(d);
    owndraw_core::ownwrite::lang::AcOpts {
        replace: on("replace"),
        dash: on("dash"),
        sentence: on("sentence"),
        two_caps: on("two_caps"),
        dbl: a.dbl,
        sgl: a.sgl,
        quotes: [ch(&a.q[0], '„'), ch(&a.q[1], '“'), ch(&a.q[2], '‚'), ch(&a.q[3], '‘')],
        abbr: a.abbr,
        keep_caps: a.caps,
        url: on("url"),
        bold: on("bold"),
        ordinal: on("ordinal"),
        list: on("list"),
        rule: on("rule"),
        lang: String::new(),
    }
}

/// Dialog „AutoKorrektur-Optionen“.
pub struct AutoCorrectDlg {
    ac: Ac,
    /// Sprache der angezeigten Ersetzungstabelle (Index in [`TABLE_LANGS`]).
    lang_sel: usize,
    tab: usize,
    sel: usize,
    sel_abbr: usize,
    sel_caps: usize,
    in_abbr: String,
    in_caps: String,
}

impl AutoCorrectDlg {
    /// Öffnet den Dialog mit den gespeicherten Einstellungen.
    pub fn new(sh: &Shared) -> Self {
        AutoCorrectDlg { ac: Ac::load(sh), lang_sel: 0, tab: 0, sel: 0, sel_abbr: 0, sel_caps: 0, in_abbr: String::new(), in_caps: String::new() }
    }
}

/// Liste von Wörtern mit Eingabefeld, „Hinzufügen“ und „Löschen“.
fn word_list(ui: &mut egui::Ui, id: &str, items: &mut Vec<String>, sel: &mut usize, input: &mut String) {
    widgets::list_box(ui, id, items, sel, 120.0);
    widgets::text(ui, input, "Neuer Eintrag");
    ui.horizontal(|ui| {
        if style::outline_btn(ui, "Hinzufügen", 30.0).clicked() && !input.trim().is_empty() {
            items.push(input.trim().to_string());
            *sel = items.len() - 1;
            input.clear();
        }
        if style::outline_btn(ui, "Löschen", 30.0).clicked() && *sel < items.len() {
            items.remove(*sel);
            *sel = sel.saturating_sub(1);
        }
    });
}

impl Dialog for AutoCorrectDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-autocorrect", "AutoKorrektur-Optionen").width(dw(ctx, 600.0)).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Ersetzen", "Ausnahmen", "Optionen", "Anführungszeichen"]);
            let ac = &mut self.ac;
            match self.tab {
                0 => {
                    let langs: Vec<(usize, &str)> = TABLE_LANGS.iter().enumerate().map(|(i, (_, n))| (i, *n)).collect();
                    if widgets::row(ui, "Tabelle für", |ui| widgets::combo(ui, "ac-lang", &mut self.lang_sel, &langs)) {
                        self.sel = 0;
                    }
                    let code = TABLE_LANGS.get(self.lang_sel).map_or("", |l| l.0);
                    widgets::group(ui, "Eigene Ersetzungen", |ui| {
                        // Einträge dieser Sprache (Index in ac.entries)
                        let idx: Vec<usize> = ac.entries.iter().enumerate().filter(|(_, e)| e.2 == code).map(|(i, _)| i).collect();
                        let items: Vec<String> = idx.iter().map(|&i| format!("{}  →  {}", ac.entries[i].0, ac.entries[i].1)).collect();
                        if self.sel >= items.len() {
                            self.sel = items.len().saturating_sub(1);
                        }
                        widgets::list_box(ui, "ac-list", &items, &mut self.sel, 130.0);
                        if let Some(&i) = idx.get(self.sel) {
                            let e = &mut ac.entries[i];
                            widgets::row(ui, "Kürzel", |ui| widgets::text(ui, &mut e.0, "z. B. mfg").changed());
                            widgets::row(ui, "Ersetzung", |ui| widgets::text(ui, &mut e.1, "z. B. Mit freundlichen Grüßen").changed());
                        }
                        ui.horizontal(|ui| {
                            if style::outline_btn(ui, "Neu", 30.0).clicked() {
                                ac.entries.push((String::new(), String::new(), code.to_string()));
                                self.sel = items.len();
                            }
                            if style::outline_btn(ui, "Löschen", 30.0).clicked() {
                                if let Some(&i) = idx.get(self.sel) {
                                    ac.entries.remove(i);
                                    self.sel = self.sel.saturating_sub(1);
                                }
                            }
                        });
                        widgets::hint(ui, "Eigene Einträge für „Alle Sprachen“ gelten überall, die für eine Sprache nur im Text dieser Sprache. Sie werden gespeichert.");
                    });
                    let built: Vec<String> = owndraw_core::ownwrite::lang::typo_table(code_tag(code)).iter().map(|(k, v)| format!("{k}  →  {v}")).collect();
                    widgets::group(ui, &format!("Eingebaute Tippfehler ({})", built.len()), |ui| {
                        let mut none = usize::MAX;
                        widgets::list_box(ui, "ac-built", &built, &mut none, 110.0);
                        widgets::hint(ui, "Die eingebaute Tabelle gilt immer, wenn „Ersetzungstabelle verwenden“ an ist. Dazu kommen Symbole wie (c) und ->.");
                    });
                }
                1 => {
                    widgets::group(ui, "Abkürzungen (danach beginnt kein neuer Satz)", |ui| word_list(ui, "ac-abbr", &mut ac.abbr, &mut self.sel_abbr, &mut self.in_abbr));
                    widgets::group(ui, "Wörter mit zwei Großbuchstaben (nicht korrigieren)", |ui| word_list(ui, "ac-caps", &mut ac.caps, &mut self.sel_caps, &mut self.in_caps));
                }
                2 => {
                    widgets::group(ui, "Beim Tippen", |ui| {
                        for ((_, label, _), v) in OPTS.iter().zip(ac.opts.iter_mut()) {
                            widgets::check(ui, v, label);
                        }
                        widgets::hint(ui, "Die Schalter werden gespeichert und gelten sofort beim Tippen und bei „AutoKorrektur anwenden“ (Menü Extras ▸ AutoKorrektur). „AutoKorrektur während der Eingabe“ schaltet alles zusammen aus.");
                    });
                }
                _ => {
                    let pairs: [(&str, [&str; 2]); 5] = [("„ “", ["„", "“"]), ("“ ”", ["“", "”"]), ("» «", ["»", "«"]), ("« »", ["«", "»"]), ("‹ ›", ["‹", "›"])];
                    widgets::group(ui, "Doppelte Anführungszeichen", |ui| {
                        widgets::check(ui, &mut ac.dbl, "Ersetzen");
                        ui.horizontal_wrapped(|ui| {
                            for (l, p) in pairs {
                                if style::chip(ui, l, ac.q[0] == p[0] && ac.q[1] == p[1], 30.0).clicked() {
                                    ac.q[0] = p[0].into();
                                    ac.q[1] = p[1].into();
                                }
                            }
                        });
                        widgets::row(ui, "Anfang", |ui| widgets::text(ui, &mut ac.q[0], "„").changed());
                        widgets::row(ui, "Ende", |ui| widgets::text(ui, &mut ac.q[1], "“").changed());
                    });
                    widgets::group(ui, "Einfache Anführungszeichen", |ui| {
                        widgets::check(ui, &mut ac.sgl, "Ersetzen");
                        ui.horizontal_wrapped(|ui| {
                            for (l, p) in [("‚ ‘", ["‚", "‘"]), ("‘ ’", ["‘", "’"]), ("› ‹", ["›", "‹"])] {
                                if style::chip(ui, l, ac.q[2] == p[0] && ac.q[3] == p[1], 30.0).clicked() {
                                    ac.q[2] = p[0].into();
                                    ac.q[3] = p[1].into();
                                }
                            }
                        });
                        widgets::row(ui, "Anfang", |ui| widgets::text(ui, &mut ac.q[2], "‚").changed());
                        widgets::row(ui, "Ende", |ui| widgets::text(ui, &mut ac.q[3], "‘").changed());
                    });
                    ui.label(egui::RichText::new("Die gewählten Anführungszeichen setzt OwnWrite beim Tippen und bei „AutoKorrektur anwenden“.").size(fs::SMALL).color(c(pal().dim)));
                }
            }
        });
        match r {
            Done::Ok => {
                self.ac.save(sh);
                w.ac_user = None;
                w.ac = autocorrect_opts(sh);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}
