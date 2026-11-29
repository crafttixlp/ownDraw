//! Benutzerdaten (für Absender-Felder) und automatische Beschriftung neuer Objekte.

use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{caption, width};
use crate::app::Shared;
use owndraw_core::ownwrite::fields::SENDER_PARTS;
use owndraw_core::ownwrite::{frames, Block, FrameKind};
use serde_json::{json, Value};

const USER_KEY: &str = "writer_user";
const AUTOCAP_KEY: &str = "writer_autocaption";

/// Benutzerdaten aus den Einstellungen: (Schlüssel aus [`SENDER_PARTS`], Wert).
pub fn user_data(sh: &Shared) -> Vec<(String, String)> {
    let v = sh.settings.extra.get(USER_KEY);
    SENDER_PARTS.iter().filter_map(|(k, _)| v.and_then(|v| v.get(*k)).and_then(Value::as_str).map(|s| (k.to_string(), s.to_string()))).collect()
}

/// Dialog „Benutzerdaten“: Name, Anschrift und Kontakt für Absender-Felder.
pub struct UserDataDlg {
    vals: Vec<String>,
}

impl UserDataDlg {
    pub fn new(w: &Writer) -> UserDataDlg {
        let vals = SENDER_PARTS.iter().map(|(k, _)| w.user.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or_default()).collect();
        UserDataDlg { vals }
    }
}

