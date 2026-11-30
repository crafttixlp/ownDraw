//! Globaldokument (Masterdokument): Der Haupttext besteht aus Einträgen – Teildokumente (mit einer Datei verknüpfte,
//! schreibgeschützte Bereiche, [`Section::link`]), Texte dazwischen und Verzeichnisse. Der Satz zeigt die Teildokumente
//! als verknüpfte Bereiche; „Aktualisieren“ liest die Datei neu (Oberfläche, `files::update_section_link`).
//!
//! * [`entries`] liefert die Einträge für die Globalansicht des Navigators,
//! * [`insert_sub`], [`insert_text`], [`move_entry`], [`delete_entry`] bearbeiten sie,
//! * [`split`] macht aus einem Dokument ein Globaldokument mit einem Teildokument je Überschrift der Ebene N,
//! * [`merge`] löst alle Verknüpfungen: ein normales Dokument mit dem zuletzt gelesenen Inhalt.

use super::model::*;
use super::props::Anchor;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Art eines Eintrags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// Text im Globaldokument (auch ein nicht verknüpfter Bereich).
    Text,
    /// Teildokument (verknüpfter Bereich).
    Sub,
    /// Verzeichnis.
    Index,
}

/// Eintrag der Globalansicht: zusammenhängende Blöcke des Haupttexts.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: EntryKind,
    /// Bereich (0 = Text ohne Bereich).
    pub sec: u32,
    pub name: String,
    pub link: String,
    /// Erster und letzter Block im Haupttext.
    pub first: usize,
    pub last: usize,
}

fn short(t: &str) -> String {
    let t: String = t.chars().filter(|c| *c != OBJ).collect();
    let t = t.trim();
    if t.is_empty() {
        return "Text".into();
    }
    let mut s: String = t.chars().take(40).collect();
    if t.chars().count() > 40 {
        s.push('…');
    }
    s
}

/// Dateiname ohne Pfad (für Anzeigen).
pub fn file_name(link: &str) -> String {
    link.trim().rsplit(['/', '\\']).next().unwrap_or(link).to_string()
}

/// Einträge des Haupttexts in Reihenfolge.
pub fn entries(doc: &Doc) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for (b, blk) in doc.body().blocks.iter().enumerate() {
        let sec = blk.sec();
        if let Some(e) = out.last_mut() {
            if e.sec == sec {
                e.last = b;
                continue;
            }
        }
        let s = doc.sections.get(&sec).filter(|_| sec != 0);
        let (kind, name, link) = match s {
            Some(s) if s.index.is_some() => (EntryKind::Index, s.index.as_ref().map(|i| i.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| s.name.clone()), String::new()),
            Some(s) if !s.link.trim().is_empty() => (EntryKind::Sub, file_name(&s.link), s.link.clone()),
            Some(s) => (EntryKind::Text, s.name.clone(), String::new()),
            None => (EntryKind::Text, short(&blk.as_para().map(|p| p.text()).unwrap_or_default()), String::new()),
        };
        out.push(Entry { kind, sec, name, link, first: b, last: b });
    }
    out
}

/// Fügt vor Block `at` (= Länge: ans Ende) ein Teildokument ein: Bereich mit Verknüpfung `link`, Inhalt aus `content`,
/// schreibgeschützt. Rückgabe: Bereichsnummer.
pub fn insert_sub(doc: &mut Doc, at: usize, link: &str, content: &Doc) -> u32 {
    let base = {
        let n = file_name(link);
        let n = n.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(n);
        if n.trim().is_empty() { "Teildokument".to_string() } else { n }
    };
    let names: BTreeSet<String> = doc.sections.values().map(|s| s.name.clone()).collect();
    let mut name = base.clone();
    let mut k = 2;
    while names.contains(&name) {
        name = format!("{base} {k}");
        k += 1;
    }
    let id = doc.id();
    doc.sections.insert(id, Section { name, link: link.trim().to_string(), protect: true, ..Default::default() });
    let st = doc.story_mut(BODY);
    let at = at.min(st.blocks.len());
    st.blocks.insert(at, Block::para(Para { sec: id, ..Para::default() }));
    st.fix();
    super::notes::replace_section_content(doc, id, content);
    id
}

/// Fügt vor Block `at` einen leeren Textabsatz (ohne Bereich) ein. Rückgabe: Position zum Weiterschreiben.
pub fn insert_text(doc: &mut Doc, at: usize) -> Pos {
    let st = doc.story_mut(BODY);
    let at = at.min(st.blocks.len());
    st.blocks.insert(at, Block::para(Para::default()));
    st.fix();
    Pos::new(BODY, at, 0)
}

