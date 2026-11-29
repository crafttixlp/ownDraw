//! Listen: Aufzählung/Nummerierung ein/aus, Ebene ändern, neu beginnen; Gliederung (Überschriftenebenen, Kapitel
//! verschieben, Überschriftenliste für den Navigator).

use super::edit::deep_paras;
use super::model::*;
use super::nav;

/// Wirksame Listenvorlage (aus Absatzvorlage und direkter Formatierung, nicht leer) und Ebene des Absatzes.
pub fn list_of(doc: &Doc, pos: Pos) -> Option<(String, u8)> {
    let p = doc.para(nav::fix_pos(doc, pos))?;
    let list = doc.styles.para_fmt(p).list;
    (!list.is_empty()).then(|| (list, p.level.min(9)))
}

/// Setzt die Liste aller berührten Absätze bzw. entfernt sie, wenn alle schon genau diese Liste haben. Entfernen
/// überschreibt auch eine Liste aus der Absatzvorlage (`list = Some("")`). Unbekannte Listenvorlagen: nichts.
pub fn toggle_list(doc: &mut Doc, a: Pos, b: Pos, style: &str) {
    if doc.styles.list_style(style).is_none() {
        return;
    }
    let parts = deep_paras(doc, a, b);
    let all = !parts.is_empty() && parts.iter().all(|&(s, k, _, _)| doc.story(s).para(k).is_some_and(|p| doc.styles.para_fmt(p).list == style));
    for (s, k, _, _) in parts {
        let style_list = doc.story(s).para(k).map(|p| doc.styles.para_style_fmt(&p.style).list).unwrap_or_default();
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        if all {
            p.p.list = if style_list.is_empty() { None } else { Some(String::new()) };
            p.no_num = false;
        } else {
            p.p.list = if style_list == style { None } else { Some(style.to_string()) };
        }
    }
}

/// Ändert die Listenebene aller berührten Listenabsätze um `delta` (begrenzt auf 0..=9).
pub fn set_level(doc: &mut Doc, a: Pos, b: Pos, delta: i32) {
    for (s, k, _, _) in deep_paras(doc, a, b) {
        if !doc.story(s).para(k).is_some_and(|p| !doc.styles.para_fmt(p).list.is_empty()) {
            continue;
        }
        if let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) {
            p.level = (p.level as i32 + delta).clamp(0, 9) as u8;
        }
    }
}

/// Nummerierung am Absatz neu beginnen: `None` = mit dem Startwert der Listenebene, `Some(n)` = mit `n`,
/// `Some(0)` = fortlaufend (Neubeginn aufheben).
pub fn restart(doc: &mut Doc, pos: Pos, value: Option<u32>) {
    let p = nav::fix_pos(doc, pos);
    if !doc.stories.contains_key(&p.s) {
        return;
    }
    let v = match value {
        Some(v) => v,
        None => list_of(doc, p).and_then(|(l, lv)| doc.styles.list_style(&l).map(|ls| ls.level(lv).start)).unwrap_or(1).max(1),
    };
    if let Some(q) = doc.stories.get_mut(&p.s).and_then(|st| st.para_mut(p.b)) {
        q.restart = v;
    }
}

/// Schaltet „Listeneintrag ohne Nummer“ um.
pub fn toggle_no_num(doc: &mut Doc, pos: Pos) {
    let p = nav::fix_pos(doc, pos);
    if let Some(q) = doc.stories.get_mut(&p.s).and_then(|st| st.para_mut(p.b)) {
        q.no_num = !q.no_num;
    }
}

/// Gliederungsebene eines Absatzes (0 = Textkörper).
fn level_of(doc: &Doc, p: &Para) -> u8 {
    doc.styles.para_fmt(p).outline_level.min(10)
}

/// Stuft Überschriften um `delta` Ebenen herab (+) bzw. herauf (−) über die Vorlagen „Überschrift 1–10“;
/// Absätze ohne Gliederungsebene bleiben unverändert.
pub fn shift_outline(doc: &mut Doc, a: Pos, b: Pos, delta: i32) {
    for (s, k, _, _) in deep_paras(doc, a, b) {
        let Some(p) = doc.story(s).para(k) else { continue };
        let lv = level_of(doc, p);
        if lv == 0 {
            continue;
        }
        let nl = (lv as i32 + delta).clamp(1, 10) as u8;
        let name = format!("Überschrift {nl}");
        let known = doc.styles.para_style(&name).is_some();
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        if p.p.outline_level.is_some() {
            p.p.outline_level = Some(nl);
        }
        if known {
            p.style = name;
        } else {
            p.p.outline_level = Some(nl);
        }
        p.level = nl - 1;
    }
}

/// Alle Überschriften des Haupttexts: (Block, Ebene, Text ohne Objekte).
pub fn headings(doc: &Doc) -> Vec<(usize, u8, String)> {
    let mut v = Vec::new();
    for (b, blk) in doc.body().blocks.iter().enumerate() {
        if let Block::Para(p) = blk {
            let lv = level_of(doc, p);
            if lv > 0 {
                v.push((b, lv, p.text().chars().filter(|c| *c != OBJ).collect::<String>().trim().to_string()));
            }
        }
    }
    v
}

