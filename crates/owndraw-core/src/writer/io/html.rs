//! HTML lesen und schreiben (auch Zwischenablage).
//!
//! PLATZHALTER – wird ausgefüllt.
// VORLÄUFIG (bis der Helfer fertig ist)
use super::Images;
use crate::writer::Doc;
pub fn export(_doc: &Doc, _imgs: &Images, _title: &str) -> String { String::new() }
pub fn import(_html: &str) -> (Doc, Images) { (Doc::new(), Images::new()) }
pub fn import_fragment(_html: &str) -> (Doc, Images) { (Doc::new(), Images::new()) }
