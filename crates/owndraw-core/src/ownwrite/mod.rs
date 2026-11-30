//! OwnWrite, die Textverarbeitung von OwnDraw (neu ab 4.54): Dokumentmodell mit Formatvorlagen, Satz mit Seiten, Tabellen,
//! Rahmen, Kopf-/Fußzeilen und Fußnoten, Bearbeitungsfunktionen, Zeichnen/PDF und Dateiformate.
//! Ohne Oberflächen-Abhängigkeit; der Editor liegt in `crates/owndraw/src/ui/ownwrite`.
//!
//! Aufbau siehe `docs/ownwrite.md`.

pub mod access;
pub mod bidi;
pub mod mailout;
pub mod abstracts;
pub mod barcode;
pub mod chart;
pub mod clipart;
pub mod collab;
pub mod gfx;

pub mod qr;
pub mod cond;
pub mod crypt;
pub mod edit;
pub mod fields;
pub mod fill;
pub mod find;
pub mod fonts;
pub mod otl;
pub mod forms;
pub mod frames;
pub mod imgfx;
pub mod index;
pub mod io;
pub mod grammar;
pub mod lang;
pub mod layout;
pub mod lists;
pub mod merge;
pub mod model;
pub mod nav;
pub mod notes;
pub mod numfmt;
pub mod numbering;
pub mod objects;
pub mod pdfout;
pub mod printers;
pub mod userdict;
pub mod printing;
pub mod props;
pub mod redact;
pub mod render;
pub mod bib;
pub mod vcard;
pub mod autotext;
pub mod shapes;
pub mod sheet;
pub mod media;
pub mod richtext;
pub mod stats;
pub mod style;
pub mod styleops;
pub mod table;
pub mod templates;
pub mod thes;
pub mod track;
pub mod master;
pub mod sig;
pub mod xforms;

pub use layout::{Cx, Engine, Layout};
pub use chart::{ChartOpts, DataLabel, LegendPos, Stack};
pub use fill::{Fill, FillImageMode, FillKind, GradKind, HatchKind};
pub use model::*;
pub use props::*;
pub use style::StyleSheet;
