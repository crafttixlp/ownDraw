//! Dialog „Diagramm“: Datentabelle links, Live-Vorschau und Einstellungen rechts.

use super::{dw, fit, ins_pos, paint_tex, tex_for, Cache};
use crate::app::Shared;
use crate::style::{c, fs, outline_btn, pal, sp};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{narrow, Dialog, Writer};
use egui::{vec2, Ui};
use owndraw_core::ownwrite::{frames, objects, Anchor, ChartKind, ChartOpts, DataLabel, Frame, FrameKind, LegendPos, Pos, Stack};

/// Beispieldaten für ein neues Diagramm.
fn sample() -> Vec<Vec<String>> {
    let d = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    vec![d(&["", "2025", "2026"]), d(&["Q1", "12", "15"]), d(&["Q2", "18", "21"]), d(&["Q3", "9", "14"]), d(&["Q4", "22", "26"])]
}

/// Gleich lange Zeilen, mindestens 2 × 2 Zellen.
fn normalize(data: &mut Vec<Vec<String>>) {
    let nc = data.iter().map(Vec::len).max().unwrap_or(0).max(2);
    for r in data.iter_mut() {
        r.resize(nc, String::new());
    }
    while data.len() < 2 {
        data.push(vec![String::new(); nc]);
    }
}

/// Diagramm neu anlegen oder das ausgewählte bearbeiten.
pub struct ChartDlg {
    id: Option<u32>,
    at: Pos,
    kind: ChartKind,
    title: String,
    data: Vec<Vec<String>>,
    legend: bool,
    /// Größe des Diagramms (nur für die Vorschau).
    size: (f32, f32),
    /// Zelle mit dem Eingabefokus (Zeile, Spalte).
    sel: (usize, usize),
    old: (ChartKind, String, Vec<Vec<String>>, bool, ChartOpts),
    /// Weitere Optionen (Achsen, Gitter, Beschriftung, Legende, Farben).
    opts: ChartOpts,
    /// Eingabefelder der Wertachse als Text.
    ys: [String; 3],
    tex: Cache,
}

