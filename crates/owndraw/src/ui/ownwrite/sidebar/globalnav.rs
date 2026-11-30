//! Navigator, Globalansicht eines Globaldokuments: Teildokumente, Texte und Verzeichnisse in Reihenfolge; Einfügen
//! (Datei, neues Dokument, Text, Verzeichnis), Bearbeiten, Aktualisieren, Verschieben, Löschen.

use super::super::files::Pick;
use super::super::globaldok::{self, PickR1};
use super::super::{widgets, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::FileKind;
use crate::style::{self, c, fs, pal, sp};
use owndraw_core::ownwrite::master::{self, EntryKind};
use owndraw_core::ownwrite::{index, IndexDef, Pos, BODY};

/// Zustand der Globalansicht.
#[derive(Default)]
pub struct State {
    /// Benutzer hat auf die Inhaltsansicht umgeschaltet.
    pub content: bool,
    /// Gewählter Eintrag.
    pub sel: Option<usize>,
}

/// Zeigt die Globalansicht, wenn das Dokument ein Globaldokument ist. `true` = der übliche Navigator entfällt.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) -> bool {
    if !w.d.set.master && master::sub_count(&w.d) == 0 {
        return false;
    }
    let p = pal();
    let mut content = w.side.global.content;
    ui.horizontal(|ui| {
        if ui.selectable_label(!content, "Globalansicht").on_hover_text("Teildokumente, Texte und Verzeichnisse").clicked() {
            content = false;
        }
        if ui.selectable_label(content, "Inhaltsansicht").on_hover_text("Überschriften, Tabellen, Bilder …").clicked() {
            content = true;
        }
    });
    w.side.global.content = content;
    if content {
        return false;
    }
    let es = master::entries(&w.d);
    let mut sel = w.side.global.sel.filter(|i| *i < es.len());
    let ro = w.read_only();
    ui.add_space(sp::XS);
    for (i, e) in es.iter().enumerate() {
        let kind = match e.kind {
            EntryKind::Sub => "Teildokument",
            EntryKind::Text => "Text",
            EntryKind::Index => "Verzeichnis",
        };
        let label = egui::RichText::new(format!("{kind}: {}", e.name)).size(fs::BODY);
        let r = ui.selectable_label(sel == Some(i), label);
        let r = if e.kind == EntryKind::Sub { r.on_hover_text(&e.link) } else { r };
        if r.clicked() {
            sel = Some(i);
            w.goto(Pos::new(BODY, e.first, 0));
        }
        if r.double_clicked() && e.kind == EntryKind::Sub {
            sh.reqs.push(Req::OpenFile(globaldok::resolve_link(w, &e.link)));
        }
    }
    w.side.global.sel = sel;
    ui.add_space(sp::S);
    let at = sel.and_then(|i| es.get(i)).map(|e| e.first).unwrap_or(w.d.body().blocks.len());
    let cur = sel.and_then(|i| es.get(i)).cloned();
    ui.label(egui::RichText::new("Einfügen (vor dem gewählten Eintrag)").size(fs::SMALL).color(c(p.dim)));
    ui.add_enabled_ui(!ro, |ui| {
        ui.horizontal_wrapped(|ui| {
            if style::plain_btn(ui, "Datei …", 28.0).clicked() {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R1(PickR1::MasterInsert(at))), kinds: vec![FileKind::TextDoc, FileKind::Any] });
            }
            if style::plain_btn(ui, "Neues Dokument …", 28.0).clicked() {
                sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R1(PickR1::MasterNew(at))), name: "Teildokument.odt".into(), kind: FileKind::Any });
            }
            if style::plain_btn(ui, "Text", 28.0).clicked() {
                let pos = w.apply(sh.now, |d| master::insert_text(d, at));
                w.set_cur(pos, false);
                w.refocus = true;
            }
            if style::plain_btn(ui, "Verzeichnis", 28.0).clicked() {
                let lay = w.layout().clone();
                w.apply(sh.now, |d| {
                    let pos = master::insert_text(d, at);
                    index::insert_index(d, pos, IndexDef::default(), &lay)
                });
            }
        });
    });
    ui.add_space(sp::XS);
    ui.horizontal_wrapped(|ui| {
        let sub = cur.as_ref().is_some_and(|e| e.kind == EntryKind::Sub);
        if ui.add_enabled_ui(sub, |ui| style::plain_btn(ui, "Bearbeiten", 28.0)).inner.on_hover_text("Teildokument öffnen; danach hier „Aktualisieren“").clicked() {
            if let Some(e) = &cur {
                sh.reqs.push(Req::OpenFile(globaldok::resolve_link(w, &e.link)));
            }
        }
        if ui.add_enabled_ui(sub && !ro, |ui| style::plain_btn(ui, "Aktualisieren", 28.0)).inner.clicked() {
            if let Some(e) = &cur {
                match super::super::files::update_section_link(w, sh, e.sec) {
                    Ok(()) => sh.toast("Teildokument aktualisiert"),
                    Err(err) => sh.toast_for(&err, 4.0),
                }
            }
        }
        if ui.add_enabled_ui(!ro, |ui| style::plain_btn(ui, "Alle aktualisieren", 28.0)).inner.clicked() {
            let (ok, errs) = globaldok::update_subs(w, sh);
            sh.toast(&if errs.is_empty() { format!("{ok} Teildokumente aktualisiert") } else { format!("{ok} aktualisiert, {} nicht lesbar", errs.len()) });
        }
    });
    ui.horizontal_wrapped(|ui| {
        let i = sel.unwrap_or(usize::MAX);
        let can = sel.is_some() && !ro;
        if ui.add_enabled_ui(can && i > 0, |ui| style::plain_btn(ui, "Nach oben", 28.0)).inner.clicked() {
            w.prot_ok = true;
            if w.apply(sh.now, |d| master::move_entry(d, i, true)) {
                w.side.global.sel = Some(i - 1);
            }
        }
        if ui.add_enabled_ui(can && i + 1 < es.len(), |ui| style::plain_btn(ui, "Nach unten", 28.0)).inner.clicked() {
            w.prot_ok = true;
            if w.apply(sh.now, |d| master::move_entry(d, i, false)) {
                w.side.global.sel = Some(i + 1);
            }
        }
        if ui.add_enabled_ui(can, |ui| style::plain_btn(ui, "Löschen", 28.0)).inner.on_hover_text("Eintrag aus dem Globaldokument entfernen (die Datei bleibt)").clicked() {
            w.prot_ok = true;
            w.apply(sh.now, |d| master::delete_entry(d, i));
            w.side.global.sel = None;
        }
    });
    widgets::hint(ui, "Teildokumente sind schreibgeschützte, verknüpfte Bereiche. Doppelklick öffnet die Datei zum Bearbeiten. Datei ▸ Senden erzeugt Globaldokumente und führt sie wieder zusammen.");
    true
}