/// Verschiebt Eintrag `i` um eine Stelle nach oben (`up`) bzw. unten. `false`, wenn es keinen Nachbarn gibt.
pub fn move_entry(doc: &mut Doc, i: usize, up: bool) -> bool {
    let es = entries(doc);
    let j = if up { i.checked_sub(1) } else { Some(i + 1) };
    let (Some(j), Some(_)) = (j, es.get(i)) else { return false };
    let Some(_) = es.get(j) else { return false };
    let (a, b) = if i < j { (&es[i], &es[j]) } else { (&es[j], &es[i]) };
    let st = doc.story_mut(BODY);
    if b.last >= st.blocks.len() {
        return false;
    }
    let second: Vec<Block> = st.blocks[b.first..=b.last].to_vec();
    let first: Vec<Block> = st.blocks[a.first..=a.last].to_vec();
    let mut neu = second;
    neu.extend(first);
    st.blocks.splice(a.first..=b.last, neu);
    st.fix();
    true
}

/// Löscht Eintrag `i` samt Inhalt (bei einem Teildokument nur aus dem Globaldokument, die Datei bleibt).
pub fn delete_entry(doc: &mut Doc, i: usize) -> bool {
    let es = entries(doc);
    let Some(e) = es.get(i) else { return false };
    let st = doc.story_mut(BODY);
    if e.last >= st.blocks.len() {
        return false;
    }
    st.blocks.drain(e.first..=e.last);
    if st.blocks.is_empty() {
        st.blocks.push(Block::para(Para::default()));
    }
    st.fix();
    if e.sec != 0 && !doc.stories.values().any(|s| s.blocks.iter().any(|b| b.sec() == e.sec)) {
        doc.sections.remove(&e.sec);
    }
    doc.gc();
    true
}

/// Eintrag, in dem Block `b` liegt.
pub fn entry_of_block(es: &[Entry], b: usize) -> Option<usize> {
    es.iter().position(|e| (e.first..=e.last).contains(&b))
}

fn clear_sec(blk: &mut Block) {
    match blk {
        Block::Para(p) if p.sec != 0 => Arc::make_mut(p).sec = 0,
        Block::Table(t) if t.sec != 0 => Arc::make_mut(t).sec = 0,
        _ => {}
    }
}

/// Teil aus [`split`]: Titel (Überschrift), vorgeschlagener Dateiname und das Teildokument.
#[derive(Clone, Debug)]
pub struct Part {
    pub title: String,
    pub file: String,
    pub doc: Doc,
}

/// Macht aus `doc` ein Globaldokument: Jede Überschrift mit Gliederungsebene 1..=`level` beginnt ein Teildokument
/// (bis zur nächsten solchen Überschrift); Text davor bleibt im Globaldokument. `file(i, titel)` liefert die
/// Verknüpfung des i-ten Teils (ab 0). Ohne passende Überschrift: `None`.
pub fn split(doc: &Doc, level: u8, file: &dyn Fn(usize, &str) -> String) -> Option<(Doc, Vec<Part>)> {
    let level = level.clamp(1, 10);
    let heads: Vec<(usize, String)> = super::lists::headings(doc).into_iter().filter(|(_, lv, _)| *lv <= level).map(|(b, _, t)| (b, t)).collect();
    if heads.is_empty() {
        return None;
    }
    let blocks = &doc.body().blocks;
    let mut parts = Vec::new();
    for (k, (b, title)) in heads.iter().enumerate() {
        let end = heads.get(k + 1).map(|h| h.0).unwrap_or(blocks.len());
        let mut sub = doc.clone();
        sub.set.master = false;
        sub.xforms.clear();
        let mut chunk: Vec<Block> = blocks[*b..end.max(*b + 1).min(blocks.len())].to_vec();
        for blk in &mut chunk {
            clear_sec(blk);
        }
        sub.story_mut(BODY).blocks = chunk;
        sub.frames.retain(|_, f| f.anchor != Anchor::Page);
        sub.sections.clear();
        sub.story_mut(BODY).fix();
        sub.gc();
        sub.meta.title = title.clone();
        let name = file(k, title);
        parts.push(Part { title: title.clone(), file: name, doc: sub });
    }
    let mut m = doc.clone();
    m.set.master = true;
    let pre: Vec<Block> = blocks[..heads[0].0].to_vec();
    m.story_mut(BODY).blocks = pre;
    m.sections.retain(|id, _| m.stories.values().any(|s| s.blocks.iter().any(|b| b.sec() == *id)));
    for p in &parts {
        let at = m.body().blocks.len();
        insert_sub(&mut m, at, &p.file, &p.doc);
    }
    m.story_mut(BODY).fix();
    m.gc();
    Some((m, parts))
}

