//! Cursorbewegung: Zeichen, Wort, Satz, Absatz, Story; Übergänge zwischen Absätzen, Tabellenzellen und Stories.
//!
//! Der Cursor steht immer in einem Absatz. Tabellen werden zeilenweise Zelle für Zelle durchlaufen (überdeckte Zellen
//! übersprungen); vor der ersten bzw. hinter der letzten Zelle geht es in den Absatz vor bzw. nach der Tabelle in der
//! Elternstory. Am Anfang/Ende einer Wurzel-Story (Haupttext, Kopf-/Fußzeile, Note, Rahmen) bleibt der Cursor stehen.

use super::model::*;

/// Höchste Schachtelungstiefe, die beim Auf- und Absteigen durch Tabellen verfolgt wird (Schutz vor Zyklen).
const DEPTH: usize = 32;

/// Wortzeichen (Doppelklick, Strg+Pfeil, ganze Wörter suchen).
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

/// Zelle einer Tabelle: Story und Block der Tabelle, Zeile, Spalte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRef {
    pub story: u32,
    pub b: usize,
    pub r: usize,
    pub c: usize,
}

/// Zelle, deren Inhalt die Story `s` ist.
pub fn cell_of(doc: &Doc, s: u32) -> Option<CellRef> {
    match doc.owner(s) {
        Owner::Cell { story, b, r, c } => Some(CellRef { story, b, r, c }),
        _ => None,
    }
}

/// Story einer Zelle (nur vorhandene, nicht überdeckte Zellen).
fn cell_story(doc: &Doc, c: &CellRef) -> Option<u32> {
    let cell = doc.table(c.story, c.b)?.cell(c.r, c.c)?;
    (!cell.covered && doc.stories.contains_key(&cell.story)).then_some(cell.story)
}

/// Erste Cursorposition einer Zelle.
pub fn cell_start(doc: &Doc, c: &CellRef) -> Option<Pos> {
    cell_story(doc, c).map(|s| story_start(doc, s))
}

/// Alle Zellen einer Tabelle zeilenweise (Zeile, Spalte).
fn cells_of(t: &Table) -> Vec<(usize, usize)> {
    t.rows.iter().enumerate().flat_map(|(r, row)| (0..row.cells.len()).map(move |c| (r, c))).collect()
}

fn step_cell(doc: &Doc, c: &CellRef, fwd: bool) -> Option<CellRef> {
    let t = doc.table(c.story, c.b)?;
    let all = cells_of(t);
    let i = all.iter().position(|x| *x == (c.r, c.c))?;
    let ok = |&&(r, cc): &&(usize, usize)| cell_story(doc, &CellRef { story: c.story, b: c.b, r, c: cc }).is_some();
    let found = if fwd { all[i + 1..].iter().find(ok) } else { all[..i].iter().rev().find(ok) };
    found.map(|&(r, cc)| CellRef { story: c.story, b: c.b, r, c: cc })
}

/// Nächste Zelle (zeilenweise, überdeckte Zellen übersprungen).
pub fn next_cell(doc: &Doc, c: &CellRef) -> Option<CellRef> {
    step_cell(doc, c, true)
}

/// Vorige Zelle.
pub fn prev_cell(doc: &Doc, c: &CellRef) -> Option<CellRef> {
    step_cell(doc, c, false)
}

fn first_cell(doc: &Doc, s: u32, b: usize) -> Option<u32> {
    let t = doc.table(s, b)?;
    cells_of(t).into_iter().find_map(|(r, c)| cell_story(doc, &CellRef { story: s, b, r, c }))
}

fn last_cell(doc: &Doc, s: u32, b: usize) -> Option<u32> {
    let t = doc.table(s, b)?;
    cells_of(t).into_iter().rev().find_map(|(r, c)| cell_story(doc, &CellRef { story: s, b, r, c }))
}

