//! Symbolleisten anpassen: Knöpfe je Leiste aus- und einblenden (gespeichert in den Einstellungen).

use super::*;
use crate::ui::ownwrite::toolbar;

pub struct CustomizeDlg {
    bars: Vec<(&'static str, &'static str, Vec<(String, String)>)>,
    sel: usize,
}

impl Default for CustomizeDlg {
    fn default() -> Self {
        CustomizeDlg { bars: toolbar::bar_list(), sel: 0 }
    }
}

impl Dialog for CustomizeDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut changed = false;
        let done = widgets::Dlg::new("w-customize", "Symbolleisten anpassen").width(help_width(ctx, 520.0)).ok("").cancel("Schließen").extra(&["Alle einblenden"]).show(ctx, |ui| {
            let names: Vec<String> = self.bars.iter().map(|b| b.1.to_string()).collect();
            let mut cur = names.get(self.sel).cloned().unwrap_or_default();
            widgets::row(ui, "Leiste", |ui| widgets::combo_str(ui, "w-customize-bar", &mut cur, &names, 260.0));
            self.sel = names.iter().position(|n| *n == cur).unwrap_or(0);
            if let Some((id, _, items)) = self.bars.get(self.sel) {
                dim(ui, "Ausgeblendete Knöpfe erscheinen nicht in der Leiste; die Befehle bleiben in den Menüs.");
                egui::ScrollArea::vertical().id_salt("w-customize-list").max_height(320.0).show(ui, |ui| {
                    for (key, label) in items {
                        let mut on = !w.opts.hidden(id, key);
                        if widgets::check(ui, &mut on, label) {
                            w.opts.set_hidden(id, key, !on);
                            changed = true;
                        }
                    }
                });
            }
        });
        if let widgets::Done::Extra(_) = done {
            w.opts.hidden_btns.clear();
            changed = true;
        }
        if changed {
            w.opts.save(sh);
        }
        !matches!(done, widgets::Done::Cancel | widgets::Done::Ok)
    }
}
