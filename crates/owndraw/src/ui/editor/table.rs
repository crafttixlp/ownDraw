//! Werkzeug Tabelle: Platzieren (Zeilen × Spalten aus dem Popover), Zellen auf dem Blatt beschriften
//! (Inline-Texteditor aus text.rs), Zeilen/Spalten an der aktuellen Zelle hinzufügen und entfernen.
//! Werkzeug Checkliste: Tabelle mit Kästchen-Spalte (`Table::ck`); Kästchen antippen hakt ab, Enter beginnt den nächsten Eintrag.

use super::text::TextEdState;
use super::Editor;
use crate::app::Shared;
use crate::style::{self, c, icon_btn};
use egui::{Rect, Stroke, Ui};
use owndraw_core::board::{self, Board};
use owndraw_core::icons as ic;
use owndraw_core::item::Kind;

/// Vorgaben des Werkzeugs und aktuelle Zelle (id, Zeile, Spalte).
pub(super) struct TableUi {
    pub rows: usize,
    pub cols: usize,
    pub cell: Option<(u64, usize, usize)>,
}

impl Default for TableUi {
    fn default() -> Self {
        TableUi { rows: 3, cols: 3, cell: None }
    }
}

/// Oberste Tabelle am Weltpunkt und ihre Zelle.
pub(super) fn cell_at(b: &Board, x: f32, y: f32) -> Option<(u64, usize, usize)> {
    b.items.iter().rev().find_map(|it| match &it.kind {
        Kind::Table(t) => t.cell_at(x, y).map(|(r, cc)| (it.id, r, cc)),
        _ => None,
    })
}

/// Zeilen- und Spaltenzahl der Tabelle.
fn dims(b: &Board, id: u64) -> Option<(usize, usize)> {
    match &b.items.iter().find(|it| it.id == id)?.kind {
        Kind::Table(t) => Some((t.rows(), t.cols())),
        _ => None,
    }
}

impl Editor {
    /// Tippen mit dem Tabellen-Werkzeug: Tabelle setzen, auswählen (Zellen dann per Tippen beschriften).
    pub(super) fn place_table(&mut self, wx: f32, wy: f32) {
        let (r, cc) = (self.xs.table.rows.clamp(1, 50), self.xs.table.cols.clamp(1, 20));
        match self.board.add_table(wx, wy, r, cc) {
            Some(id) => {
                self.leave_xtool();
                self.board.set_tool(board::SELECT);
                self.board.select_only(id);
                self.xs.table.cell = Some((id, 0, 0));
            }
            None => self.x_notice("Die Ebene ist gesperrt. Entsperre sie, um eine Tabelle einzufügen."),
        }
    }

    /// Tippen mit dem Checklisten-Werkzeug ins Leere: neue Checkliste mit einem Eintrag, gleich beschriften.
    pub(super) fn place_checklist(&mut self, wx: f32, wy: f32) {
        match self.board.add_checklist(wx, wy, 1) {
            Some(id) => {
                self.board.set_tool(board::SELECT);
                self.leave_xtool();
                self.board.select_only(id);
                self.edit_cell(id, 0, 1);
            }
            None => self.x_notice("Die Ebene ist gesperrt. Entsperre sie, um eine Checkliste einzufügen."),
        }
    }

    /// Tippen in eine Checkliste: Kästchen hakt ab; Text bearbeitet den Eintrag, wenn die Liste schon ausgewählt war.
    pub(super) fn check_tap(&mut self, id: u64, r: usize, cc: usize, edit: bool) {
        self.xs.table.cell = Some((id, r, 1));
        if cc == 0 {
            if !self.board.toggle_check(id, r) {
                self.x_notice("Die Ebene ist gesperrt. Entsperre sie, um abzuhaken.");
            }
            self.board.invalidate();
        } else if edit {
            self.edit_cell(id, r, 1);
        }
    }

    /// Nach Enter in einem Eintrag: neuen Eintrag darunter anlegen und beschriften.
    pub(super) fn next_entry(&mut self, id: u64, r: usize) {
        if self.board.add_row(id, r + 1) {
            self.board.invalidate();
            self.edit_cell(id, r + 1, 1);
        }
    }

