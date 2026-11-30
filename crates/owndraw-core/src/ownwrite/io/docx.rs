//! Word-Dateien (.docx; beim Lesen auch .dotx) lesen und schreiben.
//!
//! * [`import`] liest ein OOXML-Paket in ein [`Doc`] samt Bildern: Formatvorlagen (mit Zuordnung der Word-Namen auf
//!   unsere deutschen Vorlagen), direkte Formatierung, Listen, Tabellen, Rahmen/Bilder, Felder, Fuß-/Endnoten,
//!   Kommentare, Änderungen, Abschnitte (Seitenvorlagen/Spalten), Kopf-/Fußzeilen, Wasserzeichen, Eigenschaften.
//! * [`export`] schreibt ein gültiges Paket (`[Content_Types].xml`, Beziehungen, `document.xml`, `styles.xml`,
//!   `numbering.xml`, `settings.xml`, Noten, Kommentare, Kopf-/Fußzeilen, Medien, `docProps`).
//!
//! Aufbau: `util` (Einheiten, Namen, Formeln), `write` + `wpara` (Schreiben), `read` + `rfields` + `rdraw` (Lesen).
//! Unbekanntes wird beim Lesen übersprungen (Text bleibt erhalten); nichts davon darf abstürzen.

use super::Images;
use crate::ownwrite::model::{Doc, Frame};

mod rdraw;
mod read;
mod rfields;
mod util;
mod wnative;
mod wpara;
mod write;

#[cfg(test)]
mod tests;

/// Liest eine Word-Datei (.docx/.dotx) in ein Textdokument und seine Bilder.
pub fn import(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let (mut d, imgs) = read::import(bytes)?;
    super::package::read_extras(bytes, &mut d);
    Ok((d, imgs))
}

/// Schreibt ein Textdokument als Word-Datei (.docx).
pub fn export(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    super::package::docx_finish(write::export(doc, imgs)?, doc)
}

/// Schreibt ein Textdokument als Word-Dokumentvorlage (.dotx).
pub fn export_template(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    super::package::docx_finish(write::export_template(doc, imgs)?, doc)
}

/// Schreibt ein Textdokument als Word-Datei mit Makros (`.docm`, `template` = Vorlage `.dotm`). Ein Makroteil aus einer
/// geöffneten Datei bleibt unverändert erhalten; ohne Makroteil entsteht eine makrofreie Datei dieses Typs.
pub fn export_macro(doc: &Doc, imgs: &Images, template: bool) -> Result<Vec<u8>, String> {
    let base = if template { export_template(doc, imgs)? } else { export(doc, imgs)? };
    super::package::macro_finish(base, doc, template)
}

/// Zeichnet ein Objekt ohne Bilddatei (Diagramm, Formel, Zeichnung, Schriftgrafik) als PNG für den Export.
fn object_png(doc: &Doc, frame: &Frame, imgs: &Images) -> Option<Vec<u8>> {
    crate::ownwrite::objects::frame_png(doc, frame, 2.0, imgs)
}
