//! Lesen und Schreiben von Textdokumenten: eigenes Format (JSON über serde, siehe [`super::Doc::to_json`]),
//! Übernahme alter Dokumente ([`legacy`]) sowie Fremdformate.

pub mod legacy;
pub mod pdfin;
pub mod cfb;
pub mod doc97;
pub mod ebook;
pub mod encrypt;
pub mod fremd;
pub mod fremdbau;
pub mod wpd;
pub mod works;
pub mod word2003;
pub mod docx;
pub mod html;
pub mod odt;
pub mod package;
pub mod pptx;
pub mod rtf;
pub mod text;
pub mod textenc;
pub mod web;
pub mod wiki;

/// Bilddateien eines Dokuments: Dateiname (wie in [`crate::ownwrite::Image::file`]) → Rohdaten (PNG, JPEG …).
pub type Images = std::collections::BTreeMap<String, Vec<u8>>;
