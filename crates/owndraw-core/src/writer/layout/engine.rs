//! Der Satz selbst: Zeilenumbruch, Seitenumbruch, Tabellen, Rahmen, Kopf-/Fußzeilen, Fußnoten, Spalten.
//!
//! PLATZHALTER – wird durch die echte Satzmaschine ersetzt. Liefert vorerst eine leere Seite je Dokument.

use super::*;
use crate::writer::model::Doc;

/// Satzmaschine mit Zwischenspeicher: unveränderte Absätze (gleicher `Arc`, gleiche Breite) werden nicht neu
/// umbrochen. Für jede offene Dokumentansicht eine Instanz behalten.
#[derive(Default)]
pub struct Engine {}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }
    /// Setzt das ganze Dokument.
    pub fn layout(&mut self, doc: &Doc, cx: &Cx) -> Layout {
        let _ = cx;
        let ps = doc.styles.page_or_default(&doc.set.first_page_style);
        let p = &ps.p;
        let body = Rect::new(p.ml, p.mt, p.content_w(), (p.h - p.mt - p.mb).max(36.0));
        let page = Page { w: p.w, h: p.h, style: ps.name.clone(), number: 1, label: "1".into(), left: false, body, cols: vec![body], header: None, footer: None, bg: p.bg, items: Vec::new(), regions: vec![Region { r: body, story: 0, kind: RegionKind::Body { col: 0 }, depth: 0 }], grids: Vec::new() };
        Layout { pages: vec![page], index: Default::default() }.finish()
    }
}

/// Einmaliger Satz ohne Zwischenspeicher (Export, Tests).
pub fn layout(doc: &Doc, cx: &Cx) -> Layout {
    Engine::new().layout(doc, cx)
}
