//! Sprache je Textstelle eines Dokuments: Zeichenformat des Absatzes (Vorlage, Zeichenvorlage, direkte
//! Formatierung), ersatzweise die Dokumentsprache.

use super::Scope;
use crate::ownwrite::model::{Doc, Pos};

/// Sprachbereiche eines Absatzes mit der Kennung als Text: `(Start, Ende, Kennung)`; leere Kennung = ohne Sprache.
pub fn para_tags(doc: &Doc, pos: Pos) -> Vec<(usize, usize, String)> {
    let Some(p) = doc.para(pos) else { return Vec::new() };
    let base = doc.styles.para_style_char(&p.style);
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut o = 0;
    for r in &p.runs {
        let n = r.len();
        if n == 0 {
            continue;
        }
        let mut f = base.clone();
        doc.styles.char_over(&mut f, &r.a);
        let tag = if f.lang.trim().is_empty() { doc.set.lang.clone() } else { f.lang.clone() };
        match out.last_mut() {
            Some(l) if l.2 == tag && l.1 == o => l.1 = o + n,
            _ => out.push((o, o + n, tag)),
        }
        o += n;
    }
    out
}

/// Sprachkennung des Zeichens `pos.o` (am Absatzende des letzten) – leer, wenn es keine gibt.
pub fn tag_at(doc: &Doc, pos: Pos) -> String {
    let t = para_tags(doc, pos);
    t.iter().find(|s| pos.o >= s.0 && pos.o < s.1).or(t.last()).map(|s| s.2.clone()).unwrap_or_default()
}

/// Sprachbereiche eines Absatzes: `(Start, Ende, Scope)` in Zeichen, lückenlos und aufsteigend.
pub fn para_scopes(doc: &Doc, pos: Pos) -> Vec<(usize, usize, Scope)> {
    let Some(p) = doc.para(pos) else { return Vec::new() };
    let base = doc.styles.para_style_char(&p.style);
    let mut out: Vec<(usize, usize, Scope)> = Vec::new();
    let mut o = 0;
    for r in &p.runs {
        let n = r.len();
        if n == 0 {
            continue;
        }
        let mut f = base.clone();
        doc.styles.char_over(&mut f, &r.a);
        let tag = if f.lang.trim().is_empty() { doc.set.lang.as_str() } else { f.lang.as_str() };
        let sc = Scope::from_tag(tag);
        match out.last_mut() {
            Some(l) if l.2 == sc && l.1 == o => l.1 = o + n,
            _ => out.push((o, o + n, sc)),
        }
        o += n;
    }
    out
}

/// Scope des Zeichens `i` aus [`para_scopes`]; hinter dem Ende der Bereiche gilt der letzte.
pub fn scope_in(spans: &[(usize, usize, Scope)], i: usize) -> Scope {
    spans.iter().find(|s| i >= s.0 && i < s.1).or(spans.last()).map(|s| s.2).unwrap_or(Scope::Auto)
}

/// Ein kurzer Text, der sich ändert, wenn sich die Sprachbereiche ändern (für Zwischenspeicher).
pub fn signature(spans: &[(usize, usize, Scope)]) -> String {
    spans.iter().map(|(a, b, s)| format!("{a}-{b}{s:?};")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::lang::Lang;
    use crate::ownwrite::model::{Attr, Run};
    use crate::ownwrite::props::CharProps;

    #[test]
    fn sprache_je_textstelle() {
        let mut d = Doc::default();
        d.set.lang = "de-DE".into();
        let pos = Pos::new(crate::ownwrite::BODY, 0, 0);
        let a = Attr { p: CharProps { lang: Some("fr-FR".into()), ..Default::default() }, ..Default::default() };
        let z = Attr { p: CharProps { lang: Some("zxx".into()), ..Default::default() }, ..Default::default() };
        if let Some(p) = d.para_mut(pos) {
            p.runs = vec![Run::new("Haus ", Attr::default()), Run::new("maison ", a), Run::new("xyz", z)];
        }
        let s = para_scopes(&d, pos);
        assert_eq!(s, vec![(0, 5, Scope::Lang(Lang::De)), (5, 12, Scope::Lang(Lang::Fr)), (12, 15, Scope::Skip)]);
        assert_eq!(scope_in(&s, 6), Scope::Lang(Lang::Fr));
        assert_eq!(scope_in(&s, 99), Scope::Skip);
        assert_eq!(scope_in(&[], 0), Scope::Auto);
        assert!(!signature(&s).is_empty());
        // ohne Dokumentsprache: automatisch
        d.set.lang.clear();
        assert_eq!(para_scopes(&d, pos)[0].2, Scope::Auto);
        // Position ohne Absatz
        assert!(para_scopes(&d, Pos::new(crate::ownwrite::BODY, 99, 0)).is_empty());
        assert_eq!(tag_at(&d, Pos::new(crate::ownwrite::BODY, 0, 7)), "fr-FR");
        assert_eq!(tag_at(&d, Pos::new(crate::ownwrite::BODY, 99, 0)), "");
    }
}
