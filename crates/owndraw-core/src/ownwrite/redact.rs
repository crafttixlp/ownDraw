//! Schwärzen: Text in einer Kopie des Dokuments unwiederbringlich durch Blöcke (█) ersetzen.
//! Die Kopie enthält danach keinen der geschwärzten Texte mehr (auch nicht in Kommentaren oder Dokumenteigenschaften).

use super::find::{find_all, FindOpts};
use super::model::*;

/// Das Schwärzzeichen.
pub const BLOCK: char = '█';

/// Ersetzt jedes Zeichen im Bereich durch █ (Formatierung bleibt, Objekte bleiben stehen). Bereiche in einer
/// Story; ungültige Positionen werden begrenzt. Liefert die Zahl geschwärzter Zeichen.
pub fn redact_range(doc: &mut Doc, a: Pos, b: Pos) -> usize {
    if a.s != b.s {
        return 0;
    }
    let (a, b) = ordered(a, b);
    let mut n = 0;
    let Some(st) = doc.stories.get_mut(&a.s) else { return 0 };
    let last = st.blocks.len().saturating_sub(1);
    for k in a.b..=b.b.min(last) {
        let Some(p) = st.para_mut(k) else { continue };
        let len = p.len();
        let lo = if k == a.b { a.o.min(len) } else { 0 };
        let hi = if k == b.b { b.o.min(len) } else { len };
        let mut o = 0usize;
        for r in p.runs.iter_mut() {
            let rl = r.len();
            let (s, e) = (lo.max(o), hi.min(o + rl));
            if s < e && r.a.inl.is_none() {
                let (s, e) = (s - o, e - o);
                let t: String = r.t.chars().enumerate().map(|(i, c)| if i >= s && i < e && !c.is_whitespace() { n += 1; BLOCK } else { c }).collect();
                r.t = t;
            }
            o += rl;
        }
    }
    n
}

/// Schwärzt alle Treffer von `pattern` (Wortliste: ein Wort je Zeile, oder ein regulärer Ausdruck). Liefert die
/// Zahl der Treffer.
pub fn redact_pattern(doc: &mut Doc, pattern: &str, regex: bool, case: bool) -> usize {
    let mut hits = 0;
    let terms: Vec<&str> = if regex { vec![pattern.trim()] } else { pattern.lines().map(str::trim).filter(|s| !s.is_empty()).collect() };
    for t in terms {
        if t.is_empty() {
            continue;
        }
        let o = FindOpts { regex, case, ..FindOpts::default() };
        let mut found = find_all(doc, t, &o);
        // von hinten, damit sich nichts verschiebt (die Länge ändert sich ohnehin nicht)
        found.reverse();
        for (a, b) in found {
            if a != b {
                redact_range(doc, a, b);
                hits += 1;
            }
        }
    }
    hits
}

/// Entfernt, was nach dem Schwärzen nicht mehr im Dokument stehen soll: Kommentare, Versionen, aufgezeichnete
/// Änderungen (angenommen) und persönliche Dokumenteigenschaften.
pub fn scrub(doc: &mut Doc) {
    doc.comments.clear();
    doc.versions.clear();
    for p in doc.stories.values_mut().flat_map(|s| s.blocks.iter_mut()) {
        if let Block::Para(arc) = p {
            if arc.runs.iter().any(|r| r.a.cmt != 0) {
                let q = std::sync::Arc::make_mut(arc);
                for r in q.runs.iter_mut() {
                    r.a.cmt = 0;
                }
            }
        }
    }
    doc.meta.author.clear();
    doc.meta.description.clear();
    doc.meta.keywords.clear();
    doc.meta.custom.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn doc(t: &str) -> Doc {
        let mut d = Doc::default();
        d.stories.get_mut(&BODY).unwrap().blocks = t.split('\n').map(|l| Block::Para(Arc::new(Para::with_text("Textkörper", l)))).collect();
        d
    }

    #[test]
    fn bereich_wird_geschwaerzt() {
        let mut d = doc("Geheim 123 offen");
        let n = redact_range(&mut d, Pos::body(0, 7), Pos::body(0, 10));
        assert_eq!(n, 3);
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().text(), "Geheim ███ offen");
        // Unsinnige Positionen stürzen nicht ab
        assert_eq!(redact_range(&mut d, Pos::body(9, 0), Pos::body(9, 99)), 0);
        assert_eq!(redact_range(&mut d, Pos::new(5, 0, 0), Pos::body(0, 1)), 0);
    }

    #[test]
    fn wortliste_und_regulaer() {
        let mut d = doc("Anna ruft Bob an.\nTelefon 0171-12345");
        assert_eq!(redact_pattern(&mut d, "Anna\nBob", false, false), 2);
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().text(), "████ ruft ███ an.");
        assert_eq!(redact_pattern(&mut d, "[0-9]+", true, false), 2);
        assert!(!d.para(Pos::body(1, 0)).unwrap().text().chars().any(|c| c.is_ascii_digit()));
        assert_eq!(redact_pattern(&mut d, "", false, false), 0);
    }

    #[test]
    fn bereinigen_entfernt_kommentare_und_autor() {
        let mut d = doc("x");
        d.meta.author = "Ich".into();
        d.comments.push(Comment::default());
        scrub(&mut d);
        assert!(d.comments.is_empty() && d.meta.author.is_empty());
    }
}
