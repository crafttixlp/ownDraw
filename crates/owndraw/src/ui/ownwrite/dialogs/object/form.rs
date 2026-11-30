//! Formular: Navigator (alle Steuerelemente), Aktivierungsreihenfolge und Formular-Eigenschaften.

use super::dw;
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::FileKind;
use crate::style::{c, fs, pal};
use crate::ui::ownwrite::files::Pick;
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use owndraw_core::ownwrite::forms;
use owndraw_core::ownwrite::{edit, Pos};

/// Eine Zeile im Navigator.
struct Row {
    pos: Pos,
    kind: &'static str,
    name: String,
    value: String,
    delete: bool,
}

fn rows_of(w: &Writer) -> Vec<Row> {
    forms::tab_order(&w.d).into_iter().map(|f| Row { pos: f.pos, kind: f.ctl.kind.name(), name: f.ctl.name.clone(), value: forms::shown(&f.ctl), delete: false }).collect()
}

fn clip(s: &str) -> String {
    let t: String = s.chars().take(24).collect();
    if s.chars().count() > 24 {
        format!("{t}…")
    } else {
        t
    }
}

/// „Formular-Navigator“: Liste aller Steuerelemente; Springen, Umbenennen, Löschen.
pub struct NavigatorDlg {
    rows: Vec<Row>,
    jump: Option<Pos>,
}

impl NavigatorDlg {
    pub fn new(w: &Writer) -> Self {
        NavigatorDlg { rows: rows_of(w), jump: None }
    }
}