    /// Zelle direkt auf dem Blatt bearbeiten.
    pub(super) fn edit_cell(&mut self, id: u64, r: usize, cc: usize) {
        if self.text.is_some() {
            self.finish_text();
        }
        let Some(it) = self.board.items.iter().find(|it| it.id == id) else { return };
        let Kind::Table(t) = &it.kind else { return };
        // Checkliste: immer die Textspalte
        let cc = if t.is_check() { 1 } else { cc };
        if r >= t.rows() || cc >= t.cols() {
            return;
        }
        let (x, y) = t.cell_origin(r, cc);
        let pad = t.pad();
        let rr = (x + pad, y + pad, t.size, (t.cw[cc] - 2.0 * pad).max(t.size), (t.rh[r] - 2.0 * pad).max(t.size));
        self.text = Some(TextEdState { r: rr, note: false, edit: None, text: t.cell(r, cc).to_string(), focus: true, color: it.color, bg: 0, commit: false, cell: Some((id, r, cc)), math: None });
        self.xs.table.cell = Some((id, r, cc));
    }

    /// Aktuelle Zelle der einzeln ausgewählten Tabelle (ohne gemerkte Zelle: die letzte).
    fn sel_table(&self) -> Option<(u64, usize, usize)> {
        if self.board.sel.len() != 1 || self.board.tool != board::SELECT {
            return None;
        }
        let id = self.board.sel[0];
        let (rows, cols) = dims(&self.board, id)?;
        Some(match self.xs.table.cell {
            Some((cid, r, cc)) if cid == id => (id, r.min(rows - 1), cc.min(cols - 1)),
            _ => (id, rows - 1, cols - 1),
        })
    }

    /// Rahmen um die aktuelle Zelle der ausgewählten Tabelle.
    pub(super) fn paint_cell(&self, pt: &egui::Painter) {
        let Some((id, r, cc)) = self.sel_table() else { return };
        if self.xs.table.cell.map(|x| x.0) != Some(id) {
            return;
        }
        let Some(it) = self.board.items.iter().find(|it| it.id == id) else { return };
        let Kind::Table(t) = &it.kind else { return };
        let (x, y) = t.cell_origin(r, cc);
        let rect = Rect::from_min_max(self.w2s(x, y), self.w2s(x + t.cw[cc], y + t.rh[r]));
        pt.rect_stroke(rect, 0.0, Stroke::new(2.0, c(style::pal().accent)), egui::StrokeKind::Middle);
    }
}

/// Knöpfe der Auswahlleiste bei einer ausgewählten Tabelle.
pub(super) fn sel_buttons(ui: &mut Ui, ed: &mut Editor, sh: &mut Shared, btn: f32) {
    let Some((id, r, cc)) = ed.sel_table() else { return };
    let p = style::pal();
    if ed.board.is_checklist(id) {
        return check_buttons(ui, ed, sh, btn, id, r);
    }
    if icon_btn(ui, &mut sh.icons, ic::TEXT, p.text, false, false, btn, "Zelle bearbeiten (oder in die Zelle tippen)").clicked() {
        ed.edit_cell(id, r, cc);
    }
    let h = (btn - 8.0).max(30.0);
    let (rows, cols) = dims(&ed.board, id).unwrap_or((1, 1));
    let mut cell = None;
    if style::chip(ui, "+ Zeile", false, h).on_hover_text("Zeile unter der aktuellen Zelle einfügen").clicked() && ed.board.add_row(id, r + 1) {
        cell = Some((id, r + 1, cc));
    }
    if rows > 1 && style::chip(ui, "− Zeile", false, h).on_hover_text("Zeile der aktuellen Zelle entfernen").clicked() && ed.board.remove_row(id, r) {
        cell = Some((id, r.min(rows - 2), cc));
    }
    if style::chip(ui, "+ Spalte", false, h).on_hover_text("Spalte rechts der aktuellen Zelle einfügen").clicked() && ed.board.add_col(id, cc + 1) {
        cell = Some((id, r, cc + 1));
    }
    if cols > 1 && style::chip(ui, "− Spalte", false, h).on_hover_text("Spalte der aktuellen Zelle entfernen").clicked() && ed.board.remove_col(id, cc) {
        cell = Some((id, r, cc.min(cols - 2)));
    }
    if cell.is_some() {
        ed.xs.table.cell = cell;
    }
}

