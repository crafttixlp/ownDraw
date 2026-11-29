//! Dokumentstatistik (Wörter, Zeichen, Absätze …) für Dokument und Auswahl.

use super::model::*;
use std::collections::BTreeSet;

/// Zählwerte eines Dokuments oder einer Auswahl.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Seiten (füllt der Aufrufer aus dem Satz).
    pub pages: usize,
    pub paras: usize,
    pub words: usize,
    /// Zeichen mit / ohne Leerzeichen.
    pub chars: usize,
    pub chars_no_spaces: usize,
    pub tables: usize,
    pub images: usize,
    /// Andere Objekte (Formen, Diagramme, Formeln, Zeichnungen, Textrahmen).
    pub objects: usize,
    pub notes: usize,
    pub comments: usize,
}

/// Laufende Zählung samt Merkzettel gegen Mehrfachzählung.
struct Count<'a> {
    doc: &'a Doc,
    st: Stats,
    seen: BTreeSet<u32>,
    cmts: BTreeSet<u32>,
}

impl Count<'_> {
    /// Zählt die Zeichen `from..to` eines Absatzes (samt der Rahmen und Noten, die darin verankert sind).
    fn para_part(&mut self, p: &Para, from: usize, to: usize) {
        let mut text = String::new();
        let mut o = 0;
        for r in &p.runs {
            let n = r.len();
            let (lo, hi) = (from.max(o), to.min(o + n));
            let run_start = o;
            o += n;
            if lo >= hi {
                continue;
            }
            if r.a.cmt != 0 {
                self.cmts.insert(r.a.cmt);
            }
            match &r.a.inl {
                Some(inl) => self.inline(inl),
                None => text.extend(r.t.chars().skip(lo - run_start).take(hi - lo)),
            }
        }
        for ch in text.chars() {
            self.st.chars += 1;
            if !ch.is_whitespace() {
                self.st.chars_no_spaces += 1;
            }
        }
        self.st.words += text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    }

    fn inline(&mut self, i: &Inline) {
        let doc = self.doc;
        match i {
            Inline::Frame(id) => {
                if let Some(f) = doc.frames.get(id) {
                    if matches!(f.kind, FrameKind::Image(_)) {
                        self.st.images += 1;
                    } else {
                        self.st.objects += 1;
                    }
                    if let Some(s) = f.story() {
                        self.story(s);
                    }
                }
            }
            Inline::Note(id) => {
                if let Some(n) = doc.notes.get(id) {
                    self.st.notes += 1;
                    self.story(n.story);
                }
            }
            Inline::Comment(id) => {
                self.cmts.insert(*id);
            }
            _ => {}
        }
    }

    fn table(&mut self, t: &Table) {
        self.st.tables += 1;
        for row in &t.rows {
            for c in row.cells.iter().filter(|c| !c.covered) {
                self.story(c.story);
            }
        }
    }

    fn story(&mut self, s: u32) {
        if !self.seen.insert(s) {
            return;
        }
        let doc = self.doc;
        for blk in &doc.story(s).blocks {
            match blk {
                Block::Para(p) => {
                    self.st.paras += 1;
                    self.para_part(p, 0, p.len());
                }
                Block::Table(t) => self.table(t),
            }
        }
    }
}

/// Statistik des ganzen Dokuments (Haupttext samt Tabellen, Rahmen und Noten; ohne Kopf-/Fußzeilen).
pub fn doc_stats(doc: &Doc) -> Stats {
    let mut c = Count { doc, st: Stats::default(), seen: BTreeSet::new(), cmts: BTreeSet::new() };
    c.story(BODY);
    let mut st = c.st;
    st.comments = doc.comments.len();
    st
}

