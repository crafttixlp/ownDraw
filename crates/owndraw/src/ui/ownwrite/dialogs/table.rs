//! Dialoge: Tabelle einfügen, Zeilen/Spalten, Größe, Zellen teilen, AutoFormat, Umwandeln, Formel, Sortieren, Beschriftung, Tabelleneigenschaften.
//!
//! Jeder Dialog hält eine Kopie der Werte vom Öffnen und schreibt erst bei „OK“ – als ein Rückgängig-Schritt – ins Dokument.

#![allow(clippy::too_many_arguments)]

use super::super::widgets::{self as wd, Done};
use super::super::{narrow, Cmd, Dialog, Writer};
use crate::app::Shared;
use crate::style::{self, c, pal, sp};
use egui::{pos2, vec2, Rect, Ui, Vec2};
use owndraw_core::ownwrite::style::{CellFmt, TableStyle};
use owndraw_core::ownwrite::numfmt::{self, NumCat, NumFmt};
use owndraw_core::ownwrite::lang::collate::{self, Collation};
use owndraw_core::ownwrite::table::{self, BorderSet, CellPos, MergeErr, Shift, SortKind, SplitHead, TableOpts};
use owndraw_core::ownwrite::{edit, frames, nav, Align, Attr, Block, Border, Borders, Break, Field, Inline, Pos, RowHeight, TableAlign, TableProps, TextDir, VAlign};
use std::cmp::Ordering;

// ------------------------------------------------------------------------------------------------ Öffnen

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    match c {
        Cmd::Table => Some(Box::new(InsertTable::new(w))),
        Cmd::RowsDialog | Cmd::ColsDialog => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(InsertCount::new(ctx, c == Cmd::ColsDialog)))
        }
        Cmd::RowHeight => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(RowHeightDlg::new(w, ctx)))
        }
        Cmd::ColWidth => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(ColWidthDlg::new(w, ctx)))
        }
        Cmd::SplitCells => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(SplitDlg::new(w, ctx)))
        }
        Cmd::AutoFormat => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(AutoFormatDlg::new(w, ctx)))
        }
        Cmd::TextToTable => match TextToTable::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Markiere zuerst Absätze (ohne Tabelle), die in eine Tabelle umgewandelt werden sollen.");
                None
            }
        },
        Cmd::TableToText => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(TableToText { s: ctx.0, b: ctx.1, sep: Sep::Tab, other: String::new() }))
        }
        Cmd::TableFormula => match FormulaDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Setze die Schreibmarke zuerst in eine Tabellenzelle.");
                None
            }
        },
        Cmd::Sort => match SortDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Setze die Schreibmarke in eine Tabelle oder markiere mehrere Absätze.");
                None
            }
        },
        Cmd::TableCaption => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(CaptionDlg { s: ctx.0, b: ctx.1, text: String::new(), cat: "Tabelle".into(), above: true }))
        }
        Cmd::TableProps => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(PropsDlg::new(w, ctx, 0)))
        }
        Cmd::DelCells => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(DelCellsDlg { ctx, shift: Shift::Left }))
        }
        Cmd::SplitTable => {
            let ctx = need_table(w, sh)?;
            let t = w.d.table(ctx.0, ctx.1)?;
            if ctx.2 == 0 || ctx.2 >= t.nrows() {
                sh.toast("Setze die Schreibmarke in eine spätere Zeile: Die Tabelle wird über dieser Zeile aufgetrennt.");
                return None;
            }
            let head = if t.p.header_rows > 0 { SplitHead::Copy } else { SplitHead::None };
            Some(Box::new(SplitTableDlg { cp: CellPos { story: ctx.0, b: ctx.1, r: ctx.2, c: ctx.3 }, head, has_head: t.p.header_rows > 0 }))
        }
        Cmd::MergeTables => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(MergeTablesDlg { story: ctx.0, b: ctx.1, next: true }))
        }
        Cmd::NumFormat => {
            let ctx = need_table(w, sh)?;
            Some(Box::new(NumFormatDlg::new(w, ctx)))
        }
        _ => None,
    }
}

/// Tabelle und Zellbereich für Tabellenbefehle, sonst Hinweis.
fn need_table(w: &Writer, sh: &mut Shared) -> Option<(u32, usize, usize, usize, usize, usize)> {
    let r = w.table_ctx();
    if r.is_none() {
        sh.toast("Setze die Schreibmarke zuerst in eine Tabelle.");
    }
    r
}

// ------------------------------------------------------------------------------------------------ Hilfen

/// Dialogbreite: am Handy volle Breite, sonst `base`.
fn dw(ctx: &egui::Context, base: f32) -> f32 {
    if narrow(ctx) {
        10_000.0
    } else {
        base
    }
}

/// Zeile mit Beschriftung und Ganzzahlfeld.
fn int_row(ui: &mut Ui, label: &str, v: &mut i32, range: std::ops::RangeInclusive<i32>) -> bool {
    wd::row(ui, label, |ui| wd::int(ui, v, range).changed())
}

/// Spaltenname wie in Tabellenkalkulationen: A, B, …, Z, AA, …
fn col_name(mut c: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.iter().rev().collect()
}

/// Namen aller Tabellen der Datei.
fn table_names(w: &Writer) -> Vec<String> {
    let mut v = Vec::new();
    for st in w.d.stories.values() {
        for blk in &st.blocks {
            if let Block::Table(t) = blk {
                v.push(t.p.name.clone());
            }
        }
    }
    v
}

/// Text einer Zelle.
fn cell_txt(d: &owndraw_core::ownwrite::Doc, s: u32, b: usize, r: usize, c: usize) -> String {
    table::cell_text(d, &CellPos { story: s, b, r, c })
}

/// Trenner für Text ↔ Tabelle.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sep {
    Tab,
    Semi,
    Para,
    Other,
}

impl Sep {
    /// Zeichen; `Para` ist ein Zeichen, das im Text nie vorkommt (jeder Absatz = eine Zelle).
    fn ch(self, other: &str) -> Option<char> {
        match self {
            Sep::Tab => Some('\t'),
            Sep::Semi => Some(';'),
            Sep::Para => Some('\u{1}'),
            Sep::Other => other.chars().next(),
        }
    }
}

/// Auswahl des Trenners (Tabulator, Semikolon, Absatz, anderes) mit Eingabefeld.
fn sep_pick(ui: &mut Ui, sep: &mut Sep, other: &mut String, para: bool) {
    ui.horizontal_wrapped(|ui| {
        wd::radio(ui, sep, Sep::Tab, "Tabulator");
        wd::radio(ui, sep, Sep::Semi, "Semikolon");
        if para {
            wd::radio(ui, sep, Sep::Para, "Absatz");
        }
        wd::radio(ui, sep, Sep::Other, "Anderes:");
        if *sep == Sep::Other {
            ui.add_sized([60.0, 28.0], egui::TextEdit::singleline(other).char_limit(1));
        }
    });
}

/// Überlagert `f` mit den gesetzten Feldern von `o` (wie die Vorlagen beim Anwenden).
fn overlay(f: &mut CellFmt, o: &CellFmt) {
    if o.bg != 0 {
        f.bg = o.bg;
    }
    if o.color != 0 {
        f.color = o.color;
    }
    f.bold |= o.bold;
    f.italic |= o.italic;
    if o.align.is_some() {
        f.align = o.align;
    }
    for (a, b) in [(&mut f.t, &o.t), (&mut f.b, &o.b), (&mut f.l, &o.l), (&mut f.r, &o.r)] {
        if b.is_some() {
            *a = *b;
        }
    }
}

