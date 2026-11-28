//! Rich Text Format lesen und schreiben.
//!
//! PLATZHALTER – wird ausgefüllt.
// VORLÄUFIG
use super::Images;
use crate::writer::Doc;
pub fn export(_doc: &Doc, _imgs: &Images) -> Vec<u8> { Vec::new() }
pub fn import(_bytes: &[u8]) -> Result<(Doc, Images), String> { Err(String::new()) }