/// Macht aus einer beliebigen Position eine gültige Cursorposition: begrenzt sie und führt Positionen auf einer
/// Tabelle in die erste Zelle (`o == 0`) bzw. in den Absatz danach (`o >= 1`).
pub fn fix_pos(doc: &Doc, pos: Pos) -> Pos {
    fix_d(doc, pos, 0)
}

fn fix_d(doc: &Doc, pos: Pos, d: usize) -> Pos {
    let p = doc.clamp(pos);
    let st = doc.story(p.s);
    if !st.blocks.get(p.b).is_some_and(Block::is_table) || d > DEPTH {
        return p;
    }
    if p.o == 0 {
        if let Some(cs) = first_cell(doc, p.s, p.b) {
            return fix_d(doc, Pos::new(cs, 0, 0), d + 1);
        }
    }
    if p.b + 1 < st.blocks.len() {
        return fix_d(doc, Pos::new(p.s, p.b + 1, 0), d + 1);
    }
    if p.b > 0 {
        let len = st.blocks[p.b - 1].len();
        return fix_d(doc, Pos::new(p.s, p.b - 1, len), d + 1);
    }
    p
}

/// Erste gültige Cursorposition einer Story (beginnt sie mit einer Tabelle: in deren erster Zelle).
pub fn story_start(doc: &Doc, s: u32) -> Pos {
    fix_pos(doc, Pos::new(s, 0, 0))
}

/// Letzte Cursorposition einer Story.
pub fn story_end(doc: &Doc, s: u32) -> Pos {
    fix_pos(doc, doc.end(s))
}

/// Ein Zeichen weiter (über Absatz-, Zell- und Tabellengrenzen).
pub fn next(doc: &Doc, pos: Pos) -> Pos {
    let p = fix_pos(doc, pos);
    if p.o < doc.story(p.s).blocks.get(p.b).map(Block::len).unwrap_or(0) {
        return Pos::new(p.s, p.b, p.o + 1);
    }
    // am Ende von Block b der Story s
    let (mut s, mut b) = (p.s, p.b);
    for _ in 0..DEPTH {
        if b + 1 < doc.story(s).blocks.len() {
            return fix_pos(doc, Pos::new(s, b + 1, 0));
        }
        match cell_of(doc, s) {
            Some(c) => {
                if let Some(n) = next_cell(doc, &c).and_then(|n| cell_start(doc, &n)) {
                    return n;
                }
                (s, b) = (c.story, c.b);
            }
            None => return p,
        }
    }
    p
}

/// Ein Zeichen zurück.
pub fn prev(doc: &Doc, pos: Pos) -> Pos {
    let p = fix_pos(doc, pos);
    if p.o > 0 {
        return Pos::new(p.s, p.b, p.o - 1);
    }
    // am Anfang von Block b der Story s
    let (mut s, mut b) = (p.s, p.b);
    for _ in 0..DEPTH * 4 {
        if b > 0 {
            match &doc.story(s).blocks[b - 1] {
                Block::Para(q) => return Pos::new(s, b - 1, q.len()),
                Block::Table(_) => match last_cell(doc, s, b - 1) {
                    Some(cs) => return story_end(doc, cs),
                    None => {
                        b -= 1;
                        continue;
                    }
                },
            }
        }
        match cell_of(doc, s) {
            Some(c) => {
                if let Some(pc) = prev_cell(doc, &c).and_then(|x| cell_story(doc, &x)) {
                    return story_end(doc, pc);
                }
                (s, b) = (c.story, c.b);
            }
            None => return p,
        }
    }
    p
}

fn chars_at(doc: &Doc, p: Pos) -> Vec<char> {
    doc.para(p).map(|q| q.text().chars().collect()).unwrap_or_default()
}

/// Wortanfang links im Absatz (ohne Absatzgrenze).
pub(crate) fn word_left_in(ch: &[char], o: usize) -> usize {
    let mut i = o.min(ch.len());
    while i > 0 && ch[i - 1].is_whitespace() {
        i -= 1;
    }
    if i > 0 && is_word(ch[i - 1]) {
        while i > 0 && is_word(ch[i - 1]) {
            i -= 1;
        }
    } else {
        while i > 0 && !is_word(ch[i - 1]) && !ch[i - 1].is_whitespace() {
            i -= 1;
        }
    }
    i
}

