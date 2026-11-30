//! Fuß-/Endnoten, Kommentare, Textmarken, Verzeichniseinträge, Bereiche sowie Kopf-/Fußzeilen.

use super::model::*;
use super::props::*;
use super::table::para_pos;
use std::collections::BTreeSet;
use std::sync::Arc;

// ---------------------------------------------------------------- gemeinsame Hilfen

/// Attribute für ein eingefügtes Element an `o`: Zeichenformat des vorigen Zeichens, aber ohne Link, Kommentar und
/// Änderungsmarken.
pub fn anchor_attr(p: &Para, o: usize) -> Attr {
    let a = p.attr_at(o);
    Attr { p: a.p, cs: a.cs, ..Default::default() }
}

/// Fügt ein Element als ein Zeichen bei `pos` ein (liegt `pos` auf einer Tabelle: im nächsten Absatz).
/// Liefert die tatsächliche Position (vor dem Zeichen). Unbekannte Story: `None`.
pub fn put_inline(doc: &mut Doc, pos: Pos, inl: Inline) -> Option<Pos> {
    if !doc.stories.contains_key(&pos.s) {
        return None;
    }
    let pos = para_pos(doc, pos);
    let p = doc.para_mut(pos)?;
    let a = anchor_attr(p, pos.o);
    p.insert_inline(pos.o, inl, &a);
    Some(pos)
}

/// Alle eingebetteten Elemente des Dokuments in Lesereihenfolge (Position vor dem Zeichen).
pub fn inlines_in_order(doc: &Doc) -> Vec<(Pos, Inline)> {
    let mut v = Vec::new();
    for (s, b) in doc.reading_order() {
        if let Some(p) = doc.story(s).para(b) {
            for (o, i) in p.inlines() {
                v.push((Pos::new(s, b, o), i.clone()));
            }
        }
    }
    v
}

/// Erste Position (Lesereihenfolge) eines Elements, das `pred` erfüllt.
pub fn find_inline(doc: &Doc, pred: &dyn Fn(&Inline) -> bool) -> Option<Pos> {
    for (s, b) in doc.reading_order() {
        if let Some(p) = doc.story(s).para(b) {
            if let Some((o, _)) = p.inlines().into_iter().find(|(_, i)| pred(i)) {
                return Some(Pos::new(s, b, o));
            }
        }
    }
    None
}

/// Ändert alle Absätze (aller Stories), die `pred` erfüllen; andere Absätze bleiben unberührt (und damit mit
/// Rückgängig-Ständen geteilt).
pub fn edit_paras_where(doc: &mut Doc, pred: &dyn Fn(&Para) -> bool, f: &mut dyn FnMut(&mut Para)) {
    for st in doc.stories.values_mut() {
        for blk in &mut st.blocks {
            if let Block::Para(p) = blk {
                if pred(p) {
                    f(Arc::make_mut(p));
                }
            }
        }
    }
}

/// Ändert alle Tabellen (aller Stories), die `pred` erfüllen.
pub fn edit_tables_where(doc: &mut Doc, pred: &dyn Fn(&Table) -> bool, f: &mut dyn FnMut(&mut Table)) {
    for st in doc.stories.values_mut() {
        for blk in &mut st.blocks {
            if let Block::Table(t) = blk {
                if pred(t) {
                    f(Arc::make_mut(t));
                }
            }
        }
    }
}

/// Entfernt das Element-Zeichen an `pos` (liefert, ob dort eins war).
fn remove_char(doc: &mut Doc, pos: Pos) -> bool {
    match doc.para_mut(pos) {
        Some(p) if p.inline_at(pos.o).is_some() => {
            p.delete(pos.o, pos.o + 1);
            true
        }
        _ => false,
    }
}

/// Entfernt alle Elemente, die `pred` erfüllen, aus den Absätzen (Liefert die Anzahl).
fn remove_inlines(doc: &mut Doc, pred: &dyn Fn(&Inline) -> bool) -> usize {
    let mut n = 0;
    edit_paras_where(doc, &|p| p.runs.iter().any(|r| r.a.inl.as_ref().is_some_and(pred)), &mut |p| {
        let mut o = 0;
        let mut cut = Vec::new();
        for r in &p.runs {
            if r.a.inl.as_ref().is_some_and(pred) {
                cut.push(o);
            }
            o += r.len();
        }
        for o in cut.into_iter().rev() {
            p.delete(o, o + 1);
            n += 1;
        }
    });
    n
}

// ---------------------------------------------------------------- Fuß- und Endnoten

/// Fügt eine Fuß-/Endnote bei `pos` ein (Ankerzeichen + Story mit der Absatzvorlage der Noteneinstellungen).
/// Rückgabe: ID und Cursorposition in der Note. In Noten selbst sind keine Noten möglich (dann `(0, pos)`).
pub fn insert_note(doc: &mut Doc, pos: Pos, end: bool, label: &str) -> (u32, Pos) {
    if !doc.stories.contains_key(&pos.s) || matches!(doc.root_owner(pos.s).1, Owner::Note(_)) {
        return (0, pos);
    }
    let style = if end { doc.set.endnotes.para_style.clone() } else { doc.set.footnotes.para_style.clone() };
    let id = doc.id();
    let story = doc.new_story(&style);
    if put_inline(doc, pos, Inline::Note(id)).is_none() {
        doc.stories.remove(&story);
        return (0, pos);
    }
    doc.notes.insert(id, Note { end, story, label: label.to_string() });
    (id, Pos::new(story, 0, 0))
}

/// Position des Ankerzeichens einer Note.
pub fn note_anchor(doc: &Doc, id: u32) -> Option<Pos> {
    find_inline(doc, &|i| matches!(i, Inline::Note(x) if *x == id))
}

/// Entfernt Note und Ankerzeichen; Rückgabe: Position des Ankers.
pub fn remove_note(doc: &mut Doc, id: u32) -> Option<Pos> {
    if !doc.notes.contains_key(&id) {
        return None;
    }
    let pos = note_anchor(doc, id);
    if let Some(p) = pos {
        remove_char(doc, p);
    }
    doc.notes.remove(&id);
    doc.gc();
    pos
}

/// Wandelt Fußnote ↔ Endnote um (Absatzvorlagen im Notentext ziehen mit).
pub fn convert_note(doc: &mut Doc, id: u32, end: bool) {
    let Some(n) = doc.notes.get(&id).cloned() else { return };
    if n.end == end {
        return;
    }
    let (from, to) = if end { (doc.set.footnotes.para_style.clone(), doc.set.endnotes.para_style.clone()) } else { (doc.set.endnotes.para_style.clone(), doc.set.footnotes.para_style.clone()) };
    if let Some(m) = doc.notes.get_mut(&id) {
        m.end = end;
    }
    if let Some(st) = doc.stories.get_mut(&n.story) {
        for b in 0..st.blocks.len() {
            if let Some(p) = st.para_mut(b) {
                if p.style == from {
                    p.style = to.clone();
                }
            }
        }
    }
}

/// IDs der Fußnoten (`end` false) bzw. Endnoten in Lesereihenfolge der Anker.
pub fn notes_in_order(doc: &Doc, end: bool) -> Vec<u32> {
    let mut v = Vec::new();
    for (_, i) in inlines_in_order(doc) {
        if let Inline::Note(id) = i {
            if doc.notes.get(&id).is_some_and(|n| n.end == end) && !v.contains(&id) {
                v.push(id);
            }
        }
    }
    v
}

// ---------------------------------------------------------------- Kommentare

