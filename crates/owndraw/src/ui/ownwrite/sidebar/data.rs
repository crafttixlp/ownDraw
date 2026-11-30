//! Seitenleiste „Datenquellen“: eingebettete Seriendruck-Tabellen ansehen und bearbeiten, Felder ins Dokument ziehen,
//! mehrere Quellen verwalten, Adressbuch importieren.

use super::super::dialogs::tools::dataswap::source_name;
use super::super::ziehen::{DragJob, Mode, Payload};
use super::super::{files, widgets, Cmd, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{RichText, Sense, Ui};
use owndraw_core::ownwrite::{merge, MergeData};

/// Höchstzahl der angezeigten Datensätze (der Rest bleibt unverändert im Dokument).
const SHOWN: usize = 100;

fn dim(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(fs::SMALL).color(c(pal().dim)));
}

/// Neuer Datensatz mit leeren Zellen.
pub fn add_row(d: &mut MergeData) {
    d.rows.push(vec![String::new(); d.head.len()]);
}

/// Zelle setzen; fehlende Spalten werden aufgefüllt. Liefert, ob etwas geändert wurde.
pub fn set_cell(d: &mut MergeData, row: usize, col: usize, text: &str) -> bool {
    if col >= d.head.len() {
        return false;
    }
    let Some(r) = d.rows.get_mut(row) else { return false };
    if r.len() <= col {
        r.resize(col + 1, String::new());
    }
    if r[col] == text {
        return false;
    }
    r[col] = text.to_string();
    true
}

pub fn show(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let ro = w.read_only();
    let n_src = w.d.data_sources.len() + usize::from(w.d.merge.is_some());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = sp::XS;
        if style::outline_btn(ui, "Quelle hinzufügen …", 28.0).on_hover_text("CSV-Datei oder Adressbuch (.vcf) als weitere Datenquelle laden").clicked() {
            files::pick_data_source(sh, false);
        }
        if style::outline_btn(ui, "Adressbuch …", 28.0).on_hover_text("vCard (.vcf) oder CSV als Adressbuch importieren").clicked() {
            w.run(Cmd::AddressImport, sh, ui.ctx());
        }
        if style::outline_btn(ui, "Verknüpfen …", 28.0).on_hover_text("vCard-Datei oder Ordner dauerhaft verknüpfen und Felder zuordnen").clicked() {
            w.run(Cmd::AddressLink, sh, ui.ctx());
        }
        if !w.d.address_links.is_empty() && style::outline_btn(ui, "Aktualisieren", 28.0).on_hover_text("Verknüpfte Adressbücher neu einlesen").clicked() {
            w.run(Cmd::AddressRefresh, sh, ui.ctx());
        }
        if n_src > 1 && style::outline_btn(ui, "Austauschen …", 28.0).on_hover_text("Andere Datenquelle verwenden und Felder zuordnen").clicked() {
            w.run(Cmd::DataSwap, sh, ui.ctx());
        }
    });
    let Some(data) = w.d.merge.clone() else {
        widgets::hint(ui, "Dieses Dokument hat noch keine Datenquelle. Lade eine CSV-Datei oder ein Adressbuch.");
        return;
    };
    // Quellen
    if n_src > 1 {
        dim(ui, "Quellen");
        let mut pick: Option<usize> = None;
        let mut remove: Option<usize> = None;
        for (i, s) in w.d.data_sources.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(format!("{} ({})", source_name(s, i + 1), s.rows.len())).size(fs::SMALL)).frame(false)).on_hover_text("Zur aktiven Quelle machen").clicked() {
                    pick = Some(i);
                }
                if !ro && ui.small_button("Entfernen").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = pick {
            w.apply(sh.now, |d| merge::activate_source(d, i));
        }
        if let Some(i) = remove {
            w.apply(sh.now, |d| {
                if i < d.data_sources.len() {
                    d.data_sources.remove(i);
                }
            });
        }
    }
    ui.label(RichText::new(format!("{} · {} Datensätze", source_name(&data, 0), data.rows.len())).size(fs::BODY).strong());
    // Felder zum Ziehen
    dim(ui, "Felder: in den Text ziehen");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(sp::XS, sp::XS);
        for h in &data.head {
            let g = ui.painter().layout_no_wrap(h.clone(), egui::FontId::proportional(fs::SMALL), c(pal().text));
            let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(14.0, 8.0), Sense::click_and_drag());
            ui.painter().rect_filled(r, 6.0, c(if resp.hovered() { pal().hover } else { pal().bg }));
            ui.painter().rect_stroke(r, 6.0, egui::Stroke::new(1.0, c(pal().line)), egui::StrokeKind::Inside);
            ui.painter().galley(r.min + egui::vec2(7.0, 4.0), g, c(pal().text));
            if resp.drag_started() && !ro {
                w.cu.drag = Some(DragJob { payload: Payload::Merge(h.clone()), mode: Mode::Link, label: h.clone() });
            }
            if resp.clicked() && !ro {
                w.insert_field(owndraw_core::ownwrite::Field::Merge { name: h.clone() }, sh.now);
            }
            resp.on_hover_text("Ziehen oder klicken: als Feld einfügen");
        }
    });
    // Tabelle
    dim(ui, "Tabelle");
    let mut edited = data.clone();
    let mut changed = false;
    egui::ScrollArea::horizontal().id_salt("w-data-grid").show(ui, |ui| {
        egui::Grid::new("w-data-table").striped(true).spacing([sp::XS, 2.0]).show(ui, |ui| {
            for h in &data.head {
                ui.label(RichText::new(h).size(fs::SMALL).strong().color(c(pal().accent)));
            }
            ui.end_row();
            for ri in 0..data.rows.len().min(SHOWN) {
                for ci in 0..data.head.len() {
                    let mut t = data.rows[ri].get(ci).cloned().unwrap_or_default();
                    let r = ui.add_enabled(!ro, egui::TextEdit::singleline(&mut t).desired_width(90.0).font(egui::FontId::proportional(fs::SMALL)));
                    if r.changed() && set_cell(&mut edited, ri, ci, &t) {
                        changed = true;
                    }
                }
                ui.end_row();
            }
        });
    });
    if data.rows.len() > SHOWN {
        dim(ui, &format!("… und {} weitere Datensätze", data.rows.len() - SHOWN));
    }
    ui.horizontal(|ui| {
        if !ro && style::outline_btn(ui, "Datensatz hinzufügen", 28.0).clicked() {
            add_row(&mut edited);
            changed = true;
        }
        if !ro && !edited.rows.is_empty() && style::outline_btn(ui, "Letzten löschen", 28.0).clicked() {
            edited.rows.pop();
            changed = true;
        }
    });
    if changed {
        w.apply(sh.now, |d| d.merge = Some(edited));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zellen_setzen_und_zeilen_anfuegen() {
        let mut d = MergeData { head: vec!["A".into(), "B".into()], rows: vec![vec!["1".into()]], ..Default::default() };
        assert!(set_cell(&mut d, 0, 1, "x"));
        assert_eq!(d.rows[0], vec!["1".to_string(), "x".to_string()]);
        assert!(!set_cell(&mut d, 0, 1, "x"));
        assert!(!set_cell(&mut d, 5, 0, "y"));
        assert!(!set_cell(&mut d, 0, 9, "y"));
        add_row(&mut d);
        assert_eq!(d.rows.len(), 2);
        assert_eq!(d.rows[1].len(), 2);
    }
}
