//! Markdown und reinen Text lesen und schreiben.
//!
//! PLATZHALTER – wird ausgefüllt.
// VORLÄUFIG
use super::Images;
use crate::writer::Doc;
pub fn decode_text(bytes: &[u8]) -> String { String::from_utf8_lossy(bytes).into_owned() }
pub fn export_text(_doc: &Doc) -> String { String::new() }
pub fn import_text(_s: &str) -> Doc { Doc::new() }
pub fn export_markdown(_doc: &Doc, _imgs: &Images) -> String { String::new() }
pub fn import_markdown(_md: &str) -> Doc { Doc::new() }