/// Fügt einen Kommentar hinzu: Bereich `a..b` → `Attr::cmt` auf den Zeichen; `a == b` (oder nichts markierbar) →
/// `Inline::Comment`. Liefert die ID.
pub fn add_comment(doc: &mut Doc, a: Pos, b: Pos, author: &str, time: &str, text: &str) -> u32 {
    let id = doc.id();
    doc.comments.push(Comment { id, author: author.into(), time: time.into(), text: text.into(), replies: Vec::new(), done: false });
    let a = doc.clamp(a);
    let b = if b.s == a.s { doc.clamp(b) } else { a };
    let (a, b) = ordered(a, b);
    let mut marked = 0;
    if a != b {
        for bi in a.b..=b.b {
            let Some(p) = doc.story(a.s).para(bi) else { continue };
            let from = if bi == a.b { a.o } else { 0 };
            let to = if bi == b.b { b.o } else { p.len() };
            if from >= to {
                continue;
            }
            if let Some(p) = doc.story_mut(a.s).para_mut(bi) {
                p.restyle(from, to, &mut |at| at.cmt = id);
                marked += to - from;
            }
        }
    }
    if marked == 0 {
        put_inline(doc, a, Inline::Comment(id));
    }
    id
}

fn comment_mut(doc: &mut Doc, id: u32) -> Option<&mut Comment> {
    doc.comments.iter_mut().find(|c| c.id == id)
}

/// Antwort auf einen Kommentar.
pub fn reply(doc: &mut Doc, id: u32, author: &str, time: &str, text: &str) {
    if let Some(c) = comment_mut(doc, id) {
        c.replies.push(Reply { author: author.into(), time: time.into(), text: text.into() });
    }
}

/// Kommentar als erledigt markieren bzw. wieder öffnen.
pub fn set_done(doc: &mut Doc, id: u32, done: bool) {
    if let Some(c) = comment_mut(doc, id) {
        c.done = done;
    }
}

/// Ändert den Text des Kommentars.
pub fn edit_comment(doc: &mut Doc, id: u32, text: &str) {
    if let Some(c) = comment_mut(doc, id) {
        c.text = text.into();
    }
}

fn strip_comment_marks(doc: &mut Doc, only: Option<u32>) {
    let hit = |c: u32| c != 0 && only.is_none_or(|o| o == c);
    remove_inlines(doc, &|i| matches!(i, Inline::Comment(x) if hit(*x)));
    edit_paras_where(doc, &|p| p.runs.iter().any(|r| hit(r.a.cmt)), &mut |p| {
        for r in &mut p.runs {
            if hit(r.a.cmt) {
                r.a.cmt = 0;
            }
        }
        p.normalize();
    });
}

/// Löscht einen Kommentar samt Markierung im Text.
pub fn delete_comment(doc: &mut Doc, id: u32) {
    doc.comments.retain(|c| c.id != id);
    strip_comment_marks(doc, Some(id));
}

/// Löscht alle Kommentare.
pub fn delete_all_comments(doc: &mut Doc) {
    doc.comments.clear();
    strip_comment_marks(doc, None);
}

/// Alle Kommentare als erledigt markieren (`done`) bzw. wieder öffnen; liefert die Zahl der geänderten.
pub fn set_all_done(doc: &mut Doc, done: bool) -> usize {
    let mut n = 0;
    for c in doc.comments.iter_mut().filter(|c| c.done != done) {
        c.done = done;
        n += 1;
    }
    n
}

/// Autoren der Kommentare (ohne Doppelte, in Reihenfolge des Auftretens; Antworten zählen nicht).
pub fn comment_authors(doc: &Doc) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in &doc.comments {
        if !v.contains(&c.author) {
            v.push(c.author.clone());
        }
    }
    v
}

/// Löscht alle Kommentare eines Autors samt Markierung im Text; liefert die Anzahl. Antworten anderer Autoren an
/// gelöschten Kommentaren gehen mit verloren, Antworten des Autors an fremden Kommentaren werden ebenfalls entfernt.
pub fn delete_comments_by(doc: &mut Doc, author: &str) -> usize {
    let ids: Vec<u32> = doc.comments.iter().filter(|c| c.author == author).map(|c| c.id).collect();
    for id in &ids {
        delete_comment(doc, *id);
    }
    for c in doc.comments.iter_mut() {
        c.replies.retain(|r| r.author != author);
    }
    ids.len()
}

/// Bereich eines Kommentars (Anfang, Ende); bei Punktkommentaren beide gleich.
pub fn comment_range(doc: &Doc, id: u32) -> Option<(Pos, Pos)> {
    let mut start: Option<Pos> = None;
    let mut end = Pos::default();
    for (s, b) in doc.reading_order() {
        if start.is_some_and(|p| p.s != s) {
            continue;
        }
        let Some(p) = doc.story(s).para(b) else { continue };
        let mut o = 0;
        for r in &p.runs {
            let n = r.len();
            let hit = r.a.cmt == id || matches!(&r.a.inl, Some(Inline::Comment(x)) if *x == id);
            if hit {
                if start.is_none() {
                    start = Some(Pos::new(s, b, o));
                    if matches!(&r.a.inl, Some(Inline::Comment(_))) && r.a.cmt != id {
                        return Some((Pos::new(s, b, o), Pos::new(s, b, o)));
                    }
                }
                end = Pos::new(s, b, o + n);
            }
            o += n;
        }
    }
    start.map(|s| (s, end))
}

/// IDs aller Kommentare in Lesereihenfolge (nicht verankerte am Ende).
pub fn comments_in_order(doc: &Doc) -> Vec<u32> {
    let mut v: Vec<u32> = Vec::new();
    for (s, b) in doc.reading_order() {
        if let Some(p) = doc.story(s).para(b) {
            for r in &p.runs {
                let ids = [r.a.cmt, if let Some(Inline::Comment(x)) = &r.a.inl { *x } else { 0 }];
                for id in ids {
                    if id != 0 && !v.contains(&id) && doc.comments.iter().any(|c| c.id == id) {
                        v.push(id);
                    }
                }
            }
        }
    }
    for c in &doc.comments {
        if !v.contains(&c.id) {
            v.push(c.id);
        }
    }
    v
}

// ---------------------------------------------------------------- Textmarken

fn has_bookmark(doc: &Doc, name: &str) -> bool {
    find_inline(doc, &|i| matches!(i, Inline::Bookmark(n) if n == name)).is_some()
}

/// Legt eine Textmarke an (Name eindeutig, nicht leer): `Inline::Bookmark` bei `a`, bei einem Bereich zusätzlich
/// `BookmarkEnd` bei `b`.
pub fn insert_bookmark(doc: &mut Doc, a: Pos, b: Pos, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || !doc.stories.contains_key(&a.s) || has_bookmark(doc, name) {
        return false;
    }
    let a = para_pos(doc, a);
    let b = if b.s == a.s { para_pos(doc, b) } else { a };
    let (a, b) = ordered(a, b);
    if b != a {
        put_inline(doc, b, Inline::BookmarkEnd(name.to_string()));
    }
    put_inline(doc, a, Inline::Bookmark(name.to_string())).is_some()
}

/// Alle Textmarken (Name, Position) in Lesereihenfolge.
pub fn bookmarks(doc: &Doc) -> Vec<(String, Pos)> {
    inlines_in_order(doc).into_iter().filter_map(|(p, i)| if let Inline::Bookmark(n) = i { Some((n, p)) } else { None }).collect()
}

/// Bereich einer Textmarke: bei Bereichsmarken hinter dem Anfangszeichen bis vor das Endzeichen, bei Punktmarken
/// beide Male die Position des Zeichens.
pub fn bookmark_range(doc: &Doc, name: &str) -> Option<(Pos, Pos)> {
    let s = find_inline(doc, &|i| matches!(i, Inline::Bookmark(n) if n == name))?;
    let e = find_inline(doc, &|i| matches!(i, Inline::BookmarkEnd(n) if n == name));
    match e {
        Some(e) if e.s == s.s && (e.b, e.o) > (s.b, s.o) => Some((Pos::new(s.s, s.b, s.o + 1), e)),
        _ => Some((s, s)),
    }
}

/// Entfernt eine Textmarke (Anfang und Ende).
pub fn remove_bookmark(doc: &mut Doc, name: &str) -> bool {
    remove_inlines(doc, &|i| matches!(i, Inline::Bookmark(n) | Inline::BookmarkEnd(n) if n == name)) > 0
}