/// Format der Zelle `(r, c)` einer `nr × nc`-Tabelle in der Vorlage `ts` (Überschriftzeilen `hr`).
fn style_cell(ts: &TableStyle, r: usize, cc: usize, nr: usize, nc: usize, hr: usize) -> CellFmt {
    let mut f = ts.body.clone();
    if r < hr {
        overlay(&mut f, &ts.head);
        return f;
    }
    if let Some(x) = &ts.even {
        if (r - hr) % 2 == 1 {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.first_col {
        if cc == 0 {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.last_col {
        if cc + 1 == nc {
            overlay(&mut f, x);
        }
    }
    if let Some(x) = &ts.foot {
        if r + 1 == nr && nr - hr >= 2 {
            overlay(&mut f, x);
        }
    }
    f
}

/// Malt eine kleine Beispieltabelle (5 × 4) in einer Vorlage (`None` = schlichtes Gitter) in eine Vorschaufläche.
fn style_preview(ui: &mut Ui, ts: Option<&TableStyle>, size: Vec2, header: bool) {
    let p = pal();
    let (rect, pt) = wd::preview(ui, size);
    let (nr, nc) = (5usize, 4usize);
    let area = rect.shrink(10.0);
    let (cw, ch) = (area.width() / nc as f32, (area.height() / nr as f32).min(26.0));
    let top = area.center().y - ch * nr as f32 / 2.0;
    let hr = usize::from(header);
    let font = egui::FontId::proportional(10.0);
    for r in 0..nr {
        for k in 0..nc {
            let cell = Rect::from_min_size(pos2(area.left() + k as f32 * cw, top + r as f32 * ch), vec2(cw, ch));
            let f = ts.map(|t| style_cell(t, r, k, nr, nc, hr)).unwrap_or_default();
            if f.bg != 0 {
                pt.rect_filled(cell, 0.0, c(f.bg | 0xFF00_0000));
            }
            let line = |b: Option<Border>| b.filter(Border::visible).map(|b| egui::Stroke::new((b.w * 1.4).clamp(1.0, 3.0), c(b.color | 0xFF00_0000))).unwrap_or_else(|| egui::Stroke::new(1.0, c(p.line)));
            pt.line_segment([cell.left_top(), cell.right_top()], line(f.t));
            pt.line_segment([cell.left_bottom(), cell.right_bottom()], line(f.b));
            pt.line_segment([cell.left_top(), cell.left_bottom()], line(f.l));
            pt.line_segment([cell.right_top(), cell.right_bottom()], line(f.r));
            let txt = if r < hr {
                ["Name", "Q1", "Q2", "Q3"][k]
            } else if k == 0 {
                "Zeile"
            } else {
                "12,5"
            };
            let col = if f.color != 0 { c(f.color | 0xFF00_0000) } else { c(p.text) };
            let (x, al) = match f.align {
                Some(Align::Center) => (cell.center().x, egui::Align2::CENTER_CENTER),
                Some(Align::Right) => (cell.right() - 4.0, egui::Align2::RIGHT_CENTER),
                _ => (cell.left() + 4.0, egui::Align2::LEFT_CENTER),
            };
            pt.text(pos2(x, cell.center().y), al, txt, font.clone(), col);
            if f.bold {
                pt.text(pos2(x + 0.5, cell.center().y), al, txt, font.clone(), col);
            }
            if f.italic {
                pt.line_segment([pos2(cell.left() + 4.0, cell.bottom() - 4.0), pos2(cell.left() + 4.0 + cw * 0.35, cell.bottom() - 4.0)], egui::Stroke::new(0.7, col));
            }
        }
    }
}

/// Liste der Vorlagen mit Vorschau daneben (am Handy darunter). `sel` 0 = „Ohne“, wenn `none` gesetzt ist.
fn style_picker(ui: &mut Ui, id: &str, labels: &[String], sty: &[TableStyle], sel: &mut usize, none: bool, header: bool) {
    let off = usize::from(none);
    let prev = |ui: &mut Ui, sel: usize, size: Vec2| {
        let ts = if sel >= off { sty.get(sel - off) } else { None };
        style_preview(ui, ts, size, header);
    };
    if ui.available_width() < 440.0 {
        wd::list_box(ui, id, labels, sel, 130.0);
        prev(ui, *sel, vec2(ui.available_width(), 150.0));
    } else {
        ui.horizontal_top(|ui| {
            let total = ui.available_width();
            ui.allocate_ui(vec2(190.0, 180.0), |ui| {
                wd::list_box(ui, id, labels, sel, 180.0);
            });
            prev(ui, *sel, vec2((total - 190.0 - sp::M).max(120.0), 186.0));
        });
    }
}

/// Namen aller AutoFormat-Vorlagen des Dokuments.
fn styles_of(w: &Writer) -> Vec<TableStyle> {
    w.d.styles.table.clone()
}

// ------------------------------------------------------------------------------------------------ Tabelle einfügen

/// „Tabelle einfügen“: Größe, Überschrift, Optionen, AutoFormat-Vorlage.
struct InsertTable {
    name: String,
    cols: i32,
    rows: i32,
    header: bool,
    repeat: bool,
    hrows: i32,
    keep: bool,
    borders: bool,
    sty: Vec<TableStyle>,
    labels: Vec<String>,
    sel: usize,
    width: f32,
    taken: Vec<String>,
}

impl InsertTable {
    fn new(w: &mut Writer) -> Self {
        let sty = styles_of(w);
        let mut labels = vec!["Ohne Vorlage".to_string()];
        labels.extend(sty.iter().map(|s| s.name.clone()));
        let width = w.text_width();
        InsertTable { name: String::new(), cols: 3, rows: 3, header: true, repeat: true, hrows: 1, keep: false, borders: true, sty, labels, sel: 0, width, taken: table_names(w) }
    }
}

impl Dialog for InsertTable {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let dup = !self.name.trim().is_empty() && self.taken.iter().any(|n| *n == self.name.trim());
        let r = wd::Dlg::new("w-tbl-insert", "Tabelle einfügen").width(dw(ctx, 600.0)).ok("Einfügen").ok_enabled(!dup).show(ctx, |ui| {
            wd::group(ui, "Größe", |ui| {
                wd::row(ui, "Name", |ui| {
                    wd::text(ui, &mut self.name, "automatisch");
                });
                if dup {
                    ui.label(egui::RichText::new("Diesen Namen gibt es schon.").size(crate::style::fs::SMALL).color(c(pal().danger_text)));
                }
                int_row(ui, "Spalten", &mut self.cols, 1..=100);
                int_row(ui, "Zeilen", &mut self.rows, 1..=1000);
            });
            wd::group(ui, "Überschrift", |ui| {
                wd::check(ui, &mut self.header, "Erste Zeile ist eine Überschrift");
                ui.add_enabled_ui(self.header, |ui| {
                    wd::check(ui, &mut self.repeat, "Überschrift auf jeder Seite wiederholen");
                    ui.add_enabled_ui(self.repeat, |ui| {
                        let max = self.rows.max(1);
                        int_row(ui, "Anzahl Zeilen", &mut self.hrows, 1..=max);
                    });
                });
            });
            wd::group(ui, "Optionen", |ui| {
                wd::check(ui, &mut self.keep, "Tabelle nicht über Seiten trennen");
                wd::check(ui, &mut self.borders, "Umrandung");
            });
            wd::group(ui, "Vorlage (AutoFormat)", |ui| {
                style_picker(ui, "w-tbl-ins-sty", &self.labels, &self.sty, &mut self.sel, true, self.header);
            });
        });
        match r {
            Done::Ok => {
                let opts = TableOpts { header: self.header, style: if self.sel == 0 { String::new() } else { self.labels[self.sel].clone() }, width: self.width, borders: self.borders };
                let (rows, cols) = (self.rows.max(1) as usize, self.cols.max(1) as usize);
                let hr = if self.header && self.repeat { self.hrows.clamp(1, self.rows.max(1)) as u8 } else { 0 };
                let (name, keep, pos) = (self.name.trim().to_string(), self.keep, w.cur);
                let p = w.apply(sh.now, |d| {
                    let p = table::insert_table(d, pos, rows, cols, &opts);
                    if let Some(cr) = nav::cell_of(d, p.s) {
                        if let Some(t) = d.table_mut(cr.story, cr.b) {
                            if !name.is_empty() {
                                t.p.name = name;
                            }
                            t.p.header_rows = hr;
                            t.p.split = !keep;
                        }
                    }
                    p
                });
                w.goto(p);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Zeilen / Spalten einfügen

/// „Zeilen einfügen“ / „Spalten einfügen“: Anzahl und Lage.
struct InsertCount {
    ctx: (u32, usize, usize, usize, usize, usize),
    cols: bool,
    n: i32,
    after: bool,
}

impl InsertCount {
    fn new(ctx: (u32, usize, usize, usize, usize, usize), cols: bool) -> Self {
        let n = if cols { ctx.5 - ctx.3 + 1 } else { ctx.4 - ctx.2 + 1 } as i32;
        InsertCount { ctx, cols, n: n.max(1), after: true }
    }
}

impl Dialog for InsertCount {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let (id, title, what) = if self.cols { ("w-tbl-cols", "Spalten einfügen", "Spalten") } else { ("w-tbl-rows", "Zeilen einfügen", "Zeilen") };
        let r = wd::Dlg::new(id, title).width(dw(ctx, 420.0)).ok("Einfügen").show(ctx, |ui| {
            wd::group(ui, "Anzahl", |ui| {
                int_row(ui, what, &mut self.n, 1..=if self.cols { 100 } else { 1000 });
            });
            wd::group(ui, "Position", |ui| {
                let (a, b) = if self.cols { ("Vor der Auswahl", "Nach der Auswahl") } else { ("Über der Auswahl", "Unter der Auswahl") };
                wd::radio(ui, &mut self.after, false, a);
                wd::radio(ui, &mut self.after, true, b);
            });
        });
        match r {
            Done::Ok => {
                let (s, b, r0, c0, r1, c1) = self.ctx;
                let cp = if self.after { CellPos { story: s, b, r: r1, c: c1 } } else { CellPos { story: s, b, r: r0, c: c0 } };
                let (n, after, cols) = (self.n.max(1) as usize, self.after, self.cols);
                w.apply(sh.now, |d| if cols { table::insert_cols(d, &cp, n, after) } else { table::insert_rows(d, &cp, n, after) });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Zeilenhöhe / Spaltenbreite

/// „Zeilenhöhe“: fest oder dynamisch (mindestens) oder nach Inhalt.
struct RowHeightDlg {
    ctx: (u32, usize, usize, usize, usize, usize),
    auto: bool,
    dynamic: bool,
    h: f32,
    /// Zeile darf nicht über einen Seitenumbruch geteilt werden.
    keep: bool,
}

impl RowHeightDlg {
    fn new(w: &Writer, ctx: (u32, usize, usize, usize, usize, usize)) -> Self {
        let row = w.d.table(ctx.0, ctx.1).and_then(|t| t.rows.get(ctx.2));
        let h = row.map(|r| r.h).unwrap_or_default();
        let keep = row.is_some_and(|r| r.no_split);
        match h {
            RowHeight::Auto => RowHeightDlg { ctx, auto: true, dynamic: true, h: 20.0, keep },
            RowHeight::AtLeast(h) => RowHeightDlg { ctx, auto: false, dynamic: true, h, keep },
            RowHeight::Fixed(h) => RowHeightDlg { ctx, auto: false, dynamic: false, h, keep },
        }
    }
}

impl Dialog for RowHeightDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let (r0, r1) = (self.ctx.2, self.ctx.4);
        let r = wd::Dlg::new("w-tbl-rowh", "Zeilenhöhe").width(dw(ctx, 440.0)).show(ctx, |ui| {
            wd::group(ui, if r1 > r0 { "Markierte Zeilen" } else { "Zeile" }, |ui| {
                wd::row(ui, "Höhe", |ui| {
                    wd::seg(ui, &mut self.auto, &[(true, "Nach Inhalt"), (false, "Feste Höhe")]);
                });
                ui.add_enabled_ui(!self.auto, |ui| {
                    wd::row(ui, "Höhe", |ui| wd::len(ui, &mut self.h, 4.0..=1000.0));
                    wd::check(ui, &mut self.dynamic, "Dynamisch an den Inhalt anpassen");
                });
                wd::hint(ui, "Dynamisch: Die Zeile ist mindestens so hoch und wächst mit dem Text. Sonst bleibt sie genau so hoch.");
            });
            wd::group(ui, "Seitenumbruch", |ui| {
                wd::check(ui, &mut self.keep, "Zeile darf nicht über Seiten umbrechen");
                wd::hint(ui, "Die Zeile rückt komplett auf die nächste Seite, wenn sie nicht mehr auf die aktuelle passt.");
            });
        });
        match r {
            Done::Ok => {
                let (s, b, ..) = self.ctx;
                let h = if self.auto { RowHeight::Auto } else if self.dynamic { RowHeight::AtLeast(self.h) } else { RowHeight::Fixed(self.h) };
                let keep = self.keep;
                w.apply(sh.now, |d| {
                    for r in r0..=r1 {
                        table::set_row_height(d, s, b, r, h);
                    }
                    table::set_rows_no_split(d, s, b, r0, r1, keep);
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Spaltenbreite“: Spalte wählen, Breite setzen.
struct ColWidthDlg {
    ctx: (u32, usize, usize, usize, usize, usize),
    cols: Vec<f32>,
    col: i32,
    w: f32,
}

impl ColWidthDlg {
    fn new(w: &Writer, ctx: (u32, usize, usize, usize, usize, usize)) -> Self {
        let cols = w.d.table(ctx.0, ctx.1).map(|t| t.cols.clone()).unwrap_or_default();
        let wd = cols.get(ctx.3).copied().unwrap_or(100.0);
        ColWidthDlg { ctx, cols, col: ctx.3 as i32 + 1, w: wd }
    }
}

impl Dialog for ColWidthDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let n = self.cols.len().max(1) as i32;
        let r = wd::Dlg::new("w-tbl-colw", "Spaltenbreite").width(dw(ctx, 440.0)).show(ctx, |ui| {
            wd::group(ui, "Spalte", |ui| {
                if int_row(ui, "Spalte", &mut self.col, 1..=n) {
                    self.w = self.cols.get(self.col as usize - 1).copied().unwrap_or(self.w);
                }
                wd::row(ui, "Breite", |ui| wd::len(ui, &mut self.w, 14.0..=2000.0));
                let total: f32 = self.cols.iter().sum();
                wd::hint(ui, &format!("Gesamtbreite der Tabelle: {}. Der Unterschied geht zu Lasten der Nachbarspalte.", wd::fmt_len(total, wd::unit(ui.ctx()))));
            });
        });
        match r {
            Done::Ok => {
                let (s, b, ..) = self.ctx;
                let (c, width) = (self.col as usize - 1, self.w);
                w.apply(sh.now, |d| table::set_col_width(d, s, b, c, width));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Zellen teilen

/// „Zellen teilen“: Anzahl und Richtung.
struct SplitDlg {
    cp: CellPos,
    merged: bool,
    n: i32,
    horiz: bool,
    /// Teile gleich breit; sonst Anteile in `weights`.
    even: bool,
    weights: Vec<f32>,
}

impl SplitDlg {
    fn new(w: &Writer, ctx: (u32, usize, usize, usize, usize, usize)) -> Self {
        let merged = w.d.table(ctx.0, ctx.1).is_some_and(|t| t.cell(ctx.2, ctx.3).is_some_and(|x| x.cs > 1 || x.rs > 1));
        SplitDlg { cp: CellPos { story: ctx.0, b: ctx.1, r: ctx.2, c: ctx.3 }, merged, n: 2, horiz: true, even: true, weights: vec![1.0; 2] }
    }
}

impl Dialog for SplitDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-split", "Zellen teilen").width(dw(ctx, 460.0)).ok(if self.merged { "Auflösen" } else { "Teilen" }).show(ctx, |ui| {
            if self.merged {
                wd::hint(ui, "Diese Zelle ist verbunden. Beim Teilen wird sie wieder in die ursprünglichen Zellen aufgelöst.");
                return;
            }
            wd::group(ui, "Teilen in", |ui| {
                int_row(ui, "Zellen", &mut self.n, 2..=100);
                wd::row(ui, "Richtung", |ui| {
                    wd::seg(ui, &mut self.horiz, &[(true, "Waagerecht (nebeneinander)"), (false, "Senkrecht (untereinander)")]);
                });
                ui.add_enabled_ui(self.horiz, |ui| wd::check(ui, &mut self.even, "Gleichmäßig teilen"));
                if self.horiz && !self.even {
                    self.weights.resize(self.n.clamp(2, 100) as usize, 1.0);
                    for (i, x) in self.weights.iter_mut().enumerate() {
                        wd::row(ui, &format!("Anteil {}", i + 1), |ui| wd::num(ui, x, 0.1..=100.0, 0.1, 1, ""));
                    }
                    wd::hint(ui, "Die Breiten der neuen Zellen verhalten sich wie diese Anteile.");
                }
            });
        });
        match r {
            Done::Ok => {
                let (cp, n, h) = (self.cp, self.n.max(2) as usize, self.horiz);
                let weights = if h && !self.even && !self.merged { Some(self.weights.clone()) } else { None };
                let ok = w.apply(sh.now, |d| match &weights {
                    Some(ws) => table::split_cell_weighted(d, &cp, ws),
                    None => table::split_cell(d, &cp, n, h),
                });
                if !ok {
                    sh.toast("Die Zelle konnte nicht geteilt werden.");
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ AutoFormat

/// Wendet eine AutoFormat-Vorlage an; abgeschaltete Teile (`[Zahlen, Umrandung, Schrift, Muster, Ausrichtung]`) bleiben unberührt.
fn apply_auto(d: &mut owndraw_core::ownwrite::Doc, s: u32, b: usize, ts: &TableStyle, flags: [bool; 5]) {
    let name = ts.name.clone();
    if flags.iter().all(|x| *x) {
        table::apply_style(d, s, b, &name);
        return;
    }
    let mut m = ts.clone();
    let mut fm: Vec<&mut CellFmt> = vec![&mut m.body, &mut m.head];
    if let Some(x) = m.foot.as_mut() {
        fm.push(x);
    }
    if let Some(x) = m.first_col.as_mut() {
        fm.push(x);
    }
    if let Some(x) = m.last_col.as_mut() {
        fm.push(x);
    }
    if let Some(x) = m.even.as_mut() {
        fm.push(x);
    }
    for f in fm {
        if !flags[0] {
            f.num = None;
        }
        if !flags[1] {
            f.t = None;
            f.b = None;
            f.l = None;
            f.r = None;
        }
        if !flags[2] {
            f.bold = false;
            f.italic = false;
            f.color = 0;
        }
        if !flags[3] {
            f.bg = 0;
        }
        if !flags[4] {
            f.align = None;
        }
    }
    let tmp = "\u{1}owd-tmp";
    m.name = tmp.into();
    d.styles.table.push(m);
    table::apply_style(d, s, b, tmp);
    d.styles.table.retain(|x| x.name != tmp);
    if let Some(t) = d.table_mut(s, b) {
        t.p.style = name;
    }
}

/// „AutoFormat-Vorlagen“: Liste, große Vorschau, Schalter für die Teile.
struct AutoFormatDlg {
    ctx: (u32, usize, usize, usize, usize, usize),
    sty: Vec<TableStyle>,
    labels: Vec<String>,
    sel: usize,
    start: usize,
    flags: [bool; 5],
    header: bool,
}

impl AutoFormatDlg {
    fn new(w: &Writer, ctx: (u32, usize, usize, usize, usize, usize)) -> Self {
        let sty = styles_of(w);
        let labels: Vec<String> = sty.iter().map(|s| s.name.clone()).collect();
        let t = w.d.table(ctx.0, ctx.1);
        let cur = t.map(|t| t.p.style.clone()).unwrap_or_default();
        let sel = labels.iter().position(|n| *n == cur).unwrap_or(0);
        AutoFormatDlg { ctx, sty, labels, sel, start: sel, flags: [true; 5], header: t.is_none_or(|t| t.p.header_rows > 0) }
    }
}

impl Dialog for AutoFormatDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-auto", "AutoFormat-Vorlagen").width(dw(ctx, 620.0)).extra(&["Zurücksetzen"]).ok_enabled(!self.sty.is_empty()).show(ctx, |ui| {
            wd::group(ui, "Vorlage", |ui| {
                style_picker(ui, "w-tbl-auto-list", &self.labels, &self.sty, &mut self.sel, false, self.header);
            });
            wd::group(ui, "Was soll übernommen werden?", |ui| {
                wd::check(ui, &mut self.flags[0], "Zahlenformat");
                wd::hint(ui, "Zellen mit Zahlen bekommen das Zahlenformat der Vorlage (zum Beispiel Währung bei „Finanzen“).");
                wd::check(ui, &mut self.flags[1], "Umrandung");
                wd::check(ui, &mut self.flags[2], "Schrift (fett, kursiv, Farbe)");
                wd::check(ui, &mut self.flags[3], "Muster (Hintergrundfarben)");
                wd::check(ui, &mut self.flags[4], "Ausrichtung");
            });
        });
        match r {
            Done::Ok => {
                if let Some(ts) = self.sty.get(self.sel).cloned() {
                    let (s, b, ..) = self.ctx;
                    let flags = self.flags;
                    w.apply(sh.now, |d| apply_auto(d, s, b, &ts, flags));
                }
                false
            }
            Done::Extra(_) => {
                self.sel = self.start;
                self.flags = [true; 5];
                true
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Text ↔ Tabelle

/// Zerlegt Absätze in Zellen; liefert (Zeilen, Spalten).
fn count_cells(paras: &[String], sep: Option<char>) -> (usize, usize) {
    let Some(sep) = sep else { return (paras.len(), 1) };
    (paras.len(), paras.iter().map(|p| p.chars().filter(|c| *c == sep).count() + 1).max().unwrap_or(1))
}

/// „Text in Tabelle“: markierte Absätze werden zur Tabelle.
struct TextToTable {
    a: Pos,
    b: Pos,
    paras: Vec<String>,
    sep: Sep,
    other: String,
    equal: bool,
    header: bool,
    borders: bool,
    sty: Vec<TableStyle>,
    labels: Vec<String>,
    sel: usize,
    width: f32,
}

impl TextToTable {
    fn new(w: &mut Writer) -> Option<Self> {
        if !w.has_text_sel() {
            return None;
        }
        let (a, b) = w.sel();
        if a.s != b.s {
            return None;
        }
        let st = w.d.story(a.s);
        let mut paras = Vec::new();
        for i in a.b..=b.b {
            paras.push(st.para(i)?.text());
        }
        let sep = if paras.iter().any(|p| p.contains('\t')) {
            Sep::Tab
        } else if paras.iter().any(|p| p.contains(';')) {
            Sep::Semi
        } else {
            Sep::Para
        };
        let sty = styles_of(w);
        let mut labels = vec!["Ohne Vorlage".to_string()];
        labels.extend(sty.iter().map(|s| s.name.clone()));
        Some(TextToTable { a, b, paras, sep, other: String::new(), equal: true, header: false, borders: true, sty, labels, sel: 0, width: w.text_width() })
    }
}

impl Dialog for TextToTable {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let sep = self.sep.ch(&self.other);
        let r = wd::Dlg::new("w-tbl-t2t", "Text in Tabelle").width(dw(ctx, 600.0)).ok("Umwandeln").ok_enabled(sep.is_some()).show(ctx, |ui| {
            wd::group(ui, "Text trennen bei", |ui| {
                sep_pick(ui, &mut self.sep, &mut self.other, true);
                let (nr, nc) = count_cells(&self.paras, self.sep.ch(&self.other));
                wd::hint(ui, &format!("Ergibt {nr} Zeilen mit {nc} Spalten."));
            });
            wd::group(ui, "Optionen", |ui| {
                wd::check(ui, &mut self.equal, "Alle Spalten gleich breit");
                wd::check(ui, &mut self.header, "Erste Zeile ist eine Überschrift");
                wd::check(ui, &mut self.borders, "Umrandung");
            });
            wd::group(ui, "Vorlage (AutoFormat)", |ui| {
                style_picker(ui, "w-tbl-t2t-sty", &self.labels, &self.sty, &mut self.sel, true, self.header);
            });
        });
        match r {
            Done::Ok => {
                let Some(sep) = sep else { return true };
                let opts = TableOpts { header: self.header, style: if self.sel == 0 { String::new() } else { self.labels[self.sel].clone() }, width: self.width, borders: self.borders };
                let (a, b, equal, width) = (self.a, self.b, self.equal, self.width);
                let p = w.apply(sh.now, |d| {
                    let p = table::text_to_table(d, a, b, sep, &opts);
                    if !equal {
                        if let Some(cr) = nav::cell_of(d, p.s) {
                            table::optimal_cols(d, cr.story, cr.b, width);
                        }
                    }
                    p
                });
                w.goto(p);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Tabelle in Text“: Zeilen werden zu Absätzen.
struct TableToText {
    s: u32,
    b: usize,
    sep: Sep,
    other: String,
}

impl Dialog for TableToText {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let sep = self.sep.ch(&self.other);
        let r = wd::Dlg::new("w-tbl-2txt", "Tabelle in Text").width(dw(ctx, 460.0)).ok("Umwandeln").ok_enabled(sep.is_some()).show(ctx, |ui| {
            wd::group(ui, "Zellen trennen durch", |ui| {
                sep_pick(ui, &mut self.sep, &mut self.other, false);
                wd::hint(ui, "Jede Zeile der Tabelle wird zu einem Absatz.");
            });
        });
        match r {
            Done::Ok => {
                let Some(sep) = sep else { return true };
                let (s, b) = (self.s, self.b);
                let p = w.apply(sh.now, |d| table::table_to_text(d, s, b, &sep.to_string()));
                w.goto(p);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Formel

/// Welcher Bereich bei den Funktionsknöpfen eingesetzt wird.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Rng {
    Left,
    Up,
    Row,
    Col,
}

/// „Formel“: Eingabezeile für die aktuelle Zelle mit Schnellwahl und Live-Ergebnis.
struct FormulaDlg {
    story: u32,
    b: usize,
    r: usize,
    c: usize,
    nr: usize,
    nc: usize,
    cell_story: u32,
    expr: String,
    rng: Rng,
    /// Vorhandenes Formelfeld, das ersetzt wird.
    old: Option<Pos>,
    sel: (Pos, Pos),
    del_sel: bool,
}

impl FormulaDlg {
    fn new(w: &Writer) -> Option<Self> {
        let cr = w.cell()?;
        let t = w.d.table(cr.story, cr.b)?;
        let (mut expr, mut old) = (String::new(), None);
        if let Some((p, Inline::Field(Field::Formula { expr: e, .. }))) = w.inline_near() {
            expr = e.trim_start_matches('=').to_string();
            old = Some(p);
        }
        let sel = w.sel();
        Some(FormulaDlg { story: cr.story, b: cr.b, r: cr.r, c: cr.c, nr: t.nrows(), nc: t.ncols(), cell_story: w.cur.s, expr, rng: if cr.c > 0 { Rng::Left } else { Rng::Up }, old, sel, del_sel: old.is_none() && w.has_text_sel() })
    }

    /// Bereichstext(e) zur Wahl, z. B. `<A3:B3>`; leer, wenn es dort nichts gibt.
    fn ranges(&self) -> Vec<String> {
        let (r, c, nr, nc) = (self.r, self.c, self.nr, self.nc);
        let rowr = |a: usize, b: usize| format!("<{}{}:{}{}>", col_name(a), r + 1, col_name(b), r + 1);
        let colr = |a: usize, b: usize| format!("<{}{}:{}{}>", col_name(c), a + 1, col_name(c), b + 1);
        let mut v = Vec::new();
        match self.rng {
            Rng::Left if c > 0 => v.push(rowr(0, c - 1)),
            Rng::Up if r > 0 => v.push(colr(0, r - 1)),
            Rng::Row => {
                if c > 0 {
                    v.push(rowr(0, c - 1));
                }
                if c + 1 < nc {
                    v.push(rowr(c + 1, nc - 1));
                }
            }
            Rng::Col => {
                if r > 0 {
                    v.push(colr(0, r - 1));
                }
                if r + 1 < nr {
                    v.push(colr(r + 1, nr - 1));
                }
            }
            _ => {}
        }
        v
    }

    /// Hängt `s` an die Formel.
    fn add(&mut self, s: &str) {
        self.expr.push_str(s);
    }

    /// Umschließt die Formel mit `name(` … `)` (bei leerer Formel nur `name(`).
    fn wrap(&mut self, name: &str, tail: &str) {
        self.expr = if self.expr.trim().is_empty() { format!("{name}(") } else { format!("{name}({}{tail})", self.expr.trim()) };
    }
}

impl Dialog for FormulaDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let e = self.expr.trim().trim_start_matches('=').to_string();
        let res = if e.is_empty() { None } else { Some(table::eval(&w.d, self.story, self.b, &e)) };
        let r = wd::Dlg::new("w-tbl-formula", "Formel").width(dw(ctx, 600.0)).ok("Einfügen").ok_enabled(matches!(res, Some(Ok(_)))).show(ctx, |ui| {
            let name = format!("{}{}", col_name(self.c), self.r + 1);
            wd::group(ui, &format!("Formel für Zelle {name}"), |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("=").size(crate::style::fs::SECTION).strong().color(c(pal().accent)));
                    wd::text(ui, &mut self.expr, "z. B. sum(<A1:B2>) oder <A1>*1,19");
                });
                let (txt, col) = match &res {
                    None => ("Ergebnis: –".to_string(), pal().dim),
                    Some(Ok(_)) => (format!("Ergebnis: {}", table::formula_text(&w.d, Pos::new(self.cell_story, 0, 0), &e)), pal().text),
                    Some(Err(m)) => (format!("Fehler: {m}"), pal().danger_text),
                };
                ui.label(egui::RichText::new(txt).size(crate::style::fs::BODY).strong().color(c(col)));
            });
            wd::group(ui, "Bereich für die Funktionen", |ui| {
                wd::seg(ui, &mut self.rng, &[(Rng::Left, "Links"), (Rng::Up, "Oben"), (Rng::Row, "Zeile"), (Rng::Col, "Spalte")]);
                let rg = self.ranges();
                wd::hint(ui, &if rg.is_empty() { "Dort gibt es keine Zellen.".to_string() } else { format!("Einsetzen: {}", rg.join("; ")) });
            });
            wd::group(ui, "Funktionen", |ui| {
                let rg = self.ranges().join(";");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(sp::XS, sp::XS);
                    for (label, f) in [("Summe", "sum"), ("Mittelwert", "mean"), ("Minimum", "min"), ("Maximum", "max"), ("Anzahl", "count"), ("Produkt", "product")] {
                        if ui.add_enabled_ui(!rg.is_empty(), |ui| style::outline_btn(ui, label, 30.0)).inner.clicked() {
                            self.add(&format!("{f}({rg})"));
                        }
                    }
                    for (label, f, tail) in [("Runden", "round", ";2"), ("Wurzel", "sqrt", ""), ("Betrag", "abs", "")] {
                        if style::outline_btn(ui, label, 30.0).clicked() {
                            self.wrap(f, tail);
                        }
                    }
                });
            });
            wd::group(ui, "Operatoren", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(sp::XS, sp::XS);
                    for (label, tip, s) in [("+", "Plus", "+"), ("−", "Minus", "-"), ("×", "Mal", "*"), ("÷", "Geteilt", "/"), ("^", "Potenz", "^"), ("%", "Prozent", "%"), ("(", "Klammer auf", "("), (")", "Klammer zu", ")"), (";", "Trenner zwischen Werten", ";")] {
                        let b = ui.add(egui::Button::new(label).min_size(vec2(34.0, 30.0)).corner_radius(egui::CornerRadius::same(style::btn_r()))).on_hover_text(tip);
                        if b.clicked() {
                            self.add(s);
                        }
                    }
                    if style::plain_btn(ui, "Leeren", 30.0).clicked() {
                        self.expr.clear();
                    }
                });
                wd::hint(ui, "Zellen schreibst du in spitzen Klammern: <B2> ist eine Zelle, <B2:B5> ein Bereich.");
            });
        });
        match r {
            Done::Ok => {
                let (old, sel, del) = (self.old, self.sel, self.del_sel);
                let e = e.clone();
                let at = w.apply(sh.now, |d| {
                    let mut at = sel.0;
                    if let Some(p) = old {
                        edit::delete(d, p, Pos::new(p.s, p.b, p.o + 1));
                        at = p;
                    } else if del {
                        at = edit::delete(d, sel.0, sel.1);
                    }
                    edit::insert_inline(d, at, Inline::Field(Field::Formula { expr: e, fmt: String::new() }), &Attr::default());
                    at
                });
                w.goto(Pos::new(at.s, at.b, at.o + 1));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Sortieren

/// Ein Sortierschlüssel.
#[derive(Clone, Copy)]
struct Key {
    on: bool,
    col: usize,
    kind: SortKind,
    desc: bool,
}

/// Vergleicht zwei Werte (Zahl: Werte ohne Zahl ans Ende; Text: ohne Beachtung der Groß-/Kleinschreibung, wenn `case` aus ist).
fn cmp_vals(a: &str, b: &str, kind: SortKind, case: bool, rule: Collation) -> Ordering {
    if kind != SortKind::Text {
        let val = |t: &str| {
            if kind == SortKind::Date {
                numfmt::recognize(t).map(|r| r.v).or_else(|| table::number_of(t))
            } else {
                table::number_of(t).or_else(|| numfmt::recognize(t).map(|r| r.v))
            }
        };
        return match (val(a), val(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
        };
    }
    // deutsche Sortierregel (ä = a, ö = o, ü = u, ß = ss) und natürliche Zahlen; mit „Groß/Klein beachten“ entscheidet bei Gleichstand die Schreibung
    let o = collate::natural_cmp(a, b, rule);
    if case && o == Ordering::Equal {
        a.cmp(b)
    } else {
        o
    }
}

/// Ordnung (Indizes) für Zeilen/Spalten oder Absätze; `txt[i][k]` ist der Wert von Element `i` für Schlüssel `k`.
fn order_by(n: usize, keys: &[Key], txt: &[Vec<String>], case: bool, rule: Collation) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&x, &y| {
        for (k, key) in keys.iter().enumerate() {
            let o = cmp_vals(&txt[x][k], &txt[y][k], key.kind, case, rule);
            let o = if key.desc { o.reverse() } else { o };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    idx
}

/// Sortiert die Tabelle nach den Schlüsseln; `false`, wenn verbundene Zellen im Weg sind.
fn sort_table(d: &mut owndraw_core::ownwrite::Doc, s: u32, b: usize, keys: &[Key], case: bool, by_rows: bool, header: bool, rule: Collation) -> bool {
    let Some(t) = d.table(s, b) else { return false };
    if t.rows.iter().any(|r| r.cells.iter().any(|x| x.covered || x.cs > 1 || x.rs > 1)) {
        // verbundene Zellen: Zeilen mit überlappenden Zellen bleiben zusammen (nur Zeilen, nur der erste Schlüssel)
        let Some(k) = keys.iter().find(|k| k.on) else { return true };
        if !by_rows {
            return false;
        }
        table::sort_rows_coll(d, s, b, k.col, k.desc, k.kind, header, rule);
        return true;
    }
    let (nr, nc) = (t.nrows(), t.ncols());
    let n = if by_rows { nr } else { nc };
    let start = usize::from(header);
    if start + 1 >= n {
        return true;
    }
    let keys: Vec<Key> = keys.iter().filter(|k| k.on && k.col < if by_rows { nc } else { nr }).copied().collect();
    if keys.is_empty() {
        return true;
    }
    let txt: Vec<Vec<String>> = (start..n).map(|i| keys.iter().map(|k| if by_rows { cell_txt(d, s, b, i, k.col) } else { cell_txt(d, s, b, k.col, i) }).collect()).collect();
    let order = order_by(n - start, &keys, &txt, case, rule);
    let Some(t) = d.table_mut(s, b) else { return false };
    if by_rows {
        let tail: Vec<_> = t.rows.drain(start..).collect();
        t.rows.extend(order.iter().map(|&i| tail[i].clone()));
    } else {
        for row in &mut t.rows {
            let old = row.cells.clone();
            for (k, &i) in order.iter().enumerate() {
                row.cells[start + k] = old[start + i].clone();
            }
        }
        let old = t.cols.clone();
        for (k, &i) in order.iter().enumerate() {
            t.cols[start + k] = old[start + i];
        }
    }
    true
}

/// Sortiert die Absätze `a.b..=b.b`; der Schlüssel ist das `col`-te Feld, getrennt durch `sep`.
fn sort_paras(d: &mut owndraw_core::ownwrite::Doc, a: Pos, b: Pos, keys: &[Key], case: bool, sep: char, rule: Collation) {
    let keys: Vec<Key> = keys.iter().filter(|k| k.on).copied().collect();
    if keys.is_empty() || a.b >= b.b {
        return;
    }
    let st = d.story(a.s);
    let txt: Vec<Vec<String>> = (a.b..=b.b)
        .map(|i| {
            let t = st.para(i).map(|p| p.text()).unwrap_or_default();
            keys.iter().map(|k| if sep == '\u{1}' { t.clone() } else { t.split(sep).nth(k.col).unwrap_or("").to_string() }).collect()
        })
        .collect();
    let order = order_by(b.b - a.b + 1, &keys, &txt, case, rule);
    let st = d.story_mut(a.s);
    let old: Vec<Block> = st.blocks[a.b..=b.b].to_vec();
    st.blocks.splice(a.b..=b.b, order.iter().map(|&i| old[i].clone()));
    st.fix();
}

/// „Sortieren“: bis zu drei Schlüssel; für Tabellen (Zeilen oder Spalten) und für markierte Absätze.
struct SortDlg {
    /// Tabelle (Story, Block) oder `None` bei Absätzen.
    tbl: Option<(u32, usize)>,
    span: (Pos, Pos),
    keys: [Key; 3],
    case: bool,
    by_rows: bool,
    header: bool,
    col_labels: Vec<String>,
    row_labels: Vec<String>,
    sep: Sep,
    other: String,
    /// Sortierregel (Sprache).
    rule: Collation,
}

impl SortDlg {
    fn new(w: &mut Writer) -> Option<Self> {
        let key = |on| Key { on, col: 0, kind: SortKind::Text, desc: false };
        let rule = Collation::from_tag(&owndraw_core::ownwrite::lang::doc::tag_at(&w.d, w.cur));
        let keys = [key(true), key(false), key(false)];
        if let Some((s, b, r0, c0, ..)) = w.table_ctx() {
            let t = w.d.table(s, b)?;
            let _ = (r0, c0);
            let col_labels = (0..t.ncols()).map(|c| format!("Spalte {}: {}", col_name(c), clip(&cell_txt(&w.d, s, b, 0, c)))).collect();
            let row_labels = (0..t.nrows()).map(|r| format!("Zeile {}: {}", r + 1, clip(&cell_txt(&w.d, s, b, r, 0)))).collect();
            let p = Pos::new(s, b, 0);
            return Some(SortDlg { tbl: Some((s, b)), span: (p, p), keys, case: false, by_rows: true, header: t.p.header_rows > 0, col_labels, row_labels, sep: Sep::Tab, other: String::new(), rule });
        }
        if !w.has_text_sel() {
            return None;
        }
        let (a, b) = w.sel();
        if a.s != b.s || a.b >= b.b || (a.b..=b.b).any(|i| w.d.story(a.s).para(i).is_none()) {
            return None;
        }
        Some(SortDlg { tbl: None, span: (a, b), keys, case: false, by_rows: true, header: false, col_labels: Vec::new(), row_labels: Vec::new(), sep: Sep::Tab, other: String::new(), rule })
    }
}

/// Kürzt Zelltext für die Auswahlliste.
fn clip(s: &str) -> String {
    let s: String = s.chars().take(18).collect();
    if s.is_empty() {
        "(leer)".into()
    } else {
        s
    }
}

impl Dialog for SortDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-sort", "Sortieren").width(dw(ctx, 600.0)).ok("Sortieren").show(ctx, |ui| {
            let table_mode = self.tbl.is_some();
            let names = ["Sortieren nach", "Dann nach", "Danach nach"];
            for (i, name) in names.iter().enumerate() {
                let labels = if self.by_rows { &self.col_labels } else { &self.row_labels };
                let items: Vec<(usize, &str)> = labels.iter().enumerate().map(|(k, s)| (k, s.as_str())).collect();
                wd::group(ui, name, |ui| {
                    if i > 0 {
                        wd::check(ui, &mut self.keys[i].on, "Verwenden");
                    }
                    ui.add_enabled_ui(self.keys[i].on, |ui| {
                        wd::row(ui, if table_mode { if self.by_rows { "Spalte" } else { "Zeile" } } else { "Feld Nr." }, |ui| {
                            if table_mode {
                                wd::combo(ui, &format!("w-sort-col{i}"), &mut self.keys[i].col, &items);
                            } else {
                                let mut v = self.keys[i].col as i32 + 1;
                                if wd::int(ui, &mut v, 1..=50).changed() {
                                    self.keys[i].col = v as usize - 1;
                                }
                            }
                        });
                        wd::row(ui, "Art", |ui| {
                            wd::seg(ui, &mut self.keys[i].kind, &[(SortKind::Text, "Text"), (SortKind::Number, "Zahl"), (SortKind::Date, "Datum")]);
                        });
                        wd::row(ui, "Reihenfolge", |ui| {
                            wd::seg(ui, &mut self.keys[i].desc, &[(false, "Aufsteigend"), (true, "Absteigend")]);
                        });
                    });
                });
            }
            wd::group(ui, "Optionen", |ui| {
                if table_mode {
                    wd::row(ui, "Richtung", |ui| {
                        if wd::seg(ui, &mut self.by_rows, &[(true, "Zeilen sortieren"), (false, "Spalten sortieren")]) {
                            self.keys = [Key { on: true, ..self.keys[0] }, Key { on: false, ..self.keys[1] }, Key { on: false, ..self.keys[2] }];
                            for k in &mut self.keys {
                                k.col = 0;
                            }
                        }
                    });
                    wd::check(ui, &mut self.header, if self.by_rows { "Erste Zeile ist eine Überschrift (bleibt oben)" } else { "Erste Spalte ist eine Überschrift (bleibt links)" });
                } else {
                    wd::row(ui, "Trenner", |ui| sep_pick(ui, &mut self.sep, &mut self.other, false));
                }
                wd::check(ui, &mut self.case, "Groß- und Kleinschreibung beachten");
                let rules: Vec<(Collation, &str)> = Collation::ALL.iter().map(|r| (*r, r.name())).collect();
                wd::row(ui, "Sortierregel (Sprache)", |ui| wd::combo(ui, "w-sort-rule", &mut self.rule, &rules));
            });
        });
        match r {
            Done::Ok => {
                let (keys, case, rows, header, rule) = (self.keys, self.case, self.by_rows, self.header, self.rule);
                if let Some((s, b)) = self.tbl {
                    let ok = w.apply(sh.now, |d| sort_table(d, s, b, &keys, case, rows, header, rule));
                    if !ok {
                        sh.toast("Spalten lassen sich in Tabellen mit verbundenen Zellen nicht sortieren.");
                    }
                } else {
                    let sep = self.sep.ch(&self.other).unwrap_or('\t');
                    let (a, b) = self.span;
                    w.apply(sh.now, |d| sort_paras(d, a, b, &keys, case, sep, rule));
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Beschriftung

/// „Beschriftung“ der Tabelle: Text, Kategorie, Lage.
struct CaptionDlg {
    s: u32,
    b: usize,
    text: String,
    cat: String,
    above: bool,
}

impl Dialog for CaptionDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-caption", "Beschriftung").width(dw(ctx, 480.0)).ok_enabled(!self.cat.trim().is_empty()).show(ctx, |ui| {
            wd::group(ui, "Beschriftung", |ui| {
                wd::row(ui, "Text", |ui| {
                    wd::text(ui, &mut self.text, "z. B. Kostenübersicht");
                });
                wd::row(ui, "Kategorie", |ui| {
                    let cats: Vec<String> = ["Tabelle", "Abbildung", "Zeichnung", "Text"].iter().map(|s| s.to_string()).collect();
                    wd::combo_edit(ui, "w-cap-cat", &mut self.cat, &cats, 180.0);
                });
                wd::row(ui, "Position", |ui| {
                    wd::seg(ui, &mut self.above, &[(true, "Oberhalb"), (false, "Unterhalb")]);
                });
                let t = self.text.trim();
                wd::hint(ui, &format!("Vorschau: {} 1{}{}. Die Nummer zählt automatisch weiter.", self.cat.trim(), if t.is_empty() { "" } else { ": " }, t));
            });
        });
        match r {
            Done::Ok => {
                let (s, b, cat, text, above) = (self.s, self.b, self.cat.trim().to_string(), self.text.trim().to_string(), self.above);
                if let Some(p) = w.apply(sh.now, |d| frames::add_table_caption(d, s, b, &cat, &text, above)) {
                    w.goto(p);
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Tabelleneigenschaften

type Ctx = (u32, usize, usize, usize, usize, usize);

/// „Tabelleneigenschaften“ mit den Karten Tabelle, Textfluss, Spalten, Umrandung, Fläche.
struct PropsDlg {
    ctx: Ctx,
    tab: usize,
    p: TableProps,
    old_name: String,
    taken: Vec<String>,
    tw: f32,
    cols: Vec<f32>,
    rel: bool,
    fit: bool,
    pages: Vec<String>,
    va: VAlign,
    va_touched: bool,
    bd: Borders,
    bd_touched: bool,
    inner: [Border; 2],
    inner_touched: bool,
    bg_target: usize,
    bg: [Option<u32>; 3],
    bg_touched: [bool; 3],
    /// Fläche der Zelle(n) (Verlauf, Bild, Muster, Schraffur …).
    cell_fill: owndraw_core::ownwrite::Fill,
    fill_touched: bool,
    nrows: usize,
    /// Textrichtung der gewählten Zellen: Drehung (0, 90, 270) und Schreibrichtung.
    rot: u16,
    dir: TextDir,
    rot_touched: bool,
}

impl PropsDlg {
    fn new(w: &mut Writer, ctx: Ctx, tab: usize) -> Self {
        let (s, b, r0, c0, ..) = ctx;
        let tw = w.text_width();
        let taken = table_names(w);
        let mut pages = vec!["(keine)".to_string()];
        pages.extend(w.d.styles.page.iter().map(|p| p.name.clone()));
        let t = w.d.table(s, b).cloned().unwrap_or_default();
        let (nr, nc) = (t.nrows(), t.ncols());
        let at = |r: usize, c: usize| t.cell(r.min(nr.saturating_sub(1)), c.min(nc.saturating_sub(1))).map(|x| x.p.clone()).unwrap_or_default();
        let tl = at(0, 0);
        let bd = Borders { l: tl.l, r: at(0, nc.saturating_sub(1)).r, t: tl.t, b: at(nr.saturating_sub(1), 0).b, pad: tl.pad, ..Borders::default() };
        let inner = [if nr > 1 { at(1, 0).t } else { Border::NONE }, if nc > 1 { at(0, 1).l } else { Border::NONE }];
        let sel = at(r0, c0);
        let nz = |x: u32| if x == 0 { None } else { Some(x) };
        let row_bg = t.rows.get(r0).map_or(0, |r| r.bg);
        PropsDlg {
            ctx,
            tab,
            old_name: t.p.name.clone(),
            taken,
            tw,
            cols: t.cols.clone(),
            rel: false,
            fit: true,
            pages,
            va: sel.valign,
            va_touched: false,
            bd,
            bd_touched: false,
            inner,
            inner_touched: false,
            bg_target: 0,
            bg: [nz(sel.bg), nz(row_bg), nz(t.p.bg)],
            bg_touched: [false; 3],
            cell_fill: owndraw_core::ownwrite::Fill::eff(sel.bg, &sel.fill),
            fill_touched: false,
            nrows: nr,
            rot: sel.rot,
            dir: sel.dir,
            rot_touched: false,
            p: t.p,
        }
    }

    fn total(&self) -> f32 {
        self.cols.iter().sum()
    }
}

/// Skaliert die Spalten so, dass sie zusammen `to` breit sind.
fn scale_cols(cols: &mut [f32], to: f32) {
    let sum: f32 = cols.iter().sum();
    if sum > 0.0 {
        for x in cols.iter_mut() {
            *x = (*x * to / sum).max(14.0);
        }
    }
}

/// Eine Linie bearbeiten: Schalter, Stil, Breite, Farbe. true bei Änderung.
fn line_edit(ui: &mut Ui, id: &str, label: &str, b: &mut Border) -> bool {
    let mut ch = false;
    wd::row(ui, label, |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut on = b.visible();
            if wd::check(ui, &mut on, "") {
                if on {
                    *b = Border { w: if b.w > 0.0 { b.w } else { 0.5 }, color: if b.color >> 24 == 0 { 0xFF00_0000 } else { b.color }, style: b.style };
                } else {
                    b.w = 0.0;
                }
                ch = true;
            }
            ui.add_enabled_ui(on, |ui| {
                ch |= wd::line_style_combo(ui, &format!("{id}-st"), &mut b.style);
                ch |= wd::line_width_combo(ui, &format!("{id}-w"), &mut b.w);
                let mut col = Some(b.color | 0xFF00_0000);
                if wd::color_btn(ui, &format!("{id}-c"), &mut col, "Schwarz") {
                    b.color = col.unwrap_or(0xFF00_0000);
                    ch = true;
                }
            });
        });
    });
    ch
}

impl Dialog for PropsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let dup = !self.p.name.trim().is_empty() && self.p.name.trim() != self.old_name && self.taken.iter().any(|n| *n == self.p.name.trim());
        let r = wd::Dlg::new("w-tbl-props", "Tabelleneigenschaften").width(dw(ctx, 640.0)).extra(&["Zurücksetzen"]).ok_enabled(!dup).show(ctx, |ui| {
            wd::tabs(ui, &mut self.tab, &["Tabelle", "Textfluss", "Spalten", "Umrandung", "Fläche"]);
            match self.tab {
                0 => self.card_table(ui, dup),
                1 => self.card_flow(ui),
                2 => self.card_cols(ui),
                3 => self.card_border(ui),
                _ => self.card_fill(ui),
            }
        });
        match r {
            Done::Ok => {
                self.apply(w, sh);
                false
            }
            Done::Extra(_) => {
                if let Some(ctx2) = w.table_ctx() {
                    *self = PropsDlg::new(w, ctx2, self.tab);
                }
                true
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

impl PropsDlg {
    fn card_table(&mut self, ui: &mut Ui, dup: bool) {
        wd::group(ui, "Name und Größe", |ui| {
            wd::row(ui, "Name", |ui| {
                wd::text(ui, &mut self.p.name, "");
            });
            if dup {
                ui.label(egui::RichText::new("Diesen Namen gibt es schon.").size(crate::style::fs::SMALL).color(c(pal().danger_text)));
            }
            let mut width = self.total();
            wd::row(ui, "Breite", |ui| {
                ui.horizontal(|ui| {
                    if self.rel {
                        let mut pct = width / self.tw.max(1.0);
                        if wd::percent(ui, &mut pct, 0.05..=3.0).changed() {
                            scale_cols(&mut self.cols, pct * self.tw);
                        }
                    } else if wd::len(ui, &mut width, 14.0 * self.cols.len() as f32..=5000.0).changed() {
                        scale_cols(&mut self.cols, width);
                    }
                    wd::check(ui, &mut self.rel, "Relativ (% der Textbreite)");
                });
            });
            wd::hint(ui, "Bei „Automatisch“ füllt die Tabelle die ganze Textbreite.");
        });
        wd::group(ui, "Ausrichtung und Abstände", |ui| {
            wd::row(ui, "Ausrichtung", |ui| {
                wd::combo(ui, "w-tp-align", &mut self.p.align, &[(TableAlign::Auto, "Automatisch"), (TableAlign::Left, "Links"), (TableAlign::FromLeft, "Von links"), (TableAlign::Right, "Rechts"), (TableAlign::Center, "Zentriert"), (TableAlign::Manual, "Manuell")]);
            });
            let a = self.p.align;
            ui.add_enabled_ui(matches!(a, TableAlign::FromLeft | TableAlign::Manual), |ui| {
                wd::row(ui, "Abstand links", |ui| wd::len(ui, &mut self.p.margin_l, 0.0..=1000.0));
            });
            ui.add_enabled_ui(a == TableAlign::Manual, |ui| {
                wd::row(ui, "Abstand rechts", |ui| wd::len(ui, &mut self.p.margin_r, 0.0..=1000.0));
            });
            wd::row(ui, "Abstand oben", |ui| wd::len(ui, &mut self.p.space_before, 0.0..=1000.0));
            wd::row(ui, "Abstand unten", |ui| wd::len(ui, &mut self.p.space_after, 0.0..=1000.0));
        });
    }

    fn card_flow(&mut self, ui: &mut Ui) {
        wd::group(ui, "Umbruch", |ui| {
            wd::row(ui, "Umbruch davor", |ui| {
                wd::combo(ui, "w-tp-break", &mut self.p.break_before, &[(Break::None, "Keiner"), (Break::Page, "Seite"), (Break::Column, "Spalte")]);
            });
            ui.add_enabled_ui(self.p.break_before != Break::None, |ui| {
                wd::row(ui, "Mit Seitenvorlage", |ui| {
                    let mut cur = if self.p.page_style.is_empty() { self.pages[0].clone() } else { self.p.page_style.clone() };
                    if wd::combo_str(ui, "w-tp-page", &mut cur, &self.pages, 200.0) {
                        self.p.page_style = if cur == self.pages[0] { String::new() } else { cur };
                    }
                });
            });
        });
        wd::group(ui, "Trennung", |ui| {
            wd::check(ui, &mut self.p.split, "Tabelle darf über Seiten getrennt werden");
            ui.add_enabled_ui(self.p.split, |ui| wd::check(ui, &mut self.p.row_split, "Zeilen dürfen über Seiten getrennt werden"));
            wd::check(ui, &mut self.p.keep_next, "Mit dem nächsten Absatz zusammenhalten");
            let mut rep = self.p.header_rows > 0;
            if wd::check(ui, &mut rep, "Überschrift auf jeder Seite wiederholen") {
                self.p.header_rows = u8::from(rep);
            }
            ui.add_enabled_ui(rep, |ui| {
                let mut n = self.p.header_rows as i32;
                if int_row(ui, "Anzahl Zeilen", &mut n, 1..=self.nrows.max(1).min(255) as i32) {
                    self.p.header_rows = n as u8;
                }
            });
        });
        wd::group(ui, "Zellen", |ui| {
            wd::row(ui, "Senkrechte Ausrichtung", |ui| {
                if wd::seg(ui, &mut self.va, &[(VAlign::Top, "Oben"), (VAlign::Center, "Mitte"), (VAlign::Bottom, "Unten")]) {
                    self.va_touched = true;
                }
            });
            wd::hint(ui, "Gilt für alle Zellen der Tabelle.");
        });
        wd::group(ui, "Textrichtung", |ui| {
            wd::row(ui, "Ausrichtung", |ui| {
                if wd::combo(ui, "w-tp-rot", &mut self.rot, &[(0, "Waagerecht"), (270, "Senkrecht (von oben nach unten)"), (90, "Senkrecht (von unten nach oben)")]) {
                    self.rot_touched = true;
                }
            });
            wd::row(ui, "Schreibrichtung", |ui| {
                if wd::combo(ui, "w-tp-dir", &mut self.dir, &[(TextDir::Inherit, "Wie die Seite"), (TextDir::Ltr, "Von links nach rechts"), (TextDir::Rtl, "Von rechts nach links")]) {
                    self.rot_touched = true;
                }
            });
            wd::hint(ui, "Gilt für die gewählten Zellen. Senkrechter Text läuft über die Zeilenhöhe; die Zeile wird dabei nicht geteilt.");
        });
    }

    fn card_cols(&mut self, ui: &mut Ui) {
        wd::group(ui, "Spaltenbreiten", |ui| {
            let n = self.cols.len();
            for i in 0..n {
                let mut v = self.cols[i];
                if wd::row(ui, &format!("Spalte {}", col_name(i)), |ui| wd::len(ui, &mut v, 14.0..=5000.0)).changed() {
                    let d = v - self.cols[i];
                    self.cols[i] = v;
                    if self.fit && n > 1 {
                        let nb = if i + 1 < n { i + 1 } else { i - 1 };
                        self.cols[nb] = (self.cols[nb] - d).max(14.0);
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                wd::check(ui, &mut self.fit, "Tabellenbreite anpassen (Nachbarspalte gleicht aus)");
            });
            if style::outline_btn(ui, "Spalten gleichmäßig verteilen", 30.0).clicked() {
                let t = self.total() / n.max(1) as f32;
                self.cols.iter_mut().for_each(|x| *x = t);
            }
            wd::hint(ui, &format!("Gesamtbreite: {}", wd::fmt_len(self.total(), wd::unit(ui.ctx()))));
        });
    }

    fn card_border(&mut self, ui: &mut Ui) {
        wd::group(ui, "Außenlinien und Abstand zum Inhalt", |ui| {
            if wd::borders_edit(ui, "w-tp-bord", &mut self.bd, true) {
                self.bd_touched = true;
            }
        });
        wd::group(ui, "Innenlinien", |ui| {
            let [mut h, mut v] = self.inner;
            let a = line_edit(ui, "w-tp-ih", "Waagerecht", &mut h);
            let b = line_edit(ui, "w-tp-iv", "Senkrecht", &mut v);
            if a || b {
                self.inner = [h, v];
                self.inner_touched = true;
            }
            wd::check(ui, &mut self.p.collapse, "Benachbarte Linien verschmelzen");
        });
    }

    fn card_fill(&mut self, ui: &mut Ui) {
        wd::group(ui, "Hintergrund", |ui| {
            let ext = self.ctx.4 > self.ctx.2 || self.ctx.5 > self.ctx.3;
            wd::row(ui, "Gilt für", |ui| {
                wd::seg(ui, &mut self.bg_target, &[(0, if ext { "Markierte Zellen" } else { "Zelle" }), (1, "Zeile"), (2, "Ganze Tabelle")]);
            });
            if self.bg_target == 0 {
                if wd::fill_edit_ctx(ui, "w-tp-fill", &mut self.cell_fill) {
                    self.fill_touched = true;
                    self.bg_touched[0] = true;
                    self.bg[0] = Some(self.cell_fill.clone().store().0).filter(|x| *x != 0);
                }
            } else {
                wd::row(ui, "Farbe", |ui| {
                    let t = self.bg_target;
                    if wd::color_btn(ui, "w-tp-bg", &mut self.bg[t], "Keine") {
                        self.bg_touched[t] = true;
                    }
                });
            }
            wd::hint(ui, "Die Farbe der Zelle geht vor der der Zeile, diese vor der der ganzen Tabelle.");
        });
    }

    /// Schreibt alle angefassten Werte als einen Rückgängig-Schritt.
    fn apply(&mut self, w: &mut Writer, sh: &mut Shared) {
        let (s, b, r0, c0, r1, c1) = self.ctx;
        let nr = self.nrows;
        let nc = self.cols.len();
        let mut p = self.p.clone();
        p.name = p.name.trim().to_string();
        if p.name.is_empty() {
            p.name = self.old_name.clone();
        }
        if self.bg_touched[2] {
            p.bg = self.bg[2].unwrap_or(0);
        }
        let (cols, va, va_t, bd, bd_t, inner, in_t, bg, bgt) = (self.cols.clone(), self.va, self.va_touched, self.bd, self.bd_touched, self.inner, self.inner_touched, self.bg, self.bg_touched);
        let (rot, dir, rot_t) = (self.rot, self.dir, self.rot_touched);
        let cell_fill = if self.fill_touched { Some(self.cell_fill.clone()) } else { None };
        w.apply(sh.now, |d| {
            let last = (nr.saturating_sub(1), nc.saturating_sub(1));
            if bd_t {
                for (which, line) in [(BorderSet::Left, bd.l), (BorderSet::Right, bd.r), (BorderSet::Top, bd.t), (BorderSet::Bottom, bd.b)] {
                    table::set_borders(d, s, b, 0, 0, last.0, last.1, which, line);
                }
                table::set_cell_props(d, s, b, 0, 0, last.0, last.1, &|x| x.pad = bd.pad);
            }
            if in_t {
                table::set_borders(d, s, b, 0, 0, last.0, last.1, BorderSet::InnerH, inner[0]);
                table::set_borders(d, s, b, 0, 0, last.0, last.1, BorderSet::InnerV, inner[1]);
            }
            if va_t {
                table::set_cell_props(d, s, b, 0, 0, last.0, last.1, &|x| x.valign = va);
            }
            if rot_t {
                table::set_cell_props(d, s, b, r0, c0, r1, c1, &|x| {
                    x.rot = rot;
                    x.dir = dir;
                });
            }
            if bgt[0] {
                let col = bg[0].unwrap_or(0);
                match &cell_fill {
                    Some(f) => {
                        let (lb, lf) = f.clone().store();
                        table::set_cell_props(d, s, b, r0, c0, r1, c1, &|x| {
                            x.bg = lb;
                            x.fill = lf.clone();
                        });
                    }
                    None => table::set_cell_props(d, s, b, r0, c0, r1, c1, &|x| x.bg = col),
                }
            }
            if let Some(t) = d.table_mut(s, b) {
                t.p = p;
                if t.cols.len() == cols.len() {
                    t.cols = cols;
                }
                if bgt[1] {
                    for r in r0..=r1 {
                        if let Some(row) = t.rows.get_mut(r) {
                            row.bg = bg[1].unwrap_or(0);
                        }
                    }
                }
            }
        });
    }
}

// ------------------------------------------------------------------------------------------------ Tests

// ------------------------------------------------------------------------------------------------ Zellen löschen, Tabelle auftrennen/verbinden, Zahlenformat

/// „Zellen löschen“: Nachrücken von rechts oder von unten.
struct DelCellsDlg {
    ctx: (u32, usize, usize, usize, usize, usize),
    shift: Shift,
}

impl Dialog for DelCellsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-delcells", "Zellen löschen").width(dw(ctx, 420.0)).ok("Löschen").show(ctx, |ui| {
            wd::group(ui, "Nachrücken", |ui| {
                wd::radio(ui, &mut self.shift, Shift::Left, "Zellen nach links verschieben");
                wd::radio(ui, &mut self.shift, Shift::Up, "Zellen nach oben verschieben");
                wd::hint(ui, "Am Ende der Zeile bzw. Spalte entstehen leere Zellen. Das Raster der Tabelle bleibt rechteckig.");
            });
        });
        match r {
            Done::Ok => {
                let (s, b, r0, c0, r1, c1) = self.ctx;
                let shift = self.shift;
                if !w.apply(sh.now, |d| table::delete_cells(d, s, b, r0, c0, r1, c1, shift)) {
                    sh.toast("Zellen lassen sich nicht löschen, wenn verbundene Zellen im Weg sind. Löse sie zuerst auf.");
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Tabelle auftrennen“: Überschrift der unteren Tabelle.
struct SplitTableDlg {
    cp: CellPos,
    head: SplitHead,
    has_head: bool,
}

impl Dialog for SplitTableDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-splittable", "Tabelle auftrennen").width(dw(ctx, 480.0)).ok("Auftrennen").show(ctx, |ui| {
            wd::hint(ui, &format!("Die Tabelle wird über Zeile {} getrennt; dazwischen entsteht ein leerer Absatz.", self.cp.r + 1));
            wd::group(ui, "Überschrift der unteren Tabelle", |ui| {
                ui.add_enabled_ui(self.has_head, |ui| {
                    wd::radio(ui, &mut self.head, SplitHead::Copy, "Kopie der Überschrift (wird wiederholt)");
                    wd::radio(ui, &mut self.head, SplitHead::Plain, "Überschrift als gewöhnliche Zeilen kopieren");
                });
                wd::radio(ui, &mut self.head, SplitHead::Own, "Eigene Überschrift (leere Zeile zum Ausfüllen)");
                wd::radio(ui, &mut self.head, SplitHead::None, "Ohne Überschrift");
            });
        });
        match r {
            Done::Ok => {
                let (cp, head) = (self.cp, self.head);
                if !w.apply(sh.now, |d| table::split_table_with(d, &cp, head)) {
                    sh.toast("Die Tabelle lässt sich hier nicht auftrennen (erste Zeile oder verbundene Zellen über der Trennlinie).");
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Tabellen verbinden“: mit der vorherigen oder nächsten Tabelle.
struct MergeTablesDlg {
    story: u32,
    b: usize,
    next: bool,
}

impl Dialog for MergeTablesDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-mergetables", "Tabellen verbinden").width(dw(ctx, 460.0)).ok("Verbinden").show(ctx, |ui| {
            wd::group(ui, "Verbinden mit", |ui| {
                wd::radio(ui, &mut self.next, true, "Nächster Tabelle (diese steht oben)");
                wd::radio(ui, &mut self.next, false, "Vorheriger Tabelle (diese steht unten)");
                wd::hint(ui, "Zwischen den Tabellen dürfen nur leere Absätze stehen. Haben die Tabellen verschieden viele Spalten, bekommt die schmalere leere Zellen rechts.");
            });
        });
        match r {
            Done::Ok => {
                let (s, b, next) = (self.story, self.b, self.next);
                let res = w.apply(sh.now, |d| table::merge_tables_dir(d, s, b, next));
                match res {
                    Ok(n) if n > 0 => sh.toast(&format!("{n} Absätze dazwischen entfernt")),
                    Ok(_) => {}
                    Err(e) => sh.toast(MergeErr::text(e)),
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Zahlenformat“ der Zellen: Kategorie, Optionen, Formatcode mit Vorschau.
struct NumFormatDlg {
    ctx: (u32, usize, usize, usize, usize, usize),
    f: NumFmt,
    dec: i32,
    sample: f64,
}

impl NumFormatDlg {
    fn new(w: &Writer, ctx: (u32, usize, usize, usize, usize, usize)) -> Self {
        let cell = w.d.table(ctx.0, ctx.1).and_then(|t| t.cell(ctx.2, ctx.3));
        let f = cell.map(|c| c.p.numfmt.clone()).unwrap_or_default();
        let sample = cell.and_then(|c| c.p.val).unwrap_or(1234.5);
        NumFormatDlg { ctx, dec: f.dec as i32, f, sample }
    }

    fn rebuild(&mut self) {
        let f = &self.f;
        self.f = NumFmt::build(f.cat, self.dec.clamp(0, 15) as u8, f.thousands, f.neg_red, &f.currency);
    }
}

impl Dialog for NumFormatDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-tbl-numfmt", "Zahlenformat").width(dw(ctx, 560.0)).show(ctx, |ui| {
            wd::group(ui, "Kategorie", |ui| {
                let items: Vec<(NumCat, &str)> = NumCat::ALLE.iter().map(|c| (*c, c.name())).chain(std::iter::once((NumCat::Benutzer, "Benutzerdefiniert"))).collect();
                let mut cat = self.f.cat;
                if wd::combo(ui, "w-numfmt-cat", &mut cat, &items) && cat != self.f.cat {
                    let keep = self.f.code.clone();
                    self.f.cat = cat;
                    if cat == NumCat::Benutzer {
                        self.f.code = keep;
                    } else {
                        self.rebuild();
                    }
                }
            });
            let cat = self.f.cat;
            let numeric = matches!(cat, NumCat::Zahl | NumCat::Prozent | NumCat::Waehrung | NumCat::Wissenschaftlich | NumCat::Bruch);
            if numeric {
                wd::group(ui, "Optionen", |ui| {
                    if cat != NumCat::Bruch && int_row(ui, "Dezimalstellen", &mut self.dec, 0..=15) {
                        self.rebuild();
                    }
                    if matches!(cat, NumCat::Zahl | NumCat::Waehrung) && wd::check(ui, &mut self.f.thousands, "Tausendertrennzeichen") {
                        self.rebuild();
                    }
                    if cat != NumCat::Bruch && wd::check(ui, &mut self.f.neg_red, "Negative Zahlen rot") {
                        self.rebuild();
                    }
                    if cat == NumCat::Waehrung {
                        let mut cur = self.f.currency.clone();
                        if wd::row(ui, "Währung", |ui| wd::text(ui, &mut cur, "€").changed()) {
                            self.f.currency = cur;
                            self.rebuild();
                        }
                    }
                });
            }
            if matches!(cat, NumCat::Datum | NumCat::Uhrzeit) {
                wd::group(ui, "Darstellung", |ui| {
                    let list: &[&str] = if cat == NumCat::Datum { &numfmt::DATE_CODES } else { &numfmt::TIME_CODES };
                    for code in list {
                        let sample = numfmt::show(self.sample.max(1.0), &NumFmt { code: (*code).into(), cat, ..NumFmt::default() }).text;
                        if ui.radio(self.f.code == *code, format!("{sample}   ({code})")).clicked() {
                            self.f.code = (*code).to_string();
                        }
                    }
                });
            }
            wd::group(ui, "Formatcode", |ui| {
                let mut code = self.f.code.clone();
                if wd::text(ui, &mut code, "Standard").changed() {
                    self.f = NumFmt { code, ..NumFmt::from_code(&self.f.code) };
                    let parsed = NumFmt::from_code(&self.f.code);
                    if !matches!(self.f.cat, NumCat::Datum | NumCat::Uhrzeit) || parsed.cat != self.f.cat {
                        self.f.cat = if parsed.cat == NumCat::Standard && !self.f.code.is_empty() { NumCat::Benutzer } else { parsed.cat };
                    }
                }
                wd::hint(ui, "Zeichen: 0 und # für Ziffern, . Tausender, , Komma, % Prozent, E+00 wissenschaftlich, TT.MM.JJJJ hh:mm für Datum und Uhrzeit, [Rot] für rote Zahlen. Mit Semikolon trennt man positive und negative Zahlen.");
                let shown = numfmt::show(self.sample, &self.f);
                wd::row(ui, "Vorschau", |ui| {
                    let col = if shown.red { egui::Color32::from_rgb(200, 30, 30) } else { c(pal().text) };
                    ui.label(egui::RichText::new(shown.text).color(col));
                });
                wd::row(ui, "Beispielwert", |ui| {
                    let mut v = self.sample as f32;
                    if wd::num(ui, &mut v, -1.0e9..=1.0e9, 1.0, 3, "").changed() {
                        self.sample = v as f64;
                    }
                });
            });
        });
        match r {
            Done::Ok => {
                let (s, b, r0, c0, r1, c1) = self.ctx;
                let f = self.f.clone();
                w.apply(sh.now, |d| table::apply_numfmt(d, s, b, r0, c0, r1, c1, &f));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ownwrite::cmd::Cmd;

    /// Setzt die Schreibmarke in die Zelle (r, c) der ersten Tabelle.
    fn in_cell(w: &mut Writer, r: usize, c: usize) {
        let (s, b) = w.d.stories.iter().find_map(|(s, st)| st.blocks.iter().position(|x| x.is_table()).map(|b| (*s, b))).unwrap();
        let p = nav::cell_start(&w.d, &nav::CellRef { story: s, b, r, c }).unwrap();
        w.goto(p);
    }

    #[test]
    fn spaltennamen() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(27), "AB");
    }

    #[test]
    fn dialoge_oeffnen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let mut w = Writer::open(super::super::super::demo::sample(true), None);
        let all = [Cmd::Table, Cmd::RowsDialog, Cmd::ColsDialog, Cmd::RowHeight, Cmd::ColWidth, Cmd::SplitCells, Cmd::AutoFormat, Cmd::TableToText, Cmd::TableFormula, Cmd::Sort, Cmd::TableCaption, Cmd::TableProps];
        let ctx = egui::Context::default();
        let mut t = 0.0;
        for c in all {
            in_cell(&mut w, 3, 2);
            app.sh.now += 1.0;
            let mut d = open(c, &mut w, &mut app.sh).unwrap_or_else(|| panic!("{c:?}"));
            for _ in 0..3 {
                t += 0.05;
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))), time: Some(t), ..Default::default() };
                let mut out_ = ctx.run_ui(raw, |ui| {
                    d.show(ui.ctx(), &mut w, &mut app.sh);
                });
                out_.textures_delta.clear();
            }
        }
        // Text in Tabelle: drei Absätze markieren
        let end = w.d.end(owndraw_core::ownwrite::BODY);
        w.select(Pos::new(owndraw_core::ownwrite::BODY, 0, 0), Pos::new(owndraw_core::ownwrite::BODY, 1, 1));
        let _ = end;
        let _ = open(Cmd::TextToTable, &mut w, &mut app.sh);
        let _ = open(Cmd::Sort, &mut w, &mut app.sh);
    }

    #[test]
    fn sortieren_zeilen() {
        let mut w = Writer::open(super::super::super::demo::sample(true), None);
        in_cell(&mut w, 1, 0);
        let (s, b, ..) = w.table_ctx().unwrap();
        let k = |col, numeric: bool, desc| Key { on: true, col, kind: if numeric { SortKind::Number } else { SortKind::Text }, desc };
        let before = cell_txt(&w.d, s, b, 1, 0);
        assert!(sort_table(&mut w.d, s, b, &[k(0, false, true)], false, true, true, Collation::De));
        // Überschrift bleibt oben, absteigend: „Summe“ vor „Belag“
        assert_eq!(cell_txt(&w.d, s, b, 0, 0), "Posten");
        assert_ne!(cell_txt(&w.d, s, b, 1, 0), before);
    }
}