/// Knöpfe der Auswahlleiste bei einer ausgewählten Checkliste (r = aktueller Eintrag).
fn check_buttons(ui: &mut Ui, ed: &mut Editor, sh: &mut Shared, btn: f32, id: u64, r: usize) {
    let p = style::pal();
    if icon_btn(ui, &mut sh.icons, ic::TEXT, p.text, false, false, btn, "Eintrag bearbeiten (oder auf den Text tippen)").clicked() {
        ed.edit_cell(id, r, 1);
    }
    let h = (btn - 8.0).max(30.0);
    let rows = dims(&ed.board, id).map(|d| d.0).unwrap_or(1);
    if style::chip(ui, "Abhaken", false, h).on_hover_text("Aktuellen Eintrag abhaken oder wieder öffnen (oder aufs Kästchen tippen)").clicked() {
        ed.board.toggle_check(id, r);
        ed.board.invalidate();
    }
    if style::chip(ui, "+ Eintrag", false, h).on_hover_text("Neuen Eintrag unter dem aktuellen einfügen").clicked() {
        ed.next_entry(id, r);
    }
    if rows > 1 && style::chip(ui, "− Eintrag", false, h).on_hover_text("Aktuellen Eintrag entfernen").clicked() && ed.board.remove_row(id, r) {
        ed.xs.table.cell = Some((id, r.min(rows - 2), 1));
    }
}

/// Hinweis im Popover der Checkliste.
pub(super) fn check_options(ui: &mut Ui) {
    ui.label(egui::RichText::new("Tippe aufs Blatt für eine neue Liste und schreib los. Enter beginnt den nächsten Eintrag, ein Tipp aufs Kästchen hakt ab.").size(12.0).color(c(style::pal().dim)));
}

/// Optionen des Werkzeugs: Zeilen und Spalten.
pub(super) fn options(ui: &mut Ui, ed: &mut Editor) {
    style::caption(ui, "Größe");
    ui.horizontal(|ui| {
        ui.label("Zeilen");
        ui.add(egui::DragValue::new(&mut ed.xs.table.rows).range(1..=50));
        ui.add_space(12.0);
        ui.label("Spalten");
        ui.add(egui::DragValue::new(&mut ed.xs.table.cols).range(1..=20));
    });
    ui.label(egui::RichText::new("Tippe auf das Blatt, um die Tabelle zu setzen. Tippe dann in eine Zelle, um sie zu beschriften.").size(12.0).color(c(style::pal().dim)));
}

#[cfg(test)]
mod tests {
    use crate::ui::editor::clip::tests::editor;

    #[test]
    fn zelle_bearbeiten_und_zeilen() {
        let mut ed = editor(false);
        let id = ed.board.add_table(10.0, 10.0, 2, 2).unwrap();
        ed.board.set_tool(owndraw_core::board::SELECT);
        ed.board.select_only(id);
        ed.edit_cell(id, 1, 0);
        ed.text.as_mut().unwrap().text = "Hallo".into();
        ed.finish_text();
        assert!(ed.text.is_none());
        assert_eq!(super::cell_at(&ed.board, 12.0, 12.0).map(|x| x.0), Some(id));
        match &ed.board.items.iter().find(|i| i.id == id).unwrap().kind {
            owndraw_core::item::Kind::Table(t) => assert_eq!(t.cell(1, 0), "Hallo"),
            _ => panic!(),
        }
        assert_eq!(ed.sel_table(), Some((id, 1, 0)));
    }

    #[test]
    fn checkliste_schreiben_abhaken_naechster() {
        use owndraw_core::item::{Item, Kind};
        let mut ed = editor(false);
        ed.place_checklist(10.0, 10.0);
        let id = ed.board.sel[0];
        assert!(ed.board.is_checklist(id));
        assert_eq!(ed.text.as_ref().and_then(|t| t.cell), Some((id, 0, 1)));
        ed.text.as_mut().unwrap().text = "Milch".into();
        ed.finish_text();
        ed.next_entry(id, 0);
        ed.text.as_mut().unwrap().text = "Brot".into();
        ed.finish_text();
        ed.check_tap(id, 0, 0, false);
        let get = |ed: &crate::ui::editor::Editor| match &ed.board.items.iter().find(|i| i.id == id).unwrap().kind {
            Kind::Table(t) => t.clone(),
            _ => panic!(),
        };
        let t = get(&ed);
        assert_eq!((t.rows(), t.cell(0, 1), t.cell(1, 1)), (2, "Milch", "Brot"));
        assert_eq!(t.ck, vec![true, false]);
        // Spalten lassen sich bei Checklisten nicht ändern
        assert!(!ed.board.add_col(id, 1));
        // JSON-Rundreise behält die Häkchen
        let it = ed.board.items.iter().find(|i| i.id == id).unwrap();
        let back = Item::from_json(&it.json()).unwrap();
        match back.kind {
            Kind::Table(b) => assert_eq!(b.ck, vec![true, false]),
            _ => panic!(),
        }
        ed.board.undo();
        assert_eq!(get(&ed).ck, vec![false, false]);
    }
}