/// Ende (exklusiv) des Kapitels, das bei `b` mit Ebene `lv` beginnt: nächste Überschrift mit Ebene ≤ `lv`
/// (`with_sub`) bzw. nächste Überschrift überhaupt.
fn chapter_end(levels: &[u8], b: usize, lv: u8, with_sub: bool) -> usize {
    (b + 1..levels.len()).find(|&i| levels[i] > 0 && (!with_sub || levels[i] <= lv)).unwrap_or(levels.len())
}

/// Verschiebt das Kapitel, dessen Überschrift Block `b` des Haupttexts ist, samt Text (und mit `with_sub` samt
/// Unterkapiteln) vor das vorige (`dir < 0`) bzw. hinter das nächste Kapitel gleicher Ebene. Liefert den neuen
/// Blockindex der Überschrift; `None`, wenn es kein solches Nachbarkapitel gibt.
pub fn move_chapter(doc: &mut Doc, b: usize, dir: i32, with_sub: bool) -> Option<usize> {
    let st = doc.body();
    let levels: Vec<u8> = st.blocks.iter().map(|blk| blk.as_para().map(|p| level_of(doc, p)).unwrap_or(0)).collect();
    let lv = *levels.get(b)?;
    if lv == 0 || dir == 0 {
        return None;
    }
    let e = chapter_end(&levels, b, lv, with_sub);
    let mut v = st.blocks.clone();
    let seg: Vec<Block> = v.drain(b..e).collect();
    let n = seg.len();
    let at = if dir < 0 {
        // voriges Kapitel gleicher Ebene; eine höhere Ebene davor sperrt
        let p = (0..b).rev().find(|&i| levels[i] > 0 && levels[i] <= lv)?;
        if levels[p] != lv {
            return None;
        }
        p
    } else {
        let q = (b + 1..levels.len()).find(|&i| levels[i] > 0 && levels[i] <= lv)?;
        if levels[q] != lv {
            return None;
        }
        let qe = chapter_end(&levels, q, lv, true);
        qe - n
    };
    v.splice(at..at, seg);
    let body = doc.stories.get_mut(&BODY)?;
    body.blocks = v;
    body.fix();
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit::tests::{check, doc_of, table_at};
    use crate::ownwrite::style::{LIST_BULLET, LIST_NUMBER};

    #[test]
    fn liste_umschalten() {
        let mut d = doc_of(&["a", "b", "c"]);
        let c = table_at(&mut d, BODY, 1, 1, 1);
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(2, 0), LIST_BULLET);
        assert_eq!(list_of(&d, Pos::body(0, 0)), Some((LIST_BULLET.to_string(), 0)));
        assert_eq!(list_of(&d, Pos::new(c[0], 0, 0)), Some((LIST_BULLET.to_string(), 0)));
        assert_eq!(list_of(&d, Pos::body(3, 0)), None);
        // nicht alle → setzen
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(3, 0), LIST_BULLET);
        assert!(list_of(&d, Pos::body(3, 0)).is_some());
        // alle → entfernen
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(3, 0), LIST_BULLET);
        assert!((0..4).all(|b| list_of(&d, Pos::body(b, 0)).is_none()));
        // andere Liste ersetzt
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), LIST_BULLET);
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), LIST_NUMBER);
        assert_eq!(list_of(&d, Pos::body(0, 0)).unwrap().0, LIST_NUMBER);
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), "Gibt es nicht");
        assert_eq!(list_of(&d, Pos::body(0, 0)).unwrap().0, LIST_NUMBER);
        check(&d);
    }

    #[test]
    fn liste_aus_vorlage_entfernen() {
        let mut d = doc_of(&["a"]);
        d.styles.para.iter_mut().find(|s| s.name == "Liste").unwrap().p.list = Some(LIST_NUMBER.into());
        d.story_mut(BODY).para_mut(0).unwrap().style = "Liste".into();
        assert!(list_of(&d, Pos::body(0, 0)).is_some());
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), LIST_NUMBER);
        assert_eq!(d.story(BODY).para(0).unwrap().p.list, Some(String::new()));
        assert!(list_of(&d, Pos::body(0, 0)).is_none());
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), LIST_NUMBER);
        assert_eq!(d.story(BODY).para(0).unwrap().p.list, None);
        assert!(list_of(&d, Pos::body(0, 0)).is_some());
    }

    #[test]
    fn ebenen_neubeginn_ohne_nummer() {
        let mut d = doc_of(&["a", "b"]);
        toggle_list(&mut d, Pos::body(0, 0), Pos::body(0, 0), LIST_NUMBER);
        set_level(&mut d, Pos::body(0, 0), Pos::body(1, 1), 3);
        assert_eq!(list_of(&d, Pos::body(0, 0)), Some((LIST_NUMBER.to_string(), 3)));
        assert_eq!(d.story(BODY).para(1).unwrap().level, 0, "kein Listenabsatz");
        set_level(&mut d, Pos::body(0, 0), Pos::body(0, 0), 20);
        assert_eq!(list_of(&d, Pos::body(0, 0)).unwrap().1, 9);
        set_level(&mut d, Pos::body(0, 0), Pos::body(0, 0), -20);
        assert_eq!(list_of(&d, Pos::body(0, 0)).unwrap().1, 0);
        restart(&mut d, Pos::body(0, 0), None);
        assert_eq!(d.story(BODY).para(0).unwrap().restart, 1);
        restart(&mut d, Pos::body(0, 0), Some(5));
        assert_eq!(d.story(BODY).para(0).unwrap().restart, 5);
        restart(&mut d, Pos::body(0, 0), Some(0));
        assert_eq!(d.story(BODY).para(0).unwrap().restart, 0);
        toggle_no_num(&mut d, Pos::body(0, 0));
        assert!(d.story(BODY).para(0).unwrap().no_num);
        toggle_no_num(&mut d, Pos::body(0, 0));
        assert!(!d.story(BODY).para(0).unwrap().no_num);
        restart(&mut d, Pos::new(42, 0, 0), None);
        toggle_no_num(&mut d, Pos::new(42, 0, 0));
        assert!(!d.stories.contains_key(&42));
        check(&d);
    }

    fn doc_kapitel() -> Doc {
        // 0 H1 A, 1 t, 2 H2 A.1, 3 t, 4 H1 B, 5 t, 6 H1 C
        let mut d = doc_of(&["A", "ta", "A.1", "ta1", "B", "tb", "C"]);
        for (b, l) in [(0, 1), (2, 2), (4, 1), (6, 1)] {
            crate::ownwrite::edit::set_para_style(&mut d, Pos::body(b, 0), Pos::body(b, 0), &format!("Überschrift {l}"));
        }
        d
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.body().blocks.iter().map(|b| b.as_para().map(Para::text).unwrap_or_default()).collect()
    }

    #[test]
    fn gliederung() {
        let mut d = doc_kapitel();
        assert_eq!(headings(&d), vec![(0, 1, "A".into()), (2, 2, "A.1".into()), (4, 1, "B".into()), (6, 1, "C".into())]);
        shift_outline(&mut d, Pos::body(0, 0), Pos::body(3, 0), 1);
        assert_eq!(headings(&d).iter().map(|h| h.1).collect::<Vec<_>>(), vec![2, 3, 1, 1]);
        assert_eq!(d.body().para(2).unwrap().level, 2);
        shift_outline(&mut d, Pos::body(0, 0), Pos::body(3, 0), -5);
        assert_eq!(headings(&d).iter().map(|h| h.1).collect::<Vec<_>>(), vec![1, 1, 1, 1]);
        assert_eq!(d.body().para(1).unwrap().style, "Standard");
        check(&d);
    }

    #[test]
    fn kapitel_verschieben() {
        let mut d = doc_kapitel();
        // B nach oben (vor A, samt Unterkapiteln von A dahinter)
        assert_eq!(move_chapter(&mut d, 4, -1, true), Some(0));
        assert_eq!(texts(&d), vec!["B", "tb", "A", "ta", "A.1", "ta1", "C"]);
        // A nach unten hinter C
        assert_eq!(move_chapter(&mut d, 2, 1, true), Some(3));
        assert_eq!(texts(&d), vec!["B", "tb", "C", "A", "ta", "A.1", "ta1"]);
        // letzte Kapitel: nach unten geht nicht
        assert_eq!(move_chapter(&mut d, 3, 1, true), None);
        // Unterkapitel kann nicht aus dem Elternkapitel heraus
        assert_eq!(move_chapter(&mut d, 5, -1, true), None);
        // ohne Unterkapitel: A ohne A.1 vor C
        assert_eq!(move_chapter(&mut d, 3, -1, false), Some(2));
        assert_eq!(texts(&d), vec!["B", "tb", "A", "ta", "C", "A.1", "ta1"]);
        assert_eq!(move_chapter(&mut d, 1, -1, true), None);
        assert_eq!(move_chapter(&mut d, 99, -1, true), None);
        check(&d);
    }

    #[test]
    fn kapitel_mit_tabelle_am_ende() {
        let mut d = doc_of(&["A", "B", "tb"]);
        crate::ownwrite::edit::set_para_style(&mut d, Pos::body(0, 0), Pos::body(1, 0), "Überschrift 1");
        table_at(&mut d, BODY, 1, 1, 1);
        // A, T, B, tb → B nach oben
        assert_eq!(move_chapter(&mut d, 2, -1, true), Some(0));
        check(&d);
        assert_eq!(texts(&d)[..3], ["B".to_string(), "tb".to_string(), "A".to_string()]);
        assert!(d.body().blocks[3].is_table());
    }
}
