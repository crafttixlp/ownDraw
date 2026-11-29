//! Gliederung als Text und AutoAbstract (Zusammenfassung aus Überschriften und den ersten Absätzen).

use super::lists;
use super::model::*;

/// Gliederung als eingerückter Text: je Überschrift bis `max_level` eine Zeile, Einzug zwei Leerzeichen je Ebene.
pub fn outline_text(doc: &Doc, max_level: u8) -> String {
    let mut out = String::new();
    for (_, lv, t) in lists::headings(doc) {
        if lv <= max_level.max(1) && !t.is_empty() {
            out.push_str(&"  ".repeat(lv.saturating_sub(1) as usize));
            out.push_str(&t);
            out.push('\n');
        }
    }
    out
}

/// Neues Dokument mit den Überschriften bis `levels` Ebenen und je Überschrift höchstens `paras` folgenden Textabsätzen
/// (bis zur nächsten Überschrift beliebiger Ebene). Vorlagen und Einstellungen bleiben; Absätze vor der ersten
/// Überschrift gelten als Einleitung und zählen zur Ebene 0 (werden mit `paras` Absätzen übernommen).
pub fn auto_abstract(doc: &Doc, levels: u8, paras: usize) -> Doc {
    let levels = levels.clamp(1, 10);
    let mut out = doc.clone();
    out.revs.clear();
    out.comments.clear();
    out.versions.clear();
    let mut keep: Vec<Block> = Vec::new();
    let mut taken = 0usize;
    let mut cur_ok = true;
    for blk in &doc.body().blocks {
        let lv = match blk {
            Block::Para(p) => doc.styles.para_fmt(p).outline_level.min(10),
            _ => 0,
        };
        if lv > 0 {
            taken = 0;
            cur_ok = lv <= levels;
            if cur_ok {
                keep.push(blk.clone());
            }
            continue;
        }
        let empty = matches!(blk, Block::Para(p) if p.len() == 0);
        if cur_ok && taken < paras && !empty && matches!(blk, Block::Para(_)) {
            taken += 1;
            keep.push(blk.clone());
        }
    }
    let st = out.story_mut(BODY);
    st.blocks = keep;
    st.fix();
    out.gc();
    out.repair();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit;

    fn demo() -> Doc {
        let mut d = crate::ownwrite::io::text::import_text("Einleitung\nKapitel A\nA eins\nA zwei\nUnter A\nU eins\nKapitel B\nB eins");
        for (b, s) in [(1, "Überschrift 1"), (4, "Überschrift 2"), (6, "Überschrift 1")] {
            edit::set_para_style(&mut d, Pos::body(b, 0), Pos::body(b, 0), s);
        }
        d
    }

    #[test]
    fn gliederung_eingerueckt() {
        let d = demo();
        assert_eq!(outline_text(&d, 9), "Kapitel A\n  Unter A\nKapitel B\n");
        assert_eq!(outline_text(&d, 1), "Kapitel A\nKapitel B\n");
        assert_eq!(outline_text(&Doc::default(), 3), "");
    }

    #[test]
    fn auto_abstract_ebenen_und_absaetze() {
        let d = demo();
        let a = auto_abstract(&d, 1, 1);
        let t: Vec<String> = a.body().blocks.iter().filter_map(|b| b.as_para().map(|p| p.text())).collect();
        assert_eq!(t, vec!["Einleitung", "Kapitel A", "A eins", "Kapitel B", "B eins"]);
        let a = auto_abstract(&d, 2, 0);
        let t: Vec<String> = a.body().blocks.iter().filter_map(|b| b.as_para().map(|p| p.text())).collect();
        assert_eq!(t, vec!["Kapitel A", "Unter A", "Kapitel B"]);
        let a = auto_abstract(&d, 9, 99);
        assert_eq!(a.body().blocks.len(), d.body().blocks.len());
        // leeres Dokument und Grenzwerte
        let e = auto_abstract(&Doc::default(), 0, 0);
        assert!(!e.body().blocks.is_empty());
    }
}