/// Benennt eine Textmarke um; Links („#Name“) und Querverweise darauf ziehen mit.
pub fn rename_bookmark(doc: &mut Doc, old: &str, new: &str) -> bool {
    let new = new.trim();
    if new.is_empty() || !has_bookmark(doc, old) {
        return false;
    }
    if old == new {
        return true;
    }
    if has_bookmark(doc, new) {
        return false;
    }
    let link_old = format!("#{old}");
    let link_new = format!("#{new}");
    let hit = |r: &Run| match &r.a.inl {
        Some(Inline::Bookmark(n) | Inline::BookmarkEnd(n)) => n == old,
        Some(Inline::Field(Field::Ref { target: RefTarget::Bookmark(n), .. })) => n == old,
        _ => r.a.link == link_old,
    };
    edit_paras_where(doc, &|p| p.runs.iter().any(hit), &mut |p| {
        for r in &mut p.runs {
            if !hit(r) {
                continue;
            }
            match &mut r.a.inl {
                Some(Inline::Bookmark(n) | Inline::BookmarkEnd(n)) => *n = new.to_string(),
                Some(Inline::Field(Field::Ref { target: RefTarget::Bookmark(n), .. })) => *n = new.to_string(),
                _ => r.a.link = link_new.clone(),
            }
        }
    });
    if let Some(bp) = doc.bookmark_props.remove(old) {
        doc.bookmark_props.insert(new.to_string(), bp);
    }
    true
}

/// Setzt „Ausblenden“ und die Bedingung einer Textmarke (beides leer/aus und ohne Kennwort = Eigenschaften entfernen).
/// Ein gesetztes Kennwort bleibt erhalten.
pub fn set_bookmark_props(doc: &mut Doc, name: &str, hidden: bool, cond: &str) {
    let password = doc.bookmark_props.get(name).map(|p| p.password.clone()).unwrap_or_default();
    if !hidden && cond.trim().is_empty() && password.is_empty() {
        doc.bookmark_props.remove(name);
    } else {
        doc.bookmark_props.insert(name.to_string(), BookmarkProps { hidden, cond: cond.trim().to_string(), password });
    }
}

/// Hat die Textmarke ein Kennwort?
pub fn bookmark_locked(doc: &Doc, name: &str) -> bool {
    doc.bookmark_props.get(name).is_some_and(|p| !p.password.is_empty())
}

/// Stimmt `pw` für die Textmarke? Ohne Kennwort immer.
pub fn bookmark_unlock(doc: &Doc, name: &str, pw: &str) -> bool {
    match doc.bookmark_props.get(name) {
        Some(p) if !p.password.is_empty() => p.password == crate::office::objects::protect_hash(pw),
        _ => true,
    }
}

/// Setzt oder ändert das Kennwort einer Textmarke (der Hash entsteht wie beim Bereichsschutz). Ist schon eines gesetzt,
/// muss `old` stimmen. `new` leer = Kennwort entfernen. Rückgabe: `false` bei falschem altem Kennwort oder unbekannter
/// Textmarke.
pub fn set_bookmark_password(doc: &mut Doc, name: &str, old: &str, new: &str) -> bool {
    if !has_bookmark(doc, name) || !bookmark_unlock(doc, name, old) {
        return false;
    }
    let mut bp = doc.bookmark_props.get(name).cloned().unwrap_or_default();
    bp.password = if new.is_empty() { String::new() } else { crate::office::objects::protect_hash(new) };
    if !bp.hidden && bp.cond.is_empty() && bp.password.is_empty() {
        doc.bookmark_props.remove(name);
    } else {
        doc.bookmark_props.insert(name.to_string(), bp);
    }
    true
}

/// Wie [`remove_bookmark`], aber nur mit richtigem Kennwort (bei Textmarken ohne Kennwort immer).
pub fn remove_bookmark_checked(doc: &mut Doc, name: &str, pw: &str) -> bool {
    if !bookmark_unlock(doc, name, pw) {
        return false;
    }
    doc.bookmark_props.remove(name);
    remove_bookmark(doc, name)
}

/// Wie [`rename_bookmark`], aber nur mit richtigem Kennwort; das Kennwort zieht mit.
pub fn rename_bookmark_checked(doc: &mut Doc, old: &str, new: &str, pw: &str) -> bool {
    bookmark_unlock(doc, old, pw) && rename_bookmark(doc, old, new)
}

/// Wie [`set_bookmark_props`], aber nur mit richtigem Kennwort.
pub fn set_bookmark_props_checked(doc: &mut Doc, name: &str, hidden: bool, cond: &str, pw: &str) -> bool {
    if !bookmark_unlock(doc, name, pw) {
        return false;
    }
    set_bookmark_props(doc, name, hidden, cond);
    true
}

/// Ziel eines Dokument-Links: „#Textmarke“, „#|Überschrift“ (Text einer Überschrift im Haupttext) oder „#p<Kennung>“
/// (Absatz mit [`Para::id`], z. B. aus Verzeichnissen). `None` bei äußeren Links oder unbekanntem Ziel.
pub fn resolve_link(doc: &Doc, link: &str) -> Option<Pos> {
    let t = link.strip_prefix('#')?;
    if let Some(h) = t.strip_prefix('|') {
        let want = h.trim();
        for (b, blk) in doc.body().blocks.iter().enumerate() {
            let Some(p) = blk.as_para() else { continue };
            if doc.styles.para_fmt(p).outline_level == 0 {
                continue;
            }
            let txt: String = p.runs.iter().filter(|r| r.a.inl.is_none() && r.a.del == 0).map(|r| r.t.as_str()).collect::<String>().replace(LINE_BREAK, " ");
            if txt.trim() == want {
                return Some(Pos::body(b, 0));
            }
        }
        return None;
    }
    if let Some(id) = t.strip_prefix('p').and_then(|n| n.parse::<u32>().ok()) {
        if id != 0 {
            for (s, st) in &doc.stories {
                if let Some(b) = st.blocks.iter().position(|blk| blk.as_para().is_some_and(|p| p.id == id)) {
                    return Some(Pos::new(*s, b, 0));
                }
            }
        }
        if !has_bookmark(doc, t) {
            return None;
        }
    }
    bookmark_range(doc, t).map(|(a, _)| a)
}

// ---------------------------------------------------------------- Verzeichniseinträge

/// Fügt einen Verzeichniseintrag (unsichtbar) bei `pos` ein; Rückgabe: Position dahinter.
pub fn insert_index_mark(doc: &mut Doc, pos: Pos, entry: &str, key: &str, index: &str, level: u8) -> Pos {
    insert_index_mark_ex(doc, pos, entry, key, "", false, index, level)
}

/// Wie [`insert_index_mark`], zusätzlich mit 2. Schlüssel und „Haupteintrag“ (Stichwortverzeichnis).
#[allow(clippy::too_many_arguments)]
pub fn insert_index_mark_ex(doc: &mut Doc, pos: Pos, entry: &str, key: &str, key2: &str, main: bool, index: &str, level: u8) -> Pos {
    match put_inline(doc, pos, Inline::IndexMark { entry: entry.into(), key: key.into(), index: index.into(), level, key2: key2.trim().into(), main }) {
        Some(p) => Pos::new(p.s, p.b, p.o + 1),
        None => doc.clamp(pos),
    }
}

/// Alle Verzeichniseinträge: (Position, Eintrag, Schlüssel, Verzeichnis, Ebene) in Lesereihenfolge.
pub fn index_marks(doc: &Doc) -> Vec<(Pos, String, String, String, u8)> {
    inlines_in_order(doc).into_iter().filter_map(|(p, i)| if let Inline::IndexMark { entry, key, index, level, .. } = i { Some((p, entry, key, index, level)) } else { None }).collect()
}

// ---------------------------------------------------------------- Bereiche

fn set_sec(blk: &mut Block, id: u32) {
    match blk {
        Block::Para(p) => {
            if p.sec != id {
                Arc::make_mut(p).sec = id;
            }
        }
        Block::Table(t) => {
            if t.sec != id {
                Arc::make_mut(t).sec = id;
            }
        }
    }
}

fn used_sections(doc: &Doc) -> BTreeSet<u32> {
    doc.stories.values().flat_map(|s| s.blocks.iter().map(Block::sec)).filter(|x| *x != 0).collect()
}

