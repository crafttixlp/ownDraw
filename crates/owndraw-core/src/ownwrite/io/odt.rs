//! OpenDocument Text (.odt/.ott/.fodt) lesen und schreiben – das OpenDocument-Textformat.
//!
//! * [`import`] liest ein ODT-/OTT-Paket oder eine flache `.fodt`-Datei in das Modell ([`Doc`]).
//! * [`export`] schreibt ein ODF-1.3-Paket (`mimetype` zuerst und unkomprimiert, `META-INF/manifest.xml`, `content.xml`,
//!   `styles.xml`, `meta.xml`, `settings.xml`, `Pictures/…`).
//!
//! Aufbau: `odt_util.rs` (Längen, Farben, Namen), `odt_rprops.rs`/`odt_read.rs`/`odt_rtext.rs` (Lesen),
//! `odt_wstyle.rs`/`odt_write.rs` (Schreiben). Was ODF nicht kennt (Diagramme, Zeichnungen, Formeln, Schriftgrafik,
//! Tabellenvorlagen, Seriendruckdaten …), liegt als JSON in `od:`-Attributen bzw. in `settings.xml` und überlebt so die
//! Rundreise; andere Programme ignorieren es.

use crate::ownwrite::io::Images;
use crate::ownwrite::model::Doc;

#[path = "odt_chart.rs"]
mod chart;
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
    let (mut d, imgs) = read::run(bytes)?;
    super::package::read_extras(bytes, &mut d);
    if is_master(bytes) {
        d.set.master = true;
    }
    Ok((d, imgs))
}

/// Ist die Datei ein OpenDocument-Globaldokument (.odm)? (Medientyp im Paket bzw. in der flachen Datei.)
pub fn is_master(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    head.windows(write::MIME_MASTER.len()).any(|w| w == write::MIME_MASTER.as_bytes())
}

/// Schreibt das Dokument als OpenDocument-Globaldokument (.odm): Teildokumente als verknüpfte Bereiche
/// (`text:section` mit `text:section-source`), ihr zuletzt gelesener Inhalt steht mit darin.
pub fn export_master(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    let mut d = doc.clone();
    d.set.master = true;
    super::package::odt_finish(write::run_as(&d, imgs, write::MIME_MASTER)?, &d)
}

/// Schreibt das Dokument als ODT (ODF 1.3).
pub fn export(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    super::package::odt_finish(write::run(doc, imgs)?, doc)
}

/// Schreibt das Dokument als ODT-Dokumentvorlage (.ott).
pub fn export_template(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    super::package::odt_finish(write::run_as(doc, imgs, write::MIME_TEMPLATE)?, doc)
}

/// Schreibt das Dokument als flaches OpenDocument-XML (.fodt, eine Datei, Bilder eingebettet).
pub fn export_flat(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    write::run_flat(doc, imgs)
}

#[cfg(test)]
#[path = "odt_tests.rs"]
mod tests;
