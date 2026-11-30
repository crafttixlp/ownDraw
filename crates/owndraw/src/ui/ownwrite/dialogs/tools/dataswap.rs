//! Datenbank austauschen: eine andere eingebettete Datenquelle zur aktiven machen und die Seriendruckfelder
//! des Dokuments den Spalten der neuen Quelle zuordnen.

use super::*;
use owndraw_core::ownwrite::merge;

/// Dialog „Datenbank austauschen“.
pub struct DataSwapDlg {
    /// Gewählte Quelle (Nummer in `Doc::data_sources`).
    sel: usize,
    /// Zuordnung: (Feld im Dokument, gewählte Spalte; leer = unverändert).
    map: Vec<(String, String)>,
    /// Quelle, für die `map` aufgebaut wurde.
    built: Option<usize>,
}

impl DataSwapDlg {
    pub fn new(_w: &Writer) -> Self {
        DataSwapDlg { sel: 0, map: Vec::new(), built: None }
    }
}

/// Vorschlag für die Zuordnung der Felder zu den Spalten von `data`.
pub fn suggest(doc: &owndraw_core::ownwrite::Doc, data: &owndraw_core::ownwrite::MergeData) -> Vec<(String, String)> {
    merge::unmatched_fields(doc, data).into_iter().map(|f| {
        let g = merge::guess_column(&data.head, &f);
        (f, g)
    }).collect()
}

/// Name einer Quelle für die Anzeige.
pub fn source_name(d: &owndraw_core::ownwrite::MergeData, n: usize) -> String {
    if d.name.trim().is_empty() {
        format!("Datenquelle {}", n + 1)
    } else {
        d.name.clone()
    }
}

impl Dialog for DataSwapDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let n = w.d.data_sources.len();
        self.sel = self.sel.min(n.saturating_sub(1));
        if n > 0 && self.built != Some(self.sel) {
            self.map = suggest(&w.d, &w.d.data_sources[self.sel]);
            self.built = Some(self.sel);
        }
        let names: Vec<String> = w.d.data_sources.iter().enumerate().map(|(i, d)| format!("{} ({} Datensätze)", source_name(d, i), d.rows.len())).collect();
        let head: Vec<String> = w.d.data_sources.get(self.sel).map(|d| d.head.clone()).unwrap_or_default();
        let active = w.d.merge.as_ref().map(|d| source_name(d, 0)).unwrap_or_else(|| "keine".into());
        let done = widgets::Dlg::new("w-dataswap", "Datenbank austauschen").width(help_width(ctx, 560.0)).ok("Austauschen").ok_enabled(n > 0).extra(&["Quelle hinzufügen …"]).show(ctx, |ui| {
            dim(ui, &format!("Aktive Datenquelle: {active}"));
            if n == 0 {
                widgets::hint(ui, "Es gibt keine weitere Datenquelle. Füge mit „Quelle hinzufügen …“ eine CSV-Datei oder ein Adressbuch (.vcf) hinzu.");
                return;
            }
            widgets::group(ui, "Neue Datenquelle", |ui| {
                widgets::list_box(ui, "dataswap-list", &names, &mut self.sel, 110.0);
            });
            widgets::group(ui, "Felder zuordnen", |ui| {
                if self.map.is_empty() {
                    widgets::hint(ui, "Alle Felder des Dokuments haben eine passende Spalte.");
                }
                for (i, (f, col)) in self.map.iter_mut().enumerate() {
                    widgets::row(ui, f, |ui| {
                        let mut items: Vec<String> = vec![String::new()];
                        items.extend(head.iter().cloned());
                        widgets::combo_str(ui, &format!("dataswap-map-{i}"), col, &items, 200.0);
                    });
                }
                if !self.map.is_empty() {
                    dim(ui, "Leer lässt das Feld unverändert; es bleibt dann in den Serienbriefen leer.");
                }
            });
        });
        match done {
            widgets::Done::Ok => {
                let map: Vec<(String, String)> = self.map.iter().filter(|(_, c)| !c.is_empty()).cloned().collect();
                let sel = self.sel;
                let renamed = w.apply(sh.now, |d| {
                    let k = merge::remap_fields(d, &map);
                    merge::activate_source(d, sel);
                    k
                });
                w.engine.reset();
                w.relayout();
                sh.toast(&format!("Datenquelle getauscht, {renamed} Felder zugeordnet."));
                false
            }
            widgets::Done::Extra(_) => {
                files::pick_data_source(sh, false);
                false
            }
            widgets::Done::Cancel => false,
            widgets::Done::Open => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::MergeData;

    #[test]
    fn zuordnung_schlaegt_passende_spalten_vor() {
        let mut d = owndraw_core::ownwrite::Doc::default();
        d.merge = Some(MergeData { head: vec!["Anrede".into(), "Ort".into()], rows: vec![vec!["Herr".into(), "Köln".into()]], ..Default::default() });
        let new = MergeData { head: vec!["Name".into(), "Wohnort".into()], rows: Vec::new(), ..Default::default() };
        // ohne Felder im Dokument gibt es nichts zuzuordnen
        assert!(suggest(&d, &new).is_empty());
        assert_eq!(source_name(&new, 1), "Datenquelle 2");
    }
}