/// Macht aus den ganzen Blöcken `a.b..=b.b` (gleiche Story) einen Bereich; leerer Name → „Bereich1“ …
pub fn insert_section(doc: &mut Doc, a: Pos, b: Pos, mut sec: Section) -> u32 {
    if !doc.stories.contains_key(&a.s) {
        return 0;
    }
    let a = doc.clamp(a);
    let b = if b.s == a.s { doc.clamp(b) } else { a };
    let (a, b) = ordered(a, b);
    if sec.name.trim().is_empty() {
        let names: BTreeSet<&str> = doc.sections.values().map(|s| s.name.as_str()).collect();
        sec.name = (1..).map(|i| format!("Bereich{i}")).find(|n| !names.contains(n.as_str())).unwrap_or_default();
    }
    let id = doc.id();
    let st = doc.story_mut(a.s);
    let before: BTreeSet<u32> = st.blocks[a.b..=b.b].iter().map(Block::sec).filter(|x| *x != 0).collect();
    for blk in &mut st.blocks[a.b..=b.b] {
        set_sec(blk, id);
    }
    doc.sections.insert(id, sec);
    let used = used_sections(doc);
    for old in before {
        if !used.contains(&old) {
            doc.sections.remove(&old);
        }
    }
    id
}

/// Hebt den Bereich auf; der Inhalt bleibt.
pub fn remove_section(doc: &mut Doc, id: u32) {
    for st in doc.stories.values_mut() {
        for blk in &mut st.blocks {
            if blk.sec() == id {
                set_sec(blk, 0);
            }
        }
    }
    doc.sections.remove(&id);
}

/// Löscht den Bereich samt Inhalt.
pub fn delete_section(doc: &mut Doc, id: u32) {
    if !doc.sections.contains_key(&id) {
        return;
    }
    for st in doc.stories.values_mut() {
        if st.blocks.iter().any(|b| b.sec() == id) {
            st.blocks.retain(|b| b.sec() != id);
            st.fix();
        }
    }
    doc.sections.remove(&id);
    doc.gc();
}

/// Bereich an einer Position (bei Zellen: der der äußeren Tabelle).
pub fn section_at(doc: &Doc, pos: Pos) -> Option<u32> {
    let mut pos = doc.clamp(pos);
    for _ in 0..32 {
        let sec = doc.story(pos.s).blocks.get(pos.b).map_or(0, Block::sec);
        if sec != 0 && doc.sections.contains_key(&sec) {
            return Some(sec);
        }
        match doc.owner(pos.s) {
            Owner::Cell { story, b, .. } => pos = Pos::new(story, b, 0),
            _ => return None,
        }
    }
    None
}

/// Geschützter Bereich (Schalter „Schützen“ bzw. geschütztes Verzeichnis), den die Auswahl `a..b` berührt.
/// Steht die Auswahl in einer Zelle, Note oder einem Rahmen, zählt der Bereich des umgebenden Absatzes.
pub fn protected_at(doc: &Doc, a: Pos, b: Pos) -> Option<u32> {
    let prot = |id: u32| doc.sections.get(&id).is_some_and(|s| s.protect || s.index.as_ref().is_some_and(|d| d.protect));
    let (a, b) = if a.s == b.s { ordered(a, b) } else { (a, a) };
    let n = doc.story(a.s).blocks.len();
    for blk in a.b..=b.b.min(n.saturating_sub(1)) {
        let mut pos = Pos::new(a.s, blk, 0);
        // nach außen: von der Zelle zur Tabelle, von Note/Rahmen zum Anker
        for _ in 0..16 {
            if let Some(id) = section_at(doc, pos).filter(|id| prot(*id)) {
                return Some(id);
            }
            pos = match doc.owner(pos.s) {
                Owner::Note(id) => match note_anchor(doc, id) {
                    Some(p) => p,
                    None => break,
                },
                Owner::Frame(id) => match find_inline(doc, &|i| matches!(i, Inline::Frame(x) if *x == id)) {
                    Some(p) => p,
                    None => break,
                },
                _ => break,
            };
        }
    }
    None
}

/// Hat eine Änderung von `before` nach `after` einen geschützten Bereich verändert (seine Blöcke, oder die Story der
/// Schreibmarke `cur`, wenn sie in einem geschützten Bereich, dessen Tabellenzelle, Note oder Rahmen stand)? Liefert den Bereich.
pub fn protected_changed(before: &Doc, after: &Doc, cur: Pos) -> Option<u32> {
    let prot: Vec<u32> = before.sections.iter().filter(|(_, s)| s.protect || s.index.as_ref().is_some_and(|d| d.protect)).map(|(id, _)| *id).collect();
    if prot.is_empty() {
        return None;
    }
    for id in &prot {
        for (sid, st) in &before.stories {
            let a: Vec<&Block> = st.blocks.iter().filter(|b| b.sec() == *id).collect();
            let b: Vec<&Block> = after.stories.get(sid).map(|t| t.blocks.iter().filter(|b| b.sec() == *id).collect()).unwrap_or_default();
            if a != b {
                return Some(*id);
            }
        }
    }
    if before.stories.contains_key(&cur.s) && cur.s != BODY {
        if let Some(id) = protected_at(before, cur, cur) {
            if before.stories.get(&cur.s).map(|s| &s.blocks) != after.stories.get(&cur.s).map(|s| &s.blocks) {
                return Some(id);
            }
        }
    }
    None
}

/// Ersetzt den Inhalt des Bereichs durch den Haupttext von `src` (Bereichsverknüpfung „Aktualisieren“): Zellen,
/// Rahmen und Noten werden mit neuen Kennungen übernommen. `false`, wenn es den Bereich nicht gibt.
pub fn replace_section_content(doc: &mut Doc, id: u32, src: &Doc) -> bool {
    let Some((s, a, b)) = section_range(doc, id) else { return false };
    let mut blocks = super::merge::copy_body(doc, src);
    for blk in &mut blocks {
        set_sec(blk, id);
    }
    if blocks.is_empty() {
        blocks.push(Block::para(Para { sec: id, ..Para::default() }));
    }
    let st = doc.story_mut(s);
    let b = b.min(st.blocks.len().saturating_sub(1));
    st.blocks.splice(a..=b, blocks);
    st.fix();
    doc.gc();
    true
}

/// Story sowie erster und letzter Block eines Bereichs.
pub fn section_range(doc: &Doc, id: u32) -> Option<(u32, usize, usize)> {
    for (s, st) in &doc.stories {
        let idx: Vec<usize> = st.blocks.iter().enumerate().filter(|(_, b)| b.sec() == id).map(|(i, _)| i).collect();
        if let (Some(f), Some(l)) = (idx.first(), idx.last()) {
            return Some((*s, *f, *l));
        }
    }
    None
}

// ---------------------------------------------------------------- Kopf- und Fußzeilen

/// Welcher Inhalt einer Kopf-/Fußzeile gemeint ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HfSlot {
    /// Alle Seiten (bzw. rechte Seiten).
    All,
    /// Linke Seiten.
    Left,
    /// Erste Seite.
    First,
}

fn ensure_hf(doc: &mut Doc, page_style: &str, slot: HfSlot, footer: bool) -> Option<u32> {
    let get = |doc: &Doc| -> Option<HeaderFooter> {
        let ps = doc.styles.page_style(page_style)?;
        Some(if footer { ps.p.footer.clone() } else { ps.p.header.clone() })
    };
    let mut hf = get(doc)?;
    let style = if footer { "Fußzeile" } else { "Kopfzeile" };
    hf.on = true;
    if hf.story == 0 || !doc.stories.contains_key(&hf.story) {
        hf.story = doc.new_story(style);
    }
    let slot_story = match slot {
        HfSlot::All => hf.story,
        HfSlot::Left => {
            hf.same_lr = false;
            if hf.story_left == 0 || !doc.stories.contains_key(&hf.story_left) {
                let copy = doc.story(hf.story).clone();
                let id = doc.id();
                doc.stories.insert(id, copy);
                hf.story_left = id;
            }
            hf.story_left
        }
        HfSlot::First => {
            hf.same_first = false;
            if hf.story_first == 0 || !doc.stories.contains_key(&hf.story_first) {
                let copy = doc.story(hf.story).clone();
                let id = doc.id();
                doc.stories.insert(id, copy);
                hf.story_first = id;
            }
            hf.story_first
        }
    };
    let ps = doc.styles.page_style_mut(page_style)?;
    if footer {
        ps.p.footer = hf;
    } else {
        ps.p.header = hf;
    }
    Some(slot_story)
}