/// Statistik einer Auswahl `a..b` (gleiche Story); Tabellen, Rahmen und Noten im Bereich zählen ganz mit.
pub fn range_stats(doc: &Doc, a: Pos, b: Pos) -> Stats {
    if a.s != b.s || !doc.stories.contains_key(&a.s) {
        return Stats::default();
    }
    let (a, b) = ordered(doc.clamp(a), doc.clamp(b));
    if a == b {
        return Stats::default();
    }
    let mut c = Count { doc, st: Stats::default(), seen: BTreeSet::from([a.s]), cmts: BTreeSet::new() };
    for bi in a.b..=b.b {
        match doc.story(a.s).blocks.get(bi) {
            Some(Block::Para(p)) => {
                let from = if bi == a.b { a.o } else { 0 };
                let to = if bi == b.b { b.o } else { p.len() };
                // ganz eingeschlossene Absätze zählen auch dann, wenn sie leer sind
                if from < to || (bi != a.b && bi != b.b) {
                    c.st.paras += 1;
                    c.para_part(p, from, to);
                }
            }
            Some(Block::Table(t)) => {
                let included = (bi != a.b || a.o == 0) && (bi != b.b || b.o >= 1);
                if included {
                    c.table(t);
                }
            }
            None => {}
        }
    }
    let mut st = c.st;
    st.comments = c.cmts.len();
    st
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::frames::{insert_image, insert_shape, insert_textbox};
    use crate::ownwrite::notes::{add_comment, insert_note};
    use crate::ownwrite::table::{insert_table, tests::check, TableOpts};

    fn doc_with(lines: &[&str]) -> Doc {
        let mut d = Doc::new();
        d.story_mut(BODY).blocks = lines.iter().map(|t| Block::para(Para::with_text("Standard", t))).collect();
        d
    }

    #[test]
    fn woerter_und_zeichen() {
        let d = doc_with(&["Hallo Welt", "  zwei   drei\tvier  ", "", "— - … 42 a-b"]);
        let s = doc_stats(&d);
        assert_eq!(s.paras, 4);
        // Hallo Welt | zwei drei vier | – | 42 a-b  (Striche und Auslassungszeichen sind keine Wörter)
        assert_eq!(s.words, 2 + 3 + 0 + 2);
        assert_eq!(s.chars, 10 + 20 + 0 + 12);
        assert_eq!(s.chars_no_spaces, 9 + 12 + 0 + 8);
        assert_eq!((s.tables, s.images, s.objects, s.notes, s.comments, s.pages), (0, 0, 0, 0, 0, 0));
        let s = doc_stats(&Doc::new());
        assert_eq!((s.paras, s.words, s.chars), (1, 0, 0));
        // Weicher Zeilenumbruch trennt Wörter
        let d = doc_with(&["eins\u{2028}zwei"]);
        assert_eq!(doc_stats(&d).words, 2);
    }

    #[test]
    fn objektzeichen_zaehlen_nicht() {
        let mut d = doc_with(&["Hallo Welt"]);
        insert_note(&mut d, Pos::body(0, 5), false, "");
        let id = insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect);
        insert_image(&mut d, Pos::body(0, 0), "img/x.png", 10.0, 10.0, 100.0);
        let s = doc_stats(&d);
        assert_eq!((s.words, s.chars, s.chars_no_spaces), (2 + 0, 10 + 0, 9), "Noten-Text ist leer");
        assert_eq!((s.notes, s.images, s.objects), (1, 1, 1));
        let _ = id;
        // Ankerzeichen mitten im Wort trennt nicht
        let mut d = doc_with(&["ab"]);
        insert_note(&mut d, Pos::body(0, 1), false, "");
        assert_eq!(doc_stats(&d).words, 1);
    }

    #[test]
    fn zellen_rahmen_und_noten_zaehlen_mit() {
        let mut d = doc_with(&["Haupttext hier"]);
        insert_table(&mut d, Pos::body(0, 0), 2, 2, &TableOpts { header: false, ..Default::default() });
        let cells: Vec<u32> = d.body().table(0).unwrap().rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story)).collect();
        for (i, s) in cells.iter().enumerate() {
            d.story_mut(*s).para_mut(0).unwrap().insert(0, &format!("z{i} wort"), &Attr::default());
        }
        let tb = insert_textbox(&mut d, Pos::body(1, 3), 50.0, 50.0);
        let ts = d.frames[&tb].story().unwrap();
        d.story_mut(ts).para_mut(0).unwrap().insert(0, "im Rahmen drin", &Attr::default());
        let (_, np) = insert_note(&mut d, Pos::body(1, 8), true, "");
        d.story_mut(np.s).para_mut(0).unwrap().insert(0, "Note mit Text", &Attr::default());
        check(&d);
        let s = doc_stats(&d);
        assert_eq!(s.tables, 1);
        assert_eq!(s.words, 2 + 8 + 3 + 3);
        assert_eq!((s.objects, s.notes), (1, 1));
        assert_eq!(s.paras, 1 + 4 + 1 + 1);
        // verbundene Zelle: überdeckte Zellen zählen nicht doppelt
        let mut d2 = d.clone();
        let (r, c) = (2, 2);
        assert!(crate::ownwrite::table::merge_cells(&mut d2, BODY, 0, 0, 0, r - 1, c - 1));
        let s2 = doc_stats(&d2);
        assert_eq!(s2.words, s.words, "Inhalte wandern in die verbundene Zelle");
        check(&d2);
    }

    #[test]
    fn auswahl_statistik() {
        let mut d = doc_with(&["Hallo schöne Welt", "zweiter Absatz", "dritter Absatz hier"]);
        let s = range_stats(&d, Pos::body(0, 6), Pos::body(0, 12));
        assert_eq!((s.paras, s.words, s.chars, s.chars_no_spaces), (1, 1, 6, 6));
        // über Absätze, vertauschte Enden
        let s = range_stats(&d, Pos::body(2, 7), Pos::body(0, 6));
        assert_eq!(s.paras, 3);
        assert_eq!(s.words, 2 + 2 + 1);
        assert_eq!(s.chars, 11 + 14 + 7);
        // leere und ungültige Auswahl
        assert_eq!(range_stats(&d, Pos::body(0, 3), Pos::body(0, 3)), Stats::default());
        assert_eq!(range_stats(&d, Pos::body(0, 0), Pos::new(9, 0, 0)), Stats::default());
        assert_eq!(range_stats(&d, Pos::new(9, 0, 0), Pos::new(9, 0, 1)), Stats::default());
        // über das Ende hinaus wird begrenzt
        let s = range_stats(&d, Pos::body(0, 0), Pos::body(99, 99));
        assert_eq!(s.words, doc_stats(&d).words);
        // Kommentare und Objekte im Bereich
        let c1 = add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 5), "A", "t", "x");
        let _c2 = add_comment(&mut d, Pos::body(2, 0), Pos::body(2, 3), "A", "t", "y");
        let c3 = add_comment(&mut d, Pos::body(1, 1), Pos::body(1, 1), "A", "t", "z");
        let _ = (c1, c3);
        let s = range_stats(&d, Pos::body(0, 0), Pos::body(1, 8));
        assert_eq!(s.comments, 2);
        assert_eq!(doc_stats(&d).comments, 3);
        let id = insert_shape(&mut d, Pos::body(1, 0), ShapeKind::Rect);
        let _ = id;
        insert_image(&mut d, Pos::body(1, 0), "x.png", 5.0, 5.0, 100.0);
        let s = range_stats(&d, Pos::body(1, 0), Pos::body(1, 6));
        assert_eq!((s.objects, s.images), (1, 1));
        let s = range_stats(&d, Pos::body(1, 5), Pos::body(1, 6));
        assert_eq!((s.objects, s.images), (0, 0));
        // Tabelle im Bereich zählt ganz, Tabelle am Rand nur wenn berührt
        let mut d = doc_with(&["vor", "nach"]);
        insert_table(&mut d, Pos::body(1, 0), 1, 2, &TableOpts { header: false, ..Default::default() });
        let cs = d.body().table(1).unwrap().cell(0, 0).unwrap().story;
        d.story_mut(cs).para_mut(0).unwrap().insert(0, "eins zwei", &Attr::default());
        let s = range_stats(&d, Pos::body(0, 1), Pos::body(2, 2));
        assert_eq!((s.tables, s.words, s.paras), (1, 1 + 2 + 1, 1 + 2 + 1));
        let s = range_stats(&d, Pos::body(0, 0), Pos::body(0, 3));
        assert_eq!((s.tables, s.words), (0, 1));
        let s = range_stats(&d, Pos::body(1, 0), Pos::body(1, 1));
        assert_eq!((s.tables, s.words), (1, 2));
        // Auswahl in einer Zelle
        let s = range_stats(&d, Pos::new(cs, 0, 0), Pos::new(cs, 0, 4));
        assert_eq!((s.words, s.chars), (1, 4));
    }

    #[test]
    fn kaputte_dokumente_haengen_nicht() {
        // Rahmen, der sich selbst enthält, und Note, die auf sich zeigt
        let mut d = doc_with(&["x"]);
        let tb = insert_textbox(&mut d, Pos::body(0, 0), 10.0, 10.0);
        let ts = d.frames[&tb].story().unwrap();
        d.story_mut(ts).para_mut(0).unwrap().insert_inline(0, Inline::Frame(tb), &Attr::default());
        let s = doc_stats(&d);
        assert_eq!(s.objects, 2);
        let _ = range_stats(&d, Pos::new(ts, 0, 0), Pos::new(ts, 0, 1));
        // Verweise ins Leere
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Frame(999), &Attr::default());
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Note(999), &Attr::default());
        let _ = doc_stats(&d);
    }
}