impl Dialog for UserDataDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-userdata", "Benutzerdaten").width(width(ctx, 480.0)).enter_ok(false).show(ctx, |ui| {
            widgets::group(ui, "Angaben zur Person", |ui| {
                // „Name“ ergibt sich aus Vor- und Nachname, wenn er leer bleibt
                for (i, (k, label)) in SENDER_PARTS.iter().enumerate() {
                    let hint = if *k == "name" { "leer = Vorname Nachname" } else { "" };
                    widgets::row(ui, label, |ui| widgets::text(ui, &mut self.vals[i], hint));
                }
            });
            caption(ui, "Diese Angaben zeigen die Felder „Absender“ (Einfügen ▸ Feldbefehl ▸ Weitere Felder ▸ Dokument). Sie gelten für alle Dokumente auf diesem Gerät.");
        });
        match r {
            Done::Ok => {
                let mut m = serde_json::Map::new();
                for ((k, _), v) in SENDER_PARTS.iter().zip(&self.vals) {
                    if !v.trim().is_empty() {
                        m.insert(k.to_string(), json!(v.trim()));
                    }
                }
                sh.settings.extra.insert(USER_KEY.into(), Value::Object(m));
                let _ = sh.settings.save(&*sh.platform);
                w.user = user_data(sh);
                w.relayout();
                sh.toast("Benutzerdaten gespeichert");
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Automatische Beschriftung

/// Objektarten der automatischen Beschriftung: (Schlüssel, Name, Standardkategorie).
pub const AUTO_KINDS: [(&str, &str, &str); 4] = [("image", "Bild", "Abbildung"), ("table", "Tabelle", "Tabelle"), ("chart", "Diagramm", "Abbildung"), ("formula", "Formel", "Text")];

/// Einstellung je Objektart: (an, Kategorie, oberhalb).
#[derive(Clone, Debug, PartialEq)]
pub struct AutoCap {
    pub on: bool,
    pub cat: String,
    pub above: bool,
}

fn auto_load(sh: &Shared) -> Vec<AutoCap> {
    let v = sh.settings.extra.get(AUTOCAP_KEY);
    AUTO_KINDS
        .iter()
        .map(|(k, _, cat)| {
            let e = v.and_then(|v| v.get(*k));
            AutoCap {
                on: e.and_then(|e| e.get("on")).and_then(Value::as_bool).unwrap_or(false),
                cat: e.and_then(|e| e.get("cat")).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(*cat).to_string(),
                above: e.and_then(|e| e.get("above")).and_then(Value::as_bool).unwrap_or(*k == "table"),
            }
        })
        .collect()
}

/// Objektart eines Rahmens (Index in [`AUTO_KINDS`]).
fn frame_kind(k: &FrameKind) -> Option<usize> {
    match k {
        FrameKind::Image(_) => Some(0),
        FrameKind::Chart { .. } => Some(2),
        FrameKind::Formula { .. } => Some(3),
        _ => None,
    }
}

/// Beschriftet neu eingefügte Bilder, Tabellen, Diagramme und Formeln, wenn das eingeschaltet ist (jedes Bild aufgerufen).
pub fn auto_caption(w: &mut Writer, sh: &mut Shared) {
    let next = w.d.next_id;
    let seen = match w.ac_seen {
        // erster Aufruf, nach Rückgängig/Wiederherstellen: vorhandene Objekte nicht beschriften
        None | Some(u32::MAX) => {
            w.ac_seen = Some(next);
            return;
        }
        Some(s) => s,
    };
    if next <= seen {
        w.ac_seen = Some(next);
        return;
    }
    w.ac_seen = Some(next);
    if w.read_only() || !w.redo.is_empty() {
        return;
    }
    let cfg = auto_load(sh);
    if !cfg.iter().any(|c| c.on) {
        return;
    }
    let mut todo_f: Vec<(u32, usize)> = w.d.frames.iter().filter(|(id, _)| **id > seen).filter_map(|(id, f)| frame_kind(&f.kind).map(|k| (*id, k))).filter(|(_, k)| cfg[*k].on).collect();
    // Rahmen in neuen Beschriftungsrahmen (schon beschriftet) überspringen
    todo_f.retain(|(id, _)| !w.d.frames.values().any(|f| f.story().is_some_and(|s| s > seen && w.d.story(s).blocks.iter().any(|b| b.as_para().is_some_and(|p| p.inlines().iter().any(|(_, i)| matches!(i, owndraw_core::ownwrite::Inline::Frame(x) if x == id)))))));
    let mut todo_t: Vec<(u32, usize)> = Vec::new();
    if cfg[1].on {
        for (s, st) in &w.d.stories {
            for (b, blk) in st.blocks.iter().enumerate() {
                if let Block::Table(t) = blk {
                    if t.rows.first().and_then(|r| r.cells.first()).is_some_and(|c| c.story > seen) {
                        todo_t.push((*s, b));
                    }
                }
            }
        }
    }
    if todo_f.is_empty() && todo_t.is_empty() {
        return;
    }
    let now = sh.now;
    let (cur, anchor) = (w.cur, w.anchor);
    let sel = w.frame;
    w.apply(now, |d| {
        for (id, k) in &todo_f {
            let c = &cfg[*k];
            let _ = frames::add_caption(d, *id, c.cat.trim(), "", c.above);
        }
        // von hinten, damit die Blocknummern stimmen
        for (s, b) in todo_t.iter().rev() {
            let c = &cfg[1];
            let _ = frames::add_table_caption(d, *s, *b, c.cat.trim(), "", c.above);
        }
    });
    w.cur = w.d.clamp(cur);
    w.anchor = w.d.clamp(anchor);
    if sel.is_some_and(|id| w.d.frames.contains_key(&id)) {
        w.frame = sel;
    }
    w.ac_seen = Some(w.d.next_id);
}

/// Dialog „Automatische Beschriftung“.
pub struct AutoCaptionDlg {
    cfg: Vec<AutoCap>,
    sel: usize,
    cats: Vec<String>,
}

impl AutoCaptionDlg {
    pub fn new(w: &Writer, sh: &Shared) -> AutoCaptionDlg {
        let mut cats: Vec<String> = ["Abbildung", "Tabelle", "Text", "Zeichnung"].iter().map(|s| s.to_string()).collect();
        for d in &w.d.set.seq {
            if !cats.contains(&d.cat) {
                cats.push(d.cat.clone());
            }
        }
        AutoCaptionDlg { cfg: auto_load(sh), sel: 0, cats }
    }
}

impl Dialog for AutoCaptionDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-autocap", "Automatische Beschriftung").width(width(ctx, 520.0)).show(ctx, |ui| {
            widgets::group(ui, "Beim Einfügen beschriften", |ui| {
                for (i, (_, name, _)) in AUTO_KINDS.iter().enumerate() {
                    ui.horizontal(|ui| {
                        widgets::check(ui, &mut self.cfg[i].on, name);
                        if ui.selectable_label(self.sel == i, "Einstellen …").clicked() {
                            self.sel = i;
                        }
                    });
                }
            });
            let i = self.sel.min(AUTO_KINDS.len() - 1);
            widgets::group(ui, &format!("Beschriftung für {}", AUTO_KINDS[i].1), |ui| {
                let c = &mut self.cfg[i];
                widgets::row(ui, "Kategorie", |ui| widgets::combo_edit(ui, "w-autocap-cat", &mut c.cat, &self.cats, 200.0));
                widgets::row(ui, "Position", |ui| widgets::seg(ui, &mut c.above, &[(true, "Oberhalb"), (false, "Unterhalb")]));
            });
            caption(ui, "Zählart und Kapitelnummer der Kategorie stellst du unter Einfügen ▸ Beschriftung ein. Die Einstellung gilt auf diesem Gerät für alle Dokumente.");
        });
        match r {
            Done::Ok => {
                let mut m = serde_json::Map::new();
                for ((k, _, _), c) in AUTO_KINDS.iter().zip(&self.cfg) {
                    m.insert(k.to_string(), json!({ "on": c.on, "cat": c.cat.trim(), "above": c.above }));
                }
                sh.settings.extra.insert(AUTOCAP_KEY.into(), Value::Object(m));
                let _ = sh.settings.save(&*sh.platform);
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
    use crate::ui::ownwrite::demo;
    use owndraw_core::ownwrite::{notes, table, Field, Inline};

    fn app() -> (tempfile::TempDir, crate::app::App) {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        (dir, app)
    }

    fn seqs(w: &Writer) -> usize {
        notes::inlines_in_order(&w.d).into_iter().filter(|(_, i)| matches!(i, Inline::Field(Field::Seq { .. }))).count()
    }

    #[test]
    fn automatische_beschriftung_neuer_tabellen() {
        let (_dir, mut app) = app();
        let sh = &mut app.sh;
        let mut w = Writer::open(demo::sample(true), None);
        sh.settings.extra.insert(AUTOCAP_KEY.into(), json!({ "image": { "on": true, "cat": "Abbildung", "above": false }, "table": { "on": true, "cat": "Tabelle", "above": true } }));
        auto_caption(&mut w, sh);
        let before = seqs(&w);
        let at = w.cur;
        w.apply(1.0, |d| table::insert_table(d, at, 2, 2, &table::TableOpts::default()));
        auto_caption(&mut w, sh);
        assert_eq!(seqs(&w), before + 1);
        // nichts Neues: keine weitere Beschriftung
        auto_caption(&mut w, sh);
        assert_eq!(seqs(&w), before + 1);
        // ausgeschaltet: neue Tabelle bleibt ohne Beschriftung
        sh.settings.extra.insert(AUTOCAP_KEY.into(), json!({}));
        let at = w.cur;
        w.apply(2.0, |d| table::insert_table(d, at, 2, 2, &table::TableOpts::default()));
        auto_caption(&mut w, sh);
        assert_eq!(seqs(&w), before + 1);
    }

    #[test]
    fn benutzerdaten_lesen() {
        let (_dir, mut app) = app();
        let sh = &mut app.sh;
        sh.settings.extra.insert(USER_KEY.into(), json!({ "vorname": "Max", "ort": "Bonn", "unbekannt": "x" }));
        let u = user_data(sh);
        assert!(u.contains(&("vorname".to_string(), "Max".to_string())) && u.contains(&("ort".to_string(), "Bonn".to_string())));
        assert_eq!(u.len(), 2);
    }
}