/// Schaltet die Kopfzeile der Seitenvorlage ein und legt die Story an (Absatzvorlage „Kopfzeile“), falls sie fehlt.
/// Für `Left`/`First` wird „gleicher Inhalt“ ausgeschaltet und der Inhalt kopiert. Rückgabe: Story-ID.
pub fn ensure_header(doc: &mut Doc, page_style: &str, slot: HfSlot) -> Option<u32> {
    ensure_hf(doc, page_style, slot, false)
}

/// Wie [`ensure_header`] für die Fußzeile („Fußzeile“).
pub fn ensure_footer(doc: &mut Doc, page_style: &str, slot: HfSlot) -> Option<u32> {
    ensure_hf(doc, page_style, slot, true)
}

/// Kopfzeile ein-/ausschalten (die Story bleibt erhalten).
pub fn set_header_on(doc: &mut Doc, page_style: &str, on: bool) {
    if let Some(ps) = doc.styles.page_style_mut(page_style) {
        ps.p.header.on = on;
    }
}

/// Fußzeile ein-/ausschalten (die Story bleibt erhalten).
pub fn set_footer_on(doc: &mut Doc, page_style: &str, on: bool) {
    if let Some(ps) = doc.styles.page_style_mut(page_style) {
        ps.p.footer.on = on;
    }
}

/// Lage der Spalten (Anfang, Breite) in einer Breite `w` – wie im Satz (Mindestbreite 20 pt, Abstand notfalls kleiner).
pub fn column_spans(c: &Columns, w: f32) -> Vec<(f32, f32)> {
    let n = (c.n as usize).max(1);
    let w = if w.is_finite() { w.max(1.0) } else { 1.0 };
    let mut gap = if c.gap.is_finite() { c.gap.max(0.0) } else { 0.0 };
    if n > 1 && gap * (n - 1) as f32 > w - 20.0 * n as f32 {
        gap = ((w - 20.0 * n as f32) / (n - 1) as f32).max(0.0);
    }
    let avail = (w - gap * (n - 1) as f32).max(1.0);
    let ok = c.widths.len() == n && c.widths.iter().all(|v| v.is_finite() && *v > 0.0);
    let sum: f32 = if ok { c.widths.iter().sum() } else { n as f32 };
    let mut x = 0.0;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let cw = (avail * if ok { c.widths[i] } else { 1.0 } / sum).max(20.0);
        out.push((x, cw));
        x += cw + gap;
    }
    out
}

/// Spaltengrenzen (Mitte des Abstands) relativ zum Anfang der Breite `w`.
pub fn column_edges(c: &Columns, w: f32) -> Vec<f32> {
    let sp = column_spans(c, w);
    sp.windows(2).map(|p| (p[0].0 + p[0].1 + p[1].0) / 2.0).collect()
}

