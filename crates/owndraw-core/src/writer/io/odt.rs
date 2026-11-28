//! OpenDocument Text (.odt/.ott/.fodt) lesen und schreiben – das Format von LibreOffice Writer.
//!
//! * [`import`] liest ein ODT-/OTT-Paket oder eine flache `.fodt`-Datei in das Modell ([`Doc`]).
//! * [`export`] schreibt ein ODF-1.3-Paket (`mimetype` zuerst und unkomprimiert, `META-INF/manifest.xml`, `content.xml`,
//!   `styles.xml`, `meta.xml`, `settings.xml`, `Pictures/…`).
//!
//! Aufbau: `odt_util.rs` (Längen, Farben, Namen), `odt_rprops.rs`/`odt_read.rs`/`odt_rtext.rs` (Lesen),
//! `odt_wstyle.rs`/`odt_write.rs` (Schreiben). Was ODF nicht kennt (Diagramme, Zeichnungen, Formeln, Schriftgrafik,
//! Tabellenvorlagen, Seriendruckdaten …), liegt als JSON in `od:`-Attributen bzw. in `settings.xml` und überlebt so die
//! Rundreise; andere Programme ignorieren es.

use crate::writer::io::Images;
use crate::writer::model::Doc;

#[path = "odt_read.rs"]
mod read;
#[path = "odt_rprops.rs"]
mod rprops;
#[path = "odt_rtext.rs"]
mod rtext;
#[path = "odt_util.rs"]
mod util;
#[path = "odt_write.rs"]
mod write;
#[path = "odt_wstyle.rs"]
mod wstyle;

/// Liest ODT/OTT (ZIP-Paket) oder FODT (flaches XML).
pub fn import(bytes: &[u8]) -> Result<(Doc, Images), String> {
    read::run(bytes)
}

/// Schreibt das Dokument als ODT (ODF 1.3).
pub fn export(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    write::run(doc, imgs)
}

#[cfg(test)]
#[path = "odt_tests.rs"]
mod tests;