fn num_s(v: Option<f32>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

fn parse_num(s: &str) -> Option<f32> {
    s.trim().replace(',', ".").parse::<f32>().ok().filter(|x| x.is_finite())
}

impl ChartDlg {
    /// Öffnet mit dem ausgewählten Diagramm oder mit Beispieldaten.
    pub fn new(w: &mut Writer) -> Self {
        let at = ins_pos(w);
        let cur = w.sel_frame().and_then(|id| w.d.frames.get(&id).map(|f| (id, f.clone())));
        let (id, kind, title, mut data, legend, size, opts) = match cur {
            Some((id, Frame { kind: FrameKind::Chart { kind, title, data, legend }, w: fw, h: fh, chart, .. })) => (Some(id), kind, title, data, legend, (fw, fh), chart),
            _ => (None, ChartKind::Bar, "Diagramm".to_string(), sample(), true, (320.0, 200.0), ChartOpts::default()),
        };
        normalize(&mut data);
        let ys = [num_s(opts.y_min), num_s(opts.y_max), num_s(opts.y_step)];
        ChartDlg { id, at, old: (kind, title.clone(), data.clone(), legend, opts.clone()), kind, title, data, legend, size, sel: (1, 1), opts, ys, tex: None }
    }

    /// Tabelle mit Knöpfen zum Ändern der Zeilen und Spalten.
    fn data_ui(&mut self, ui: &mut Ui) {
        wd::group(ui, "Daten", |ui| {
            wd::hint(ui, "Erste Zeile: Namen der Reihen. Erste Spalte: Beschriftungen. Der Rest: Zahlen.");
            let p = pal();
            let sel = &mut self.sel;
            egui::ScrollArea::both().id_salt("w-chart-grid").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("w-chart-data").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                    for (r, row) in self.data.iter_mut().enumerate() {
                        for (cn, cell) in row.iter_mut().enumerate() {
                            let head = r == 0 || cn == 0;
                            let resp = ui.add(egui::TextEdit::singleline(cell).desired_width(72.0).min_size(vec2(72.0, 28.0)).background_color(c(if head { p.accent_soft } else { p.sunken })).font(egui::FontId::proportional(fs::BODY)));
                            if resp.has_focus() || resp.changed() {
                                *sel = (r, cn);
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            let (r, cn) = (self.sel.0.min(self.data.len() - 1), self.sel.1.min(self.data[0].len() - 1));
            ui.horizontal_wrapped(|ui| {
                if outline_btn(ui, "Zeile einfügen", 28.0).on_hover_text("Fügt unter der markierten Zeile eine Zeile ein").clicked() {
                    let nc = self.data[0].len();
                    self.data.insert(r + 1, vec![String::new(); nc]);
                }
                if ui.add_enabled(self.data.len() > 2 && r >= 1, egui::Button::new("Zeile löschen").min_size(vec2(0.0, 28.0))).on_hover_text("Löscht die markierte Zeile (nicht die Kopfzeile)").clicked() {
                    self.data.remove(r);
                }
                if outline_btn(ui, "Spalte einfügen", 28.0).on_hover_text("Fügt rechts neben der markierten Spalte eine Spalte ein").clicked() {
                    for row in self.data.iter_mut() {
                        row.insert(cn + 1, String::new());
                    }
                }
                if ui.add_enabled(self.data[0].len() > 2 && cn >= 1, egui::Button::new("Spalte löschen").min_size(vec2(0.0, 28.0))).on_hover_text("Löscht die markierte Spalte (nicht die Beschriftungen)").clicked() {
                    for row in self.data.iter_mut() {
                        row.remove(cn);
                    }
                }
            });
        });
    }

    /// Vorschau und Einstellungen.
    fn side_ui(&mut self, ui: &mut Ui, wr: &Writer) {
        let ctx = ui.ctx().clone();
        self.opts.y_min = parse_num(&self.ys[0]);
        self.opts.y_max = parse_num(&self.ys[1]);
        self.opts.y_step = parse_num(&self.ys[2]).filter(|s| *s > 0.0);
        let key = format!("{:?}|{}|{:?}|{}|{:?}|{:?}", self.kind, self.title, self.data, self.legend, self.size, self.opts);
        let (rect, p) = wd::preview(ui, vec2(ui.available_width(), 200.0));
        let (kind, title, data, legend, size, opts) = (self.kind, self.title.clone(), self.data.clone(), self.legend, self.size, self.opts.clone());
        let tex = tex_for(&ctx, &mut self.tex, "w-chart-preview", key, || {
            let f = Frame { kind: FrameKind::Chart { kind, title, data, legend }, w: size.0, h: size.1, chart: opts, ..Default::default() };
            objects::frame_pixmap(&wr.d, &f, 2.0, &wr.doc.images.files)
        });
        if let Some(t) = tex {
            let r = fit(rect.shrink(8.0), self.size.0, self.size.1);
            p.rect_filled(r, 2.0, egui::Color32::WHITE);
            paint_tex(&p, t, r);
        }
        wd::group(ui, "Diagramm", |ui| {
            wd::row(ui, "Art", |ui| {
                let items: Vec<(ChartKind, &str)> = ChartKind::ALL.iter().map(|k| (*k, k.label())).collect();
                wd::combo(ui, "w-chart-kind", &mut self.kind, &items);
            });
            wd::row(ui, "Titel", |ui| {
                wd::text(ui, &mut self.title, "ohne Titel");
            });
            match self.kind {
                ChartKind::Bubble => wd::hint(ui, "Blasen: Rubriken sind die X-Werte; Reihen paarweise (Y, Größe)."),
                ChartKind::Stock => wd::hint(ui, "Kurs: Reihen Eröffnung, Hoch, Tief, Schluss (auch nur Hoch, Tief, Schluss)."),
                ChartKind::BarLine => wd::hint(ui, "Säule und Linie: alle Reihen außer der letzten als Säulen, die letzte als Linie."),
                _ => {}
            }
            wd::check(ui, &mut self.legend, "Legende anzeigen");
            if self.legend {
                wd::row(ui, "Legende", |ui| {
                    let items: Vec<(LegendPos, &str)> = LegendPos::ALL.iter().map(|p| (*p, p.label())).collect();
                    wd::combo(ui, "w-chart-legpos", &mut self.opts.legend_pos, &items);
                });
            }
            if matches!(self.kind, ChartKind::Bar | ChartKind::HBar | ChartKind::Line | ChartKind::Area | ChartKind::BarLine) {
                wd::row(ui, "Reihen", |ui| {
                    let items: Vec<(Stack, &str)> = Stack::ALL.iter().map(|s| (*s, s.label())).collect();
                    wd::combo(ui, "w-chart-stack", &mut self.opts.stack, &items);
                });
            }
            wd::row(ui, "Datenbeschriftung", |ui| {
                let items: Vec<(DataLabel, &str)> = DataLabel::ALL.iter().map(|s| (*s, s.label())).collect();
                wd::combo(ui, "w-chart-labels", &mut self.opts.labels, &items);
            });
        });
        let no_axes = matches!(self.kind, ChartKind::Pie | ChartKind::Donut | ChartKind::Radar);
        if !no_axes {
            wd::group(ui, "Achsen", |ui| {
                wd::row(ui, "Titel Rubrikenachse", |ui| {
                    wd::text(ui, &mut self.opts.x_title, "ohne");
                });
                wd::row(ui, "Titel Wertachse", |ui| {
                    wd::text(ui, &mut self.opts.y_title, "ohne");
                });
                wd::row(ui, "Wertebereich", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.ys[0]).hint_text("Minimum").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut self.ys[1]).hint_text("Maximum").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut self.ys[2]).hint_text("Schritt").desired_width(80.0));
                });
                wd::check(ui, &mut self.opts.y_log, "Logarithmische Wertachse");
            });
            wd::group(ui, "Gitternetz", |ui| {
                wd::check(ui, &mut self.opts.grid_major, "Hauptlinien (waagerecht)");
                wd::check(ui, &mut self.opts.grid_minor, "Hilfslinien (waagerecht)");
                wd::check(ui, &mut self.opts.grid_x, "Senkrechte Linien");
            });
        }
        wd::group(ui, "Farben", |ui| {
            let n = self.series_count();
            ui.horizontal_wrapped(|ui| {
                for i in 0..n {
                    if self.opts.colors.len() <= i {
                        self.opts.colors.resize(i + 1, 0);
                    }
                    let mut col = Some(self.opts.color(i));
                    if wd::color_btn(ui, &format!("w-chart-col{i}"), &mut col, "") {
                        self.opts.colors[i] = col.map(|x| x | 0xFF00_0000).unwrap_or(0);
                    }
                }
            });
            if ui.small_button("Standardfarben").clicked() {
                self.opts.colors.clear();
            }
            wd::hint(ui, "Bei Kreis und Ring gilt die Farbe je Stück, sonst je Reihe.");
        });
    }

    /// Anzahl der Farbfelder: Reihen, bei Kreis/Ring die Zeilen.
    fn series_count(&self) -> usize {
        let n = if matches!(self.kind, ChartKind::Pie | ChartKind::Donut) { self.data.len().saturating_sub(1) } else { self.data.first().map(|r| r.len()).unwrap_or(1).saturating_sub(1) };
        n.clamp(1, 12)
    }
}