impl Dialog for NavigatorDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut goto = None;
        let r = wd::Dlg::new("w-form-nav", "Formular-Navigator").width(dw(ctx, 640.0)).ok("Übernehmen").show(ctx, |ui| {
            if self.rows.is_empty() {
                wd::hint(ui, "Das Dokument hat noch keine Steuerelemente. Füge sie über „Formular“ im Menü „Einfügen“ ein.");
                return;
            }
            wd::hint(ui, "Name ändern, zum Feld springen oder Feld löschen. Änderungen gelten nach „Übernehmen“.");
            egui::Grid::new("w-form-nav-grid").num_columns(5).spacing([8.0, 4.0]).striped(true).show(ui, |ui| {
                ui.label(egui::RichText::new("Art").strong());
                ui.label(egui::RichText::new("Name").strong());
                ui.label(egui::RichText::new("Wert").strong());
                ui.label("");
                ui.label("");
                ui.end_row();
                for row in &mut self.rows {
                    let dim = if row.delete { c(pal().dim) } else { c(pal().text) };
                    ui.label(egui::RichText::new(row.kind).color(dim));
                    ui.add_enabled(!row.delete, egui::TextEdit::singleline(&mut row.name).desired_width(140.0));
                    ui.label(egui::RichText::new(clip(&row.value)).size(fs::SMALL).color(c(pal().dim)));
                    if ui.small_button("Springen").clicked() {
                        goto = Some(row.pos);
                    }
                    if row.delete {
                        if ui.small_button("Behalten").clicked() {
                            row.delete = false;
                        }
                    } else if ui.small_button("Löschen").clicked() {
                        row.delete = true;
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(p) = goto.or(self.jump.take()) {
            w.goto(p);
        }
        match r {
            Done::Ok => {
                let rows = std::mem::take(&mut self.rows);
                w.apply(sh.now, |d| {
                    for row in &rows {
                        if !row.delete {
                            let n = row.name.trim().to_string();
                            forms::edit_control(d, row.pos, |c| c.name = n);
                        }
                    }
                    // von hinten löschen, damit die Positionen davor gültig bleiben
                    let mut del: Vec<Pos> = rows.iter().filter(|r| r.delete).map(|r| r.pos).collect();
                    del.sort_by(|a, b| (b.s, b.b, b.o).cmp(&(a.s, a.b, a.o)));
                    for p in del {
                        edit::delete(d, p, Pos { o: p.o + 1, ..p });
                    }
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Aktivierungsreihenfolge“: Reihenfolge, in der Tab die Felder durchläuft.
pub struct TabOrderDlg {
    rows: Vec<Row>,
}

impl TabOrderDlg {
    pub fn new(w: &Writer) -> Self {
        TabOrderDlg { rows: rows_of(w) }
    }
}

impl Dialog for TabOrderDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut mv: Option<(usize, i32)> = None;
        let r = wd::Dlg::new("w-form-tab", "Aktivierungsreihenfolge").width(dw(ctx, 520.0)).ok("Übernehmen").extra(&["Nach Text sortieren"]).show(ctx, |ui| {
            if self.rows.is_empty() {
                wd::hint(ui, "Das Dokument hat noch keine Steuerelemente.");
                return;
            }
            wd::hint(ui, "Mit Tab springt man in dieser Reihenfolge von Feld zu Feld.");
            let n = self.rows.len();
            for (i, row) in self.rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", i + 1));
                    ui.label(format!("{}  {}", row.kind, if row.name.is_empty() { "(ohne Namen)" } else { &row.name }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(i + 1 < n, egui::Button::new("Nach unten").small()).clicked() {
                            mv = Some((i, 1));
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("Nach oben").small()).clicked() {
                            mv = Some((i, -1));
                        }
                    });
                });
            }
        });
        if let Some((i, d)) = mv {
            let j = (i as i32 + d) as usize;
            if j < self.rows.len() {
                self.rows.swap(i, j);
            }
        }
        match r {
            Done::Ok => {
                let order: Vec<Pos> = self.rows.iter().map(|r| r.pos).collect();
                w.apply(sh.now, |d| forms::set_tab_order(d, &order));
                false
            }
            Done::Extra(_) => {
                // Textreihenfolge = Reihenfolge der Positionen
                let all = forms::controls(&w.d);
                self.rows.sort_by_key(|r| all.iter().position(|f| f.pos == r.pos).unwrap_or(usize::MAX));
                true
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// „Formular-Eigenschaften“: Name, Ziel, Datenformat; Daten exportieren.
pub struct FormPropsDlg {
    name: String,
    url: String,
    mail: String,
    fmt: u8,
    open_design: bool,
    auto_focus: bool,
}

impl FormPropsDlg {
    pub fn new(w: &Writer) -> Self {
        let f = &w.d.set.form;
        FormPropsDlg { name: f.name.clone(), url: f.url.clone(), mail: f.mail.clone(), fmt: f.fmt, open_design: f.open_design, auto_focus: f.auto_focus }
    }

    fn store(&self, w: &mut Writer, now: f64) {
        let (name, url, mail, fmt) = (self.name.trim().to_string(), self.url.trim().to_string(), self.mail.trim().to_string(), self.fmt);
        let (open_design, auto_focus) = (self.open_design, self.auto_focus);
        w.apply(now, |d| {
            d.set.form.open_design = open_design;
            d.set.form.auto_focus = auto_focus;
            d.set.form.name = name;
            d.set.form.url = url;
            d.set.form.mail = mail;
            d.set.form.fmt = fmt;
        });
    }
}

impl Dialog for FormPropsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = wd::Dlg::new("w-form-props", "Formular-Eigenschaften").width(dw(ctx, 560.0)).extra(&["Daten speichern…", "Absenden"]).enter_ok(false).show(ctx, |ui| {
            wd::group(ui, "Formular", |ui| {
                wd::row(ui, "Name", |ui| {
                    wd::text(ui, &mut self.name, "z. B. Anmeldung");
                });
                wd::row(ui, "Datenformat", |ui| {
                    wd::seg(ui, &mut self.fmt, &[(0u8, "CSV"), (1u8, "JSON")]);
                });
            });
            wd::group(ui, "Beim Öffnen", |ui| {
                wd::check(ui, &mut self.open_design, "Im Entwurfsmodus öffnen");
                wd::check(ui, &mut self.auto_focus, "Automatischer Steuerelement-Fokus");
                wd::hint(ui, "Der Entwurfsmodus erlaubt, Steuerelemente zu wählen, zu verschieben und in der Größe zu ändern. Mit dem automatischen Fokus springt die Schreibmarke beim Öffnen zum ersten Feld; danach wechselt die Tab-Taste in der Aktivierungsreihenfolge von Feld zu Feld.");
            });
            wd::group(ui, "Absenden", |ui| {
                wd::row(ui, "E-Mail an", |ui| {
                    wd::text(ui, &mut self.mail, "name@beispiel.de");
                });
                wd::row(ui, "Ziel-Adresse", |ui| {
                    wd::text(ui, &mut self.url, "https://…");
                });
                wd::hint(ui, "„Absenden“ öffnet das Mailprogramm mit den Daten oder die Adresse. Ohne beides speichert es die Daten als Datei. Pflichtfelder müssen ausgefüllt sein.");
            });
        });
        match r {
            Done::Ok => {
                self.store(w, sh.now);
                false
            }
            Done::Extra(0) => {
                self.store(w, sh.now);
                let (_, ext) = forms::export(&w.d);
                let name = format!("{}.{ext}", crate::app::safe_file_name(if self.name.trim().is_empty() { w.name() } else { self.name.trim() }));
                sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::FormData), name, kind: FileKind::Any });
                false
            }
            Done::Extra(_) => {
                self.store(w, sh.now);
                crate::ui::ownwrite::canvas::forms::submit(w, sh);
                false
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
