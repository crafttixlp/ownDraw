//! Lesen und Schreiben von Textdokumenten: eigenes Format (JSON über serde, siehe [`super::Doc::to_json`]),
//! Übernahme alter Dokumente ([`legacy`]) sowie Fremdformate.

pub mod legacy;
pub mod docx;
pub mod html;
pub mod odt;
pub mod rtf;
pub mod text;
pub mod textenc;
pub mod web;

/// Bilddateien eines Dokuments: Dateiname (wie in [`crate::ownwrite::Image::file`]) → Rohdaten (PNG, JPEG …).
pub type Images = std::collections::BTreeMap<String, Vec<u8>>;