impl Dialog for ChartDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let wr: &Writer = w;
        let nar = narrow(ctx);
        let title = if self.id.is_some() { "Diagramm bearbeiten" } else { "Diagramm einfügen" };
        let r = wd::Dlg::new("w-chart", title).width(dw(ctx, 860.0)).extra(&["Zurücksetzen"]).enter_ok(false).show(ctx, |ui| {
            if nar {
                self.side_ui(ui, wr);
                self.data_ui(ui);
            } else {
                ui.columns(2, |cols| {
                    self.data_ui(&mut cols[0]);
                    self.side_ui(&mut cols[1], wr);
                });
            }
            ui.add_space(sp::XS);
        });
        match r {
            Done::Ok => {
                normalize(&mut self.data);
                let kind = FrameKind::Chart { kind: self.kind, title: self.title.trim().to_string(), data: self.data.clone(), legend: self.legend };
                let mut opts = self.opts.clone();
                while opts.colors.last().is_some_and(|c| *c == 0) {
                    opts.colors.pop();
                }
                match self.id {
                    Some(id) => w.apply(sh.now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.kind = kind;
                            f.chart = opts;
                        }
                    }),
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| frames::insert_frame(d, at, Frame { kind, w: 320.0, h: 200.0, anchor: Anchor::AsChar, chart: opts, ..Default::default() }));
                        if id != 0 {
                            w.select_frame(id);
                        }
                    }
                }
                false
            }
            Done::Extra(_) => {
                let (k, t, d, l, o) = self.old.clone();
                self.ys = [num_s(o.y_min), num_s(o.y_max), num_s(o.y_step)];
                (self.kind, self.title, self.data, self.legend, self.opts) = (k, t, d, l, o);
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