/// Anfang des nächsten Worts rechts im Absatz (ohne Absatzgrenze).
pub(crate) fn word_right_in(ch: &[char], o: usize) -> usize {
    let mut i = o.min(ch.len());
    if i < ch.len() && is_word(ch[i]) {
        while i < ch.len() && is_word(ch[i]) {
            i += 1;
        }
    } else {
        while i < ch.len() && !is_word(ch[i]) && !ch[i].is_whitespace() {
            i += 1;
        }
    }
    while i < ch.len() && ch[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Wortweise nach links (Strg+Links); am Absatzanfang ans Ende des vorigen Absatzes.
pub fn word_left(doc: &Doc, pos: Pos) -> Pos {
    let p = fix_pos(doc, pos);
    if p.o == 0 {
        return prev(doc, p);
    }
    Pos::new(p.s, p.b, word_left_in(&chars_at(doc, p), p.o))
}

/// Wortweise nach rechts (Strg+Rechts) an den Anfang des nächsten Worts; am Absatzende in den nächsten Absatz.
pub fn word_right(doc: &Doc, pos: Pos) -> Pos {
    let p = fix_pos(doc, pos);
    let ch = chars_at(doc, p);
    if p.o >= ch.len() {
        return next(doc, p);
    }
    Pos::new(p.s, p.b, word_right_in(&ch, p.o))
}

/// Wort an der Position (Doppelklick). Zwischen Wörtern: das Leer- bzw. Satzzeichen an der Position.
pub fn word_at(doc: &Doc, pos: Pos) -> (Pos, Pos) {
    let p = fix_pos(doc, pos);
    let ch = chars_at(doc, p);
    let w = |i: usize| ch.get(i).copied().is_some_and(is_word);
    let (mut a, mut b) = (p.o, p.o);
    if !w(a) && a > 0 && w(a - 1) {
        a -= 1;
        b = a;
    }
    if w(a) {
        while a > 0 && w(a - 1) {
            a -= 1;
        }
        while w(b) {
            b += 1;
        }
    } else if b < ch.len() {
        let sp = ch[b].is_whitespace();
        while b < ch.len() && !is_word(ch[b]) && ch[b].is_whitespace() == sp {
            b += 1;
        }
        while a > 0 && !is_word(ch[a - 1]) && ch[a - 1].is_whitespace() == sp {
            a -= 1;
        }
    }
    (Pos::new(p.s, p.b, a), Pos::new(p.s, p.b, b))
}

fn is_term(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}

/// Satz an der Position (Dreifachklick): vom Satzanfang bis hinter Satzzeichen und folgende Leerzeichen.
pub fn sentence_at(doc: &Doc, pos: Pos) -> (Pos, Pos) {
    let p = fix_pos(doc, pos);
    let ch = chars_at(doc, p);
    let n = ch.len();
    let o = p.o.min(n);
    // Anfang: hinter dem letzten Satzende vor o (Satzzeichen + Leerraum)
    let mut a = o;
    while a > 0 {
        if ch[a - 1].is_whitespace() || ch[a - 1] == LINE_BREAK {
            let mut j = a - 1;
            while j > 0 && (ch[j - 1].is_whitespace()) {
                j -= 1;
            }
            if j > 0 && is_term(ch[j - 1]) {
                break;
            }
        }
        a -= 1;
    }
    while a < o && ch[a].is_whitespace() {
        a += 1;
    }
    let mut b = o;
    while b < n && !is_term(ch[b]) {
        b += 1;
    }
    while b < n && is_term(ch[b]) {
        b += 1;
    }
    while b < n && ch[b].is_whitespace() {
        b += 1;
    }
    (Pos::new(p.s, p.b, a), Pos::new(p.s, p.b, b))
}

/// Anfang und Ende des Absatzes an der Position.
pub fn para_bounds(doc: &Doc, pos: Pos) -> (Pos, Pos) {
    let p = fix_pos(doc, pos);
    let len = doc.story(p.s).blocks.get(p.b).map(Block::len).unwrap_or(0);
    (Pos::new(p.s, p.b, 0), Pos::new(p.s, p.b, len))
}

/// Kette einer Position nach außen: (Story, Position darin, Zelle (Zeile, Spalte), durch die es hineinging).
fn chain(doc: &Doc, p: Pos) -> Vec<(u32, Pos, Option<(usize, usize)>)> {
    let mut v = vec![(p.s, p, None)];
    let mut s = p.s;
    for _ in 0..DEPTH {
        match cell_of(doc, s) {
            Some(c) if !v.iter().any(|x| x.0 == c.story) => {
                v.push((c.story, Pos::new(c.story, c.b, 0), Some((c.r, c.c))));
                s = c.story;
            }
            _ => break,
        }
    }
    v
}

/// Bringt zwei Positionen in verschiedenen Stories auf die innerste gemeinsame Story (Auswahl mit der Maus über
/// Zell- und Tabellengrenzen): eine Tabelle, in deren Zelle eine Position liegt, wird als Ganzes gewählt
/// (`o` = 0 bzw. 1 je nach Richtung). Liefert (Position zu `a`, Position zu `b`); `None` ohne gemeinsame Story.
pub fn common_story(doc: &Doc, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
    if a.s == b.s {
        return Some((a, b));
    }
    let ca = chain(doc, a);
    let cb = chain(doc, b);
    let (ia, ib) = ca.iter().enumerate().find_map(|(i, x)| cb.iter().position(|y| y.0 == x.0).map(|j| (i, j)))?;
    let (pa, pb) = (ca[ia].1, cb[ib].1);
    let a_first = if ia > 0 && ib > 0 && pa.b == pb.b { ca[ia].2 <= cb[ib].2 } else { (pa.b, pa.o) <= (pb.b, pb.o) };
    let na = if ia > 0 { Pos::new(pa.s, pa.b, if a_first { 0 } else { 1 }) } else { pa };
    let nb = if ib > 0 { Pos::new(pb.s, pb.b, if a_first { 1 } else { 0 }) } else { pb };
    Some((na, nb))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit::tests::{check, doc_of, table_at};

    #[test]
    fn zeichenweise_ueber_absaetze() {
        let d = doc_of(&["ab", "c"]);
        let p = Pos::body(0, 1);
        assert_eq!(next(&d, p), Pos::body(0, 2));
        assert_eq!(next(&d, Pos::body(0, 2)), Pos::body(1, 0));
        assert_eq!(next(&d, Pos::body(1, 1)), Pos::body(1, 1));
        assert_eq!(prev(&d, Pos::body(1, 0)), Pos::body(0, 2));
        assert_eq!(prev(&d, Pos::body(0, 0)), Pos::body(0, 0));
        // unbekannte Story: keine Panik
        assert_eq!(next(&d, Pos::new(99, 5, 5)), Pos::new(99, 0, 0));
        check(&d);
    }

    #[test]
    fn durch_tabelle_und_zurueck() {
        let mut d = doc_of(&["vor", "nach"]);
        let cells = table_at(&mut d, BODY, 1, 2, 2);
        check(&d);
        // vor | Tabelle | nach
        assert_eq!(next(&d, Pos::body(0, 3)), Pos::new(cells[0], 0, 0));
        assert_eq!(next(&d, Pos::new(cells[0], 0, 2)), Pos::new(cells[1], 0, 0));
        assert_eq!(next(&d, Pos::new(cells[1], 0, 2)), Pos::new(cells[2], 0, 0));
        assert_eq!(next(&d, Pos::new(cells[3], 0, 2)), Pos::body(2, 0));
        assert_eq!(prev(&d, Pos::body(2, 0)), Pos::new(cells[3], 0, 2));
        assert_eq!(prev(&d, Pos::new(cells[2], 0, 0)), Pos::new(cells[1], 0, 2));
        assert_eq!(prev(&d, Pos::new(cells[0], 0, 0)), Pos::body(0, 3));
        // ganz durchlaufen und zurück, Anzahl Schritte gleich
        let mut p = story_start(&d, BODY);
        let mut n = 0;
        loop {
            let q = next(&d, p);
            if q == p {
                break;
            }
            p = q;
            n += 1;
        }
        assert_eq!(p, story_end(&d, BODY));
        let mut m = 0;
        loop {
            let q = prev(&d, p);
            if q == p {
                break;
            }
            p = q;
            m += 1;
        }
        assert_eq!((n, m), (3 + 4 * 3 + 1 + 4, 3 + 4 * 3 + 1 + 4));
        assert_eq!(p, Pos::body(0, 0));
    }

    #[test]
    fn tabelle_am_anfang_und_verschachtelt() {
        let mut d = doc_of(&["x"]);
        let outer = table_at(&mut d, BODY, 0, 1, 2);
        let inner = table_at(&mut d, outer[1], 0, 1, 1);
        check(&d);
        assert_eq!(story_start(&d, BODY), Pos::new(outer[0], 0, 0));
        assert_eq!(fix_pos(&d, Pos::body(0, 0)), Pos::new(outer[0], 0, 0));
        assert_eq!(fix_pos(&d, Pos::body(0, 1)), Pos::body(1, 0));
        // Ende Zelle A1 → in die verschachtelte Tabelle in B1
        assert_eq!(next(&d, Pos::new(outer[0], 0, 2)), Pos::new(inner[0], 0, 0));
        // Ende der inneren Zelle → Absatz nach der inneren Tabelle (in B1)
        assert_eq!(next(&d, Pos::new(inner[0], 0, 2)), Pos::new(outer[1], 1, 0));
        assert_eq!(prev(&d, Pos::new(outer[1], 1, 0)), Pos::new(inner[0], 0, 2));
        assert_eq!(prev(&d, Pos::new(inner[0], 0, 0)), Pos::new(outer[0], 0, 2));
        // Anfang der ersten Zelle, Tabelle am Story-Anfang: stehen bleiben
        assert_eq!(prev(&d, Pos::new(outer[0], 0, 0)), Pos::new(outer[0], 0, 0));
        assert_eq!(cell_of(&d, inner[0]), Some(CellRef { story: outer[1], b: 0, r: 0, c: 0 }));
        assert_eq!(cell_of(&d, BODY), None);
    }

    #[test]
    fn ueberdeckte_zellen_ueberspringen() {
        let mut d = doc_of(&["", ""]);
        let c = table_at(&mut d, BODY, 1, 2, 2);
        {
            let t = d.table_mut(BODY, 1).unwrap();
            t.rows[0].cells[0].cs = 2;
            t.rows[0].cells[1].covered = true;
        }
        let a1 = CellRef { story: BODY, b: 1, r: 0, c: 0 };
        let n = next_cell(&d, &a1).unwrap();
        assert_eq!((n.r, n.c), (1, 0));
        assert_eq!(next(&d, Pos::new(c[0], 0, 2)), Pos::new(c[2], 0, 0));
        assert_eq!(prev(&d, Pos::new(c[2], 0, 0)), Pos::new(c[0], 0, 2));
        assert_eq!(prev_cell(&d, &a1), None);
        assert_eq!(cell_start(&d, &CellRef { story: BODY, b: 1, r: 0, c: 1 }), None);
        assert_eq!(cell_start(&d, &CellRef { story: BODY, b: 7, r: 0, c: 0 }), None);
    }

    #[test]
    fn rahmen_ist_wurzel() {
        let mut d = doc_of(&["a"]);
        let fs = crate::ownwrite::edit::tests::frame_at(&mut d, Pos::body(0, 1), "im Rahmen");
        assert_eq!(next(&d, Pos::new(fs, 0, 9)), Pos::new(fs, 0, 9));
        assert_eq!(prev(&d, Pos::new(fs, 0, 0)), Pos::new(fs, 0, 0));
        assert_eq!(common_story(&d, Pos::new(fs, 0, 1), Pos::body(0, 0)), None);
    }

    #[test]
    fn woerter_und_saetze() {
        let d = doc_of(&["Hallo  Welt, wie geht's? Gut.", "zwei"]);
        assert_eq!(word_right(&d, Pos::body(0, 0)), Pos::body(0, 7));
        assert_eq!(word_right(&d, Pos::body(0, 7)), Pos::body(0, 11));
        assert_eq!(word_right(&d, Pos::body(0, 11)), Pos::body(0, 13));
        assert_eq!(word_left(&d, Pos::body(0, 11)), Pos::body(0, 7));
        assert_eq!(word_left(&d, Pos::body(0, 7)), Pos::body(0, 0));
        assert_eq!(word_left(&d, Pos::body(1, 0)), Pos::body(0, 29));
        assert_eq!(word_right(&d, Pos::body(0, 29)), Pos::body(1, 0));
        assert_eq!(word_at(&d, Pos::body(0, 2)), (Pos::body(0, 0), Pos::body(0, 5)));
        assert_eq!(word_at(&d, Pos::body(0, 5)), (Pos::body(0, 0), Pos::body(0, 5)));
        assert_eq!(word_at(&d, Pos::body(0, 6)), (Pos::body(0, 5), Pos::body(0, 7)));
        assert_eq!(word_at(&d, Pos::body(0, 18)), (Pos::body(0, 17), Pos::body(0, 23)));
        assert_eq!(sentence_at(&d, Pos::body(0, 3)), (Pos::body(0, 0), Pos::body(0, 25)));
        assert_eq!(sentence_at(&d, Pos::body(0, 26)), (Pos::body(0, 25), Pos::body(0, 29)));
        assert_eq!(para_bounds(&d, Pos::body(1, 2)), (Pos::body(1, 0), Pos::body(1, 4)));
        assert!(is_word('ä') && is_word('_') && !is_word('-') && !is_word(' '));
    }

    #[test]
    fn gemeinsame_story() {
        let mut d = doc_of(&["vor", "nach"]);
        let c = table_at(&mut d, BODY, 1, 2, 2);
        let inner = table_at(&mut d, c[3], 0, 1, 1);
        // Zelle → Absatz dahinter
        assert_eq!(common_story(&d, Pos::new(c[1], 0, 1), Pos::body(2, 2)), Some((Pos::body(1, 0), Pos::body(2, 2))));
        // Absatz davor → Zelle (rückwärts gezogen)
        assert_eq!(common_story(&d, Pos::new(c[0], 0, 1), Pos::body(0, 1)), Some((Pos::body(1, 1), Pos::body(0, 1))));
        // zwei Zellen derselben Tabelle → Tabelle als Ganzes
        assert_eq!(common_story(&d, Pos::new(c[2], 0, 0), Pos::new(c[0], 0, 0)), Some((Pos::body(1, 1), Pos::body(1, 0))));
        // verschachtelt: innere Zelle ↔ Zelle A1 derselben äußeren Tabelle
        assert_eq!(common_story(&d, Pos::new(inner[0], 0, 0), Pos::body(0, 0)), Some((Pos::body(1, 1), Pos::body(0, 0))));
        // innere Zelle ↔ Absatz hinter der inneren Tabelle in D1
        assert_eq!(common_story(&d, Pos::new(inner[0], 0, 0), Pos::new(c[3], 1, 0)), Some((Pos::new(c[3], 0, 0), Pos::new(c[3], 1, 0))));
        assert_eq!(common_story(&d, Pos::body(0, 1), Pos::body(0, 2)), Some((Pos::body(0, 1), Pos::body(0, 2))));
    }
}