/// Vorschlag für den Dateinamen eines Teils: „Stamm-01-Titel.odt“ (nur sichere Zeichen).
pub fn part_file(stem: &str, i: usize, title: &str) -> String {
    let safe = |s: &str| -> String { s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect::<String>() };
    let t: String = safe(title).chars().take(30).collect();
    let t = t.trim_matches('_');
    let stem = safe(stem);
    let stem = if stem.trim_matches('_').is_empty() { "Teil".to_string() } else { stem };
    if t.is_empty() { format!("{stem}-{:02}.odt", i + 1) } else { format!("{stem}-{:02}-{t}.odt", i + 1) }
}

/// Löst alle Verknüpfungen: normales Dokument mit dem zuletzt gelesenen Inhalt der Teildokumente.
pub fn merge(doc: &Doc) -> Doc {
    let mut d = doc.clone();
    d.set.master = false;
    let linked: Vec<u32> = d.sections.iter().filter(|(_, s)| !s.link.trim().is_empty()).map(|(id, _)| *id).collect();
    for id in linked {
        super::notes::remove_section(&mut d, id);
    }
    d
}

/// Anzahl der Teildokumente.
pub fn sub_count(doc: &Doc) -> usize {
    entries(doc).iter().filter(|e| e.kind == EntryKind::Sub).count()
}

/// Neues, leeres Globaldokument mit einem Hinweis-Absatz.
pub fn new_document() -> Doc {
    let mut d = Doc::new();
    d.set.master = true;
    d.meta.title = "Globaldokument".into();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_doc(lines: &[(&str, &str)]) -> Doc {
        let mut d = Doc::new();
        let st = d.story_mut(BODY);
        st.blocks.clear();
        for (style, t) in lines {
            let mut p = Para::new(style);
            p.runs = vec![Run::new(t, Attr::default())];
            st.blocks.push(Block::para(p));
        }
        st.fix();
        d
    }

    #[test]
    fn teildokumente_einfuegen_verschieben_loeschen() {
        let mut d = new_document();
        let a = text_doc(&[("Standard", "Kapitel A")]);
        let b = text_doc(&[("Standard", "Kapitel B"), ("Standard", "mehr")]);
        let n = d.body().blocks.len();
        let sa = insert_sub(&mut d, n, "/tmp/a.odt", &a);
        let n = d.body().blocks.len();
        insert_sub(&mut d, n, "/tmp/b.odt", &b);
        let es = entries(&d);
        assert_eq!(es.len(), 3, "{es:?}");
        assert_eq!(es[1].kind, EntryKind::Sub);
        assert_eq!(es[1].name, "a.odt");
        assert!(d.sections[&sa].protect);
        assert!(move_entry(&mut d, 2, true));
        let es = entries(&d);
        assert_eq!(es[1].link, "/tmp/b.odt");
        assert!(!move_entry(&mut d, 0, true));
        assert!(!move_entry(&mut d, 9, false));
        let p = insert_text(&mut d, es[2].first);
        assert_eq!(p.b, es[2].first);
        assert_eq!(entries(&d).len(), 4);
        assert!(delete_entry(&mut d, 1));
        assert!(!d.sections.values().any(|s| s.link == "/tmp/b.odt"));
        assert!(!delete_entry(&mut d, 99));
        for _ in 0..10 {
            delete_entry(&mut d, 0);
        }
        assert_eq!(d.body().blocks.len(), 1);
        let mut d2 = d.clone();
        d2.repair();
        assert_eq!(d2.to_json(), d.to_json());
    }

    #[test]
    fn aufteilen_und_zusammenfuehren() {
        let d = text_doc(&[("Standard", "Vorwort"), ("Überschrift 1", "Eins"), ("Standard", "a"), ("Überschrift 2", "Eins.Eins"), ("Überschrift 1", "Zwei"), ("Standard", "b")]);
        assert!(split(&d, 1, &|i, t| part_file("Buch", i, t)).is_some());
        let (m, parts) = split(&d, 1, &|i, t| part_file("Buch", i, t)).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].file, "Buch-01-Eins.odt");
        assert_eq!(parts[0].doc.body().blocks.len(), 3);
        assert!(m.set.master);
        assert_eq!(sub_count(&m), 2);
        assert_eq!(m.body().blocks.len(), 6);
        let (_, p2) = split(&d, 2, &|i, t| part_file("Buch", i, t)).unwrap();
        assert_eq!(p2.len(), 3);
        assert!(split(&text_doc(&[("Standard", "ohne")]), 1, &|_, _| String::new()).is_none());
        let n = merge(&m);
        assert!(!n.set.master && n.sections.values().all(|s| s.link.is_empty()));
        assert_eq!(n.body().blocks.len(), 6);
        assert_eq!(part_file("", 0, "???"), "Teil-01.odt");
    }
}