/// Verschiebt die Grenze `edge` (zwischen Spalte `edge` und `edge + 1`) um `dx` pt; die beiden Nachbarspalten
/// tauschen Breite, jede bleibt mindestens 20 pt breit. Die Breiten werden danach als eigene Anteile gespeichert.
pub fn move_column_edge(c: &mut Columns, w: f32, edge: usize, dx: f32) -> bool {
    let n = (c.n as usize).max(1);
    if n < 2 || edge + 1 >= n || !dx.is_finite() || dx.abs() < 1e-4 {
        return false;
    }
    let mut ws: Vec<f32> = column_spans(c, w).iter().map(|s| s.1).collect();
    let pair = ws[edge] + ws[edge + 1];
    if pair < 40.0 {
        return false;
    }
    let a = (ws[edge] + dx).clamp(20.0, pair - 20.0);
    if (a - ws[edge]).abs() < 1e-4 {
        return false;
    }
    ws[edge] = a;
    ws[edge + 1] = pair - a;
    let sum: f32 = ws.iter().sum();
    c.widths = ws.iter().map(|x| x / sum.max(1.0)).collect();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::table::{insert_table, tests::check, TableOpts};

    fn doc_with(lines: &[&str]) -> Doc {
        let mut d = Doc::new();
        d.story_mut(BODY).blocks = lines.iter().map(|t| Block::para(Para::with_text("Standard", t))).collect();
        d
    }

    fn txt(d: &Doc, b: usize) -> String {
        d.body().para(b).unwrap().text().replace(OBJ, "#")
    }

    #[test]
    fn textmarke_mit_kennwort() {
        let mut d = Doc::new();
        d.story_mut(BODY).para_mut(0).unwrap().insert(0, "Text", &Attr::default());
        assert!(insert_bookmark(&mut d, Pos::new(BODY, 0, 0), Pos::new(BODY, 0, 4), "marke"));
        assert!(!bookmark_locked(&d, "marke"));
        assert!(set_bookmark_password(&mut d, "marke", "", "geheim"));
        assert!(bookmark_locked(&d, "marke"));
        assert!(!bookmark_unlock(&d, "marke", "falsch"));
        assert!(bookmark_unlock(&d, "marke", "geheim"));
        // ohne Kennwort geht nichts
        assert!(!rename_bookmark_checked(&mut d, "marke", "neu", "falsch"));
        assert!(!remove_bookmark_checked(&mut d, "marke", ""));
        assert!(!set_bookmark_props_checked(&mut d, "marke", true, "", "x"));
        assert!(has_bookmark(&d, "marke"));
        // Eigenschaften ändern behält das Kennwort, Umbenennen zieht es mit
        assert!(set_bookmark_props_checked(&mut d, "marke", true, "", "geheim"));
        assert!(bookmark_locked(&d, "marke"));
        assert!(rename_bookmark_checked(&mut d, "marke", "neu", "geheim"));
        assert!(bookmark_locked(&d, "neu") && !bookmark_locked(&d, "marke"));
        // falsches altes Kennwort ändert nichts; richtiges entfernt es
        assert!(!set_bookmark_password(&mut d, "neu", "x", ""));
        assert!(set_bookmark_password(&mut d, "neu", "geheim", ""));
        assert!(!bookmark_locked(&d, "neu"));
        assert!(remove_bookmark_checked(&mut d, "neu", ""));
        assert!(!has_bookmark(&d, "neu"));
        assert!(!set_bookmark_password(&mut d, "weg", "", "x"));
    }

    #[test]
    fn fussnoten_und_endnoten() {
        let mut d = doc_with(&["Erster Satz.", "Zweiter Satz."]);
        let (n2, c2) = insert_note(&mut d, Pos::body(1, 6), false, "");
        let (n1, c1) = insert_note(&mut d, Pos::body(0, 6), false, "*");
        let (e1, ce) = insert_note(&mut d, Pos::body(0, 13), true, "");
        check(&d);
        assert_eq!(txt(&d, 0), "Erster# Satz.#");
        assert_eq!(notes_in_order(&d, false), vec![n1, n2]);
        assert_eq!(notes_in_order(&d, true), vec![e1]);
        assert_eq!(d.notes[&n1].label, "*");
        assert_eq!(d.story(c1.s).para(0).unwrap().style, "Fußnote");
        assert_eq!(d.story(ce.s).para(0).unwrap().style, "Endnote");
        assert_eq!((c1.b, c1.o), (0, 0));
        assert_eq!(d.owner(c2.s), Owner::Note(n2));
        assert_eq!(note_anchor(&d, n1), Some(Pos::body(0, 6)));
        // Noten in Noten sind nicht möglich
        let n = d.notes.len();
        let (x, p) = insert_note(&mut d, Pos::new(c1.s, 0, 0), false, "");
        assert_eq!((x, p), (0, Pos::new(c1.s, 0, 0)));
        assert_eq!(d.notes.len(), n);
        let (x, _) = insert_note(&mut d, Pos::new(99, 0, 0), false, "");
        assert_eq!(x, 0);
        // umwandeln: Absatzvorlage zieht mit
        d.story_mut(c1.s).para_mut(0).unwrap().insert(0, "Text", &Attr::default());
        convert_note(&mut d, n1, true);
        assert!(d.notes[&n1].end);
        assert_eq!(d.story(c1.s).para(0).unwrap().style, "Endnote");
        assert_eq!(notes_in_order(&d, true), vec![n1, e1]);
        convert_note(&mut d, n1, false);
        assert_eq!(d.story(c1.s).para(0).unwrap().style, "Fußnote");
        convert_note(&mut d, 999, true);
        // entfernen
        assert_eq!(remove_note(&mut d, n1), Some(Pos::body(0, 6)));
        check(&d);
        assert!(!d.notes.contains_key(&n1) && !d.stories.contains_key(&c1.s));
        assert_eq!(txt(&d, 0), "Erster Satz.#");
        assert_eq!(remove_note(&mut d, n1), None);
        // Note an Tabellenblock: im Absatz dahinter
        let mut d = doc_with(&["x"]);
        insert_table(&mut d, Pos::body(0, 0), 1, 1, &TableOpts::default());
        let (id, _) = insert_note(&mut d, Pos::body(0, 0), false, "");
        assert!(id != 0 && note_anchor(&d, id).is_some_and(|p| p.b == 1));
        check(&d);
    }

    #[test]
    fn kommentare() {
        let mut d = doc_with(&["Hallo Welt", "zweiter Absatz", "dritter"]);
        let a = add_comment(&mut d, Pos::body(0, 6), Pos::body(0, 10), "Anna", "2026-01-01T10:00", "Frage");
        let b = add_comment(&mut d, Pos::body(1, 0), Pos::body(2, 3), "Bob", "2026-01-02T10:00", "Über zwei Absätze");
        let c = add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 0), "Cy", "2026-01-03T10:00", "Punkt");
        check(&d);
        assert_eq!(d.comments.len(), 3);
        assert_eq!(comments_in_order(&d), vec![c, a, b]);
        assert_eq!(comment_range(&d, a), Some((Pos::body(0, 7), Pos::body(0, 11))), "Position verschoben durch Punktkommentar vorn");
        assert_eq!(comment_range(&d, b), Some((Pos::body(1, 0), Pos::body(2, 3))));
        assert_eq!(comment_range(&d, c), Some((Pos::body(0, 0), Pos::body(0, 0))));
        assert_eq!(comment_range(&d, 999), None);
        // Text unberührt: Punktkommentar ist ein Zeichen
        assert_eq!(txt(&d, 0), "#Hallo Welt");
        assert_eq!(d.body().para(0).unwrap().runs.iter().filter(|r| r.a.cmt == a).map(|r| r.t.as_str()).collect::<String>(), "Welt");
        assert!(d.body().para(1).unwrap().runs.iter().all(|r| r.a.cmt == b));
        // Antwort, erledigt, ändern
        reply(&mut d, a, "Bob", "2026-01-02T11:00", "Antwort");
        set_done(&mut d, a, true);
        edit_comment(&mut d, a, "Neue Frage");
        let ca = d.comments.iter().find(|x| x.id == a).unwrap();
        assert_eq!((ca.replies.len(), ca.done, ca.text.as_str()), (1, true, "Neue Frage"));
        set_done(&mut d, a, false);
        reply(&mut d, 999, "x", "y", "z");
        set_done(&mut d, 999, true);
        edit_comment(&mut d, 999, "z");
        // löschen räumt Marken auf, Text bleibt, Runs verschmelzen
        delete_comment(&mut d, a);
        check(&d);
        assert!(d.body().para(0).unwrap().runs.iter().all(|r| r.a.cmt == 0));
        assert_eq!(txt(&d, 0), "#Hallo Welt");
        delete_comment(&mut d, c);
        check(&d);
        assert_eq!(txt(&d, 0), "Hallo Welt");
        assert_eq!(d.body().para(0).unwrap().runs.len(), 1);
        assert_eq!(comments_in_order(&d), vec![b]);
        delete_all_comments(&mut d);
        check(&d);
        assert!(d.comments.is_empty());
        assert!(d.body().blocks.iter().filter_map(Block::as_para).all(|p| p.runs.iter().all(|r| r.a.cmt == 0)));
        // nicht verankerte Kommentare stehen am Ende; Bereich ohne Zeichen wird Punkt
        let mut d = doc_with(&["", "abc"]);
        let x = add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 0), "A", "t", "leer");
        d.comments.push(Comment { id: 500, ..Default::default() });
        let y = add_comment(&mut d, Pos::body(1, 1), Pos::body(1, 1), "A", "t", "p");
        assert_eq!(comments_in_order(&d), vec![x, y, 500]);
        // vertauschte Enden, andere Story, ungültige Position
        let z = add_comment(&mut d, Pos::body(1, 3), Pos::body(1, 1), "A", "t", "rück");
        assert!(comment_range(&d, z).is_some());
        add_comment(&mut d, Pos::body(1, 0), Pos::new(77, 0, 0), "A", "t", "s");
        add_comment(&mut d, Pos::new(77, 5, 5), Pos::new(77, 5, 5), "A", "t", "s");
        check(&d);
    }

    #[test]
    fn kommentar_in_tabellenzelle_und_ueber_tabelle() {
        let mut d = doc_with(&["vor", "nach"]);
        insert_table(&mut d, Pos::body(1, 0), 1, 2, &TableOpts::default());
        let cs = d.body().table(1).unwrap().cell(0, 1).unwrap().story;
        d.story_mut(cs).para_mut(0).unwrap().insert(0, "Zelle", &Attr::default());
        let id = add_comment(&mut d, Pos::new(cs, 0, 1), Pos::new(cs, 0, 4), "A", "t", "in Zelle");
        assert_eq!(comment_range(&d, id), Some((Pos::new(cs, 0, 1), Pos::new(cs, 0, 4))));
        // Bereich über eine Tabelle hinweg: Tabelle wird übersprungen
        let id2 = add_comment(&mut d, Pos::body(0, 1), Pos::body(2, 2), "A", "t", "quer");
        check(&d);
        assert!(comment_range(&d, id2).is_some());
        assert_eq!(comments_in_order(&d), vec![id2, id]);
    }

    #[test]
    fn textmarken() {
        let mut d = doc_with(&["Hallo schöne Welt", "Ende"]);
        assert!(insert_bookmark(&mut d, Pos::body(0, 6), Pos::body(0, 12), "Mitte"));
        assert!(insert_bookmark(&mut d, Pos::body(1, 2), Pos::body(1, 2), "Punkt"));
        check(&d);
        assert!(!insert_bookmark(&mut d, Pos::body(0, 0), Pos::body(0, 1), "Mitte"), "Name eindeutig");
        assert!(!insert_bookmark(&mut d, Pos::body(0, 0), Pos::body(0, 1), "  "));
        assert!(!insert_bookmark(&mut d, Pos::new(9, 0, 0), Pos::new(9, 0, 0), "X"));
        assert_eq!(txt(&d, 0), "Hallo #schöne# Welt");
        assert_eq!(bookmarks(&d), vec![("Mitte".to_string(), Pos::body(0, 6)), ("Punkt".to_string(), Pos::body(1, 2))]);
        // Bereich: hinter dem Anfangszeichen bis vor das Endzeichen
        let (s, e) = bookmark_range(&d, "Mitte").unwrap();
        assert_eq!((s, e), (Pos::body(0, 7), Pos::body(0, 13)));
        let sel: String = d.body().para(0).unwrap().text().chars().skip(s.o).take(e.o - s.o).collect();
        assert_eq!(sel, "schöne");
        assert_eq!(bookmark_range(&d, "Punkt"), Some((Pos::body(1, 2), Pos::body(1, 2))));
        assert_eq!(bookmark_range(&d, "Nix"), None);
        // umbenennen: Links und Querverweise ziehen mit
        d.story_mut(BODY).para_mut(1).unwrap().restyle(0, 2, &mut |a| a.link = "#Mitte".into());
        d.story_mut(BODY).para_mut(1).unwrap().insert_inline(4, Inline::Field(Field::Ref { target: RefTarget::Bookmark("Mitte".into()), show: RefShow::Text }), &Attr::default());
        assert!(!rename_bookmark(&mut d, "Mitte", "Punkt"));
        assert!(!rename_bookmark(&mut d, "Mitte", ""));
        assert!(!rename_bookmark(&mut d, "Nix", "Neu"));
        assert!(rename_bookmark(&mut d, "Mitte", "Zentrum"));
        check(&d);
        assert!(bookmark_range(&d, "Mitte").is_none() && bookmark_range(&d, "Zentrum").is_some());
        let p1 = d.body().para(1).unwrap();
        assert!(p1.runs.iter().any(|r| r.a.link == "#Zentrum") && p1.runs.iter().all(|r| r.a.link != "#Mitte"));
        assert!(p1.runs.iter().any(|r| matches!(&r.a.inl, Some(Inline::Field(Field::Ref { target: RefTarget::Bookmark(n), .. })) if n == "Zentrum")));
        assert!(rename_bookmark(&mut d, "Zentrum", "Zentrum"));
        // entfernen
        assert!(remove_bookmark(&mut d, "Zentrum"));
        assert!(!remove_bookmark(&mut d, "Zentrum"));
        check(&d);
        assert_eq!(txt(&d, 0), "Hallo schöne Welt");
        assert_eq!(bookmarks(&d).len(), 1);
        // Bereich rückwärts, über Absätze
        assert!(insert_bookmark(&mut d, Pos::body(1, 3), Pos::body(0, 2), "Weit"));
        let (s, e) = bookmark_range(&d, "Weit").unwrap();
        assert!(s.b == 0 && e.b == 1);
        check(&d);
    }

    #[test]
    fn verzeichniseintraege() {
        let mut d = doc_with(&["Alpha Beta"]);
        let p = insert_index_mark(&mut d, Pos::body(0, 5), "Alpha", "", "", 1);
        assert_eq!(p, Pos::body(0, 6));
        insert_index_mark(&mut d, Pos::body(0, 0), "Beta", "Greek", "toc", 2);
        check(&d);
        let m = index_marks(&d);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0], (Pos::body(0, 0), "Beta".into(), "Greek".into(), "toc".into(), 2));
        assert_eq!(m[1].0, Pos::body(0, 6));
        assert_eq!(insert_index_mark(&mut d, Pos::new(9, 0, 0), "x", "", "", 1), Pos::new(9, 0, 0));
        assert_eq!(index_marks(&d).len(), 2);
    }

    #[test]
    fn bereiche() {
        let mut d = doc_with(&["a", "b", "c", "d"]);
        let s1 = insert_section(&mut d, Pos::body(1, 0), Pos::body(2, 0), Section::default());
        let s2 = insert_section(&mut d, Pos::body(3, 0), Pos::body(3, 0), Section { name: "Eigener".into(), ..Default::default() });
        check(&d);
        assert_eq!(d.sections[&s1].name, "Bereich1");
        assert_eq!(d.sections[&s2].name, "Eigener");
        let s3 = insert_section(&mut d, Pos::body(0, 0), Pos::body(0, 0), Section::default());
        assert_eq!(d.sections[&s3].name, "Bereich2");
        assert_eq!(section_range(&d, s1), Some((BODY, 1, 2)));
        assert_eq!(section_range(&d, 999), None);
        assert_eq!(section_at(&d, Pos::body(2, 0)), Some(s1));
        assert_eq!(section_at(&d, Pos::body(0, 0)), Some(s3));
        assert_eq!(section_at(&d, Pos::new(99, 0, 0)), None);
        // vertauschte Grenzen, Bereich überlagert einen anderen → der alte verschwindet, wenn leer
        let s4 = insert_section(&mut d, Pos::body(3, 0), Pos::body(2, 0), Section::default());
        assert_eq!(section_range(&d, s4), Some((BODY, 2, 3)));
        assert!(!d.sections.contains_key(&s2));
        assert_eq!(section_range(&d, s1), Some((BODY, 1, 1)));
        check(&d);
        // Aufheben: Inhalt bleibt
        remove_section(&mut d, s1);
        assert!(d.sections.get(&s1).is_none());
        assert_eq!(d.body().len(), 4);
        assert_eq!(section_at(&d, Pos::body(1, 0)), None);
        // Löschen samt Inhalt
        delete_section(&mut d, s4);
        check(&d);
        assert_eq!(d.body().len(), 2);
        assert_eq!(d.body().para(1).unwrap().text(), "b");
        delete_section(&mut d, 999);
        // alles löschen → leerer Absatz bleibt
        delete_section(&mut d, s3);
        let s = insert_section(&mut d, Pos::body(0, 0), Pos::body(0, 0), Section::default());
        delete_section(&mut d, s);
        check(&d);
        assert_eq!(d.body().len(), 1);
        // Tabellen im Bereich; Zellen erben den Bereich der äußeren Tabelle
        let mut d = doc_with(&["x"]);
        insert_table(&mut d, Pos::body(0, 0), 2, 2, &TableOpts::default());
        let id = insert_section(&mut d, Pos::body(0, 0), Pos::body(0, 0), Section::default());
        assert_eq!(d.body().table(0).unwrap().sec, id);
        let cs = d.body().table(0).unwrap().cell(1, 1).unwrap().story;
        assert_eq!(section_at(&d, Pos::new(cs, 0, 0)), Some(id));
        delete_section(&mut d, id);
        check(&d);
        assert!(d.body().table(0).is_none());
        assert_eq!(d.stories.len(), 1);
    }

    #[test]
    fn kopf_und_fusszeilen() {
        let mut d = Doc::new();
        let h = ensure_header(&mut d, "Standard", HfSlot::All).unwrap();
        check(&d);
        let ps = d.styles.page_style("Standard").unwrap();
        assert!(ps.p.header.on && ps.p.header.story == h);
        assert_eq!(d.story(h).para(0).unwrap().style, "Kopfzeile");
        assert_eq!(d.owner(h), Owner::Header("Standard".into()));
        // zweiter Aufruf: dieselbe Story
        assert_eq!(ensure_header(&mut d, "Standard", HfSlot::All), Some(h));
        d.story_mut(h).para_mut(0).unwrap().insert(0, "Kopf", &Attr::default());
        // links/erste Seite: Inhalt wird kopiert, „gleicher Inhalt“ aus
        let l = ensure_header(&mut d, "Standard", HfSlot::Left).unwrap();
        let f = ensure_header(&mut d, "Standard", HfSlot::First).unwrap();
        assert!(l != h && f != h && l != f);
        assert_eq!(d.story(l).para(0).unwrap().text(), "Kopf");
        let hf = &d.styles.page_style("Standard").unwrap().p.header;
        assert!(!hf.same_lr && !hf.same_first);
        assert_eq!(ensure_header(&mut d, "Standard", HfSlot::Left), Some(l));
        // Fußzeile
        let ft = ensure_footer(&mut d, "Standard", HfSlot::All).unwrap();
        assert_eq!(d.story(ft).para(0).unwrap().style, "Fußzeile");
        assert_eq!(d.owner(ft), Owner::Footer("Standard".into()));
        // ausschalten: Story bleibt
        set_header_on(&mut d, "Standard", false);
        set_footer_on(&mut d, "Standard", false);
        check(&d);
        let ps = d.styles.page_style("Standard").unwrap();
        assert!(!ps.p.header.on && !ps.p.footer.on && ps.p.header.story == h && ps.p.footer.story == ft);
        set_footer_on(&mut d, "Standard", true);
        assert!(d.styles.page_style("Standard").unwrap().p.footer.on);
        // unbekannte Seitenvorlage
        assert_eq!(ensure_header(&mut d, "Gibt es nicht", HfSlot::All), None);
        assert_eq!(ensure_footer(&mut d, "", HfSlot::First), None);
        set_header_on(&mut d, "Gibt es nicht", true);
        // fehlende Story (kaputtes Dokument) wird neu angelegt
        d.styles.page_style_mut("Standard").unwrap().p.footer.story = 4242;
        let ft2 = ensure_footer(&mut d, "Standard", HfSlot::All).unwrap();
        assert!(d.stories.contains_key(&ft2));
    }

    #[test]
    fn kommentare_alle_erledigt_und_nach_autor_loeschen() {
        let mut d = doc_with(&["Hallo Welt und mehr"]);
        let a = add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 5), "Anna", "t", "eins");
        let b = add_comment(&mut d, Pos::body(0, 6), Pos::body(0, 10), "Ben", "t", "zwei");
        add_comment(&mut d, Pos::body(0, 11), Pos::body(0, 11), "Anna", "t", "drei");
        reply(&mut d, b, "Anna", "t", "Antwort");
        assert_eq!(comment_authors(&d), vec!["Anna".to_string(), "Ben".to_string()]);
        assert_eq!(set_all_done(&mut d, true), 3);
        assert_eq!(set_all_done(&mut d, true), 0);
        assert!(d.comments.iter().all(|c| c.done));
        assert_eq!(set_all_done(&mut d, false), 3);
        assert_eq!(delete_comments_by(&mut d, "Anna"), 2);
        assert_eq!(d.comments.len(), 1);
        assert!(d.comments[0].replies.is_empty());
        assert!(comment_range(&d, a).is_none());
        assert!(comment_range(&d, b).is_some());
        assert_eq!(delete_comments_by(&mut d, "Niemand"), 0);
        check(&d);
    }

    #[test]
    fn linkziele_aufloesen() {
        let mut d = doc_with(&["Vorn", "Kapitel Zwei", "Text"]);
        d.story_mut(BODY).para_mut(1).unwrap().style = "Überschrift 1".into();
        d.story_mut(BODY).para_mut(2).unwrap().id = 42;
        assert!(insert_bookmark(&mut d, Pos::body(2, 1), Pos::body(2, 3), "marke"));
        assert_eq!(resolve_link(&d, "#|Kapitel Zwei"), Some(Pos::body(1, 0)));
        assert_eq!(resolve_link(&d, "#| Kapitel Zwei "), Some(Pos::body(1, 0)));
        assert_eq!(resolve_link(&d, "#|Fehlt"), None);
        assert_eq!(resolve_link(&d, "#p42"), Some(Pos::body(2, 0)));
        assert_eq!(resolve_link(&d, "#p999"), None);
        assert_eq!(resolve_link(&d, "#marke").map(|p| p.b), Some(2));
        assert_eq!(resolve_link(&d, "https://x.de"), None);
        assert_eq!(resolve_link(&d, "#"), None);
        // Eigenschaften wandern beim Umbenennen mit
        set_bookmark_props(&mut d, "marke", true, "");
        assert!(rename_bookmark(&mut d, "marke", "neu"));
        assert!(d.bookmark_props.get("neu").is_some_and(|p| p.hidden) && !d.bookmark_props.contains_key("marke"));
        set_bookmark_props(&mut d, "neu", false, "");
        assert!(d.bookmark_props.is_empty());
    }

    #[test]
    fn geschuetzte_bereiche_und_verknuepfung() {
        let mut d = doc_with(&["frei", "geschützt", "frei"]);
        d.story_mut(BODY).para_mut(1).unwrap().sec = 7;
        d.sections.insert(7, Section { name: "B".into(), protect: true, ..Default::default() });
        assert_eq!(protected_at(&d, Pos::body(0, 0), Pos::body(0, 2)), None);
        assert_eq!(protected_at(&d, Pos::body(1, 1), Pos::body(1, 1)), Some(7));
        assert_eq!(protected_at(&d, Pos::body(2, 0), Pos::body(0, 0)), Some(7));
        assert_eq!(protected_at(&d, Pos::body(99, 0), Pos::body(99, 0)), None);
        // Fußnote in einem geschützten Bereich ist ebenfalls geschützt
        let (id, _) = insert_note(&mut d, Pos::body(1, 2), false, "");
        let ns = d.notes[&id].story;
        assert_eq!(protected_at(&d, Pos::new(ns, 0, 0), Pos::new(ns, 0, 0)), Some(7));
        d.sections.get_mut(&7).unwrap().protect = false;
        assert_eq!(protected_at(&d, Pos::body(1, 1), Pos::body(1, 1)), None);
        // Inhalt aus einer anderen Datei übernehmen
        let src = doc_with(&["Neu 1", "Neu 2"]);
        assert!(replace_section_content(&mut d, 7, &src));
        let t: Vec<String> = (0..d.body().len()).map(|b| txt(&d, b)).collect();
        assert_eq!(t, ["frei", "Neu 1", "Neu 2", "frei"]);
        assert!(d.body().blocks[1].sec() == 7 && d.body().blocks[2].sec() == 7 && d.body().blocks[3].sec() == 0);
        assert!(!replace_section_content(&mut d, 999, &src));
        assert!(replace_section_content(&mut d, 7, &Doc::new()));
        assert_eq!(d.body().blocks.iter().filter(|b| b.sec() == 7).count(), 1);
    }

    #[test]
    fn aenderung_im_geschuetzten_bereich_erkennen() {
        let mut d = doc_with(&["frei", "geschützt", "frei"]);
        d.story_mut(BODY).para_mut(1).unwrap().sec = 7;
        d.sections.insert(7, Section { name: "B".into(), protect: true, ..Default::default() });
        let mut a = d.clone();
        a.story_mut(BODY).para_mut(0).unwrap().insert(0, "x", &Attr::default());
        assert_eq!(protected_changed(&d, &a, Pos::body(0, 0)), None);
        let mut b = d.clone();
        b.story_mut(BODY).para_mut(1).unwrap().insert(0, "x", &Attr::default());
        assert_eq!(protected_changed(&d, &b, Pos::body(1, 0)), Some(7));
        let mut c = d.clone();
        c.story_mut(BODY).blocks.remove(1);
        assert_eq!(protected_changed(&d, &c, Pos::body(0, 0)), Some(7));
        // Fußnote im geschützten Bereich
        let (id, _) = insert_note(&mut d, Pos::body(1, 2), false, "");
        let ns = d.notes[&id].story;
        let mut e = d.clone();
        e.story_mut(ns).para_mut(0).unwrap().insert(0, "x", &Attr::default());
        assert_eq!(protected_changed(&d, &e, Pos::new(ns, 0, 0)), Some(7));
        d.sections.get_mut(&7).unwrap().protect = false;
        assert_eq!(protected_changed(&d, &b, Pos::body(1, 0)), None);
    }

    #[test]
    fn spaltengrenze_verschieben() {
        let mut c = Columns { n: 2, gap: 20.0, ..Columns::default() };
        let e = column_edges(&c, 420.0);
        assert_eq!(e.len(), 1);
        assert!((e[0] - 210.0).abs() < 0.01, "{e:?}");
        assert!(move_column_edge(&mut c, 420.0, 0, 50.0));
        let sp = column_spans(&c, 420.0);
        assert!((sp[0].1 - 250.0).abs() < 0.1 && (sp[1].1 - 150.0).abs() < 0.1, "{sp:?}");
        // nicht über die Mindestbreite hinaus
        assert!(move_column_edge(&mut c, 420.0, 0, 1e6));
        assert!((column_spans(&c, 420.0)[1].1 - 20.0).abs() < 0.1);
        assert!(!move_column_edge(&mut c, 420.0, 0, 1e6));
        assert!(!move_column_edge(&mut c, 420.0, 5, 10.0));
        assert!(!move_column_edge(&mut c, f32::NAN, 0, f32::NAN));
        let mut eins = Columns::default();
        assert!(!move_column_edge(&mut eins, 400.0, 0, 10.0));
        assert!(column_edges(&eins, 400.0).is_empty());
    }
}
