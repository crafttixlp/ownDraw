//! Übernahme von Textdokumenten der Versionen 4.51–4.53 (`text.json` mit „paras“).
//!
//! PLATZHALTER – wird ausgefüllt.

use crate::writer::model::Doc;
use serde_json::Value;

/// Wandelt ein altes `text.json` in das neue Modell um.
pub fn from_old_json(v: &Value) -> Doc {
    let _ = v;
    Doc::default()
}
