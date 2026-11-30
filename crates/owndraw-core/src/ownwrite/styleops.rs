//! Vorlagenverwaltung: anlegen, umbenennen (mit allen Verweisen), löschen, duplizieren, aus Auswahl, laden;
//! Seitenvorlage und Umbrüche an einer Stelle.

use super::model::*;
use super::notes::{edit_paras_where, edit_tables_where};
use super::props::*;
use super::style::*;
use super::table::{para_pos, cell_pos};
use std::collections::BTreeSet;

/// Art einer Formatvorlage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StyleKind {
    Para,
    Char,
    Page,
    List,
    Frame,
    Table,
}

impl StyleKind {
    pub const ALL: [StyleKind; 6] = [StyleKind::Para, StyleKind::Char, StyleKind::Page, StyleKind::List, StyleKind::Frame, StyleKind::Table];
    /// Deutsche Bezeichnung der Gruppe.
    pub fn label(self) -> &'static str {
        match self {
            StyleKind::Para => "Absatzvorlagen",
            StyleKind::Char => "Zeichenvorlagen",
            StyleKind::Page => "Seitenvorlagen",
            StyleKind::List => "Listenvorlagen",
            StyleKind::Frame => "Rahmenvorlagen",
            StyleKind::Table => "Tabellenvorlagen",
        }
    }
}

/// Namen aller Vorlagen der Art (in Reihenfolge der Liste).
pub fn names(doc: &Doc, kind: StyleKind) -> Vec<String> {
    let s = &doc.styles;
    match kind {
        StyleKind::Para => s.para.iter().map(|x| x.name.clone()).collect(),
        StyleKind::Char => s.chr.iter().map(|x| x.name.clone()).collect(),
        StyleKind::Page => s.page.iter().map(|x| x.name.clone()).collect(),
        StyleKind::List => s.list.iter().map(|x| x.name.clone()).collect(),
        StyleKind::Frame => s.frame.iter().map(|x| x.name.clone()).collect(),
        StyleKind::Table => s.table.iter().map(|x| x.name.clone()).collect(),
    }
}

/// Gibt es die Vorlage?
pub fn exists(doc: &Doc, kind: StyleKind, name: &str) -> bool {
    let s = &doc.styles;
    match kind {
        StyleKind::Para => s.para_style(name).is_some(),
        StyleKind::Char => s.char_style(name).is_some(),
        StyleKind::Page => s.page_style(name).is_some(),
        StyleKind::List => s.list_style(name).is_some(),
        StyleKind::Frame => s.frame_style(name).is_some(),
        StyleKind::Table => s.table_style(name).is_some(),
    }
}

/// Vom Benutzer angelegt? (`None` = unbekannt)
fn is_user(doc: &Doc, kind: StyleKind, name: &str) -> Option<bool> {
    let s = &doc.styles;
    match kind {
        StyleKind::Para => s.para_style(name).map(|x| x.user),
        StyleKind::Char => s.char_style(name).map(|x| x.user),
        StyleKind::Page => s.page_style(name).map(|x| x.user),
        StyleKind::List => s.list_style(name).map(|x| x.user),
        StyleKind::Frame => s.frame_style(name).map(|x| x.user),
        StyleKind::Table => s.table_style(name).map(|x| x.user),
    }
}

/// Eltern der Vorlage (nur Absatz- und Zeichenvorlagen erben).
fn parent_of(doc: &Doc, kind: StyleKind, name: &str) -> String {
    match kind {
        StyleKind::Para => doc.styles.para_style(name).map(|x| x.parent.clone()).unwrap_or_default(),
        StyleKind::Char => doc.styles.char_style(name).map(|x| x.parent.clone()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Vorlagen als Baum nach `parent` (Tiefe 0 = Wurzel); Geschwister alphabetisch. Andere Arten sind flach.
pub fn tree(doc: &Doc, kind: StyleKind) -> Vec<(String, usize)> {
    let all = names(doc, kind);
    let items: Vec<(String, String)> = all.iter().map(|n| (n.clone(), parent_of(doc, kind, n))).collect();
    let key = |s: &str| s.to_lowercase();
    let is_root = |(n, p): &(String, String)| p.is_empty() || p == n || !all.contains(p);
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    fn walk(items: &[(String, String)], parent: &str, depth: usize, out: &mut Vec<(String, usize)>, seen: &mut BTreeSet<String>, key: &dyn Fn(&str) -> String) {
        let mut kids: Vec<&String> = items.iter().filter(|(n, p)| p == parent && n != parent).map(|(n, _)| n).collect();
        kids.sort_by_key(|n| key(n));
        for k in kids {
            if seen.insert(k.clone()) {
                out.push((k.clone(), depth));
                walk(items, k, depth + 1, out, seen, key);
            }
        }
    }
    let mut roots: Vec<&String> = items.iter().filter(|i| is_root(i)).map(|(n, _)| n).collect();
    roots.sort_by_key(|n| key(n));
    for r in roots {
        if seen.insert(r.clone()) {
            out.push((r.clone(), 0));
            walk(&items, r, 1, &mut out, &mut seen, &key);
        }
    }
    // Reste (Zyklen)
    for n in &all {
        if seen.insert(n.clone()) {
            out.push((n.clone(), 0));
        }
    }
    out
}

fn some_str(o: &Option<String>) -> Option<&str> {
    o.as_deref().filter(|s| !s.is_empty())
}

/// Vorlagen, die irgendwo verwendet werden: in Absätzen, Zeichenattributen, Tabellen, Verweisen anderer Vorlagen
/// und in den Einstellungen.
pub fn in_use(doc: &Doc, kind: StyleKind) -> BTreeSet<String> {
    let mut v: BTreeSet<String> = BTreeSet::new();
    let st = &doc.styles;
    match kind {
        StyleKind::Para => {
            for s in doc.stories.values() {
                v.extend(s.blocks.iter().filter_map(Block::as_para).map(|p| p.style.clone()));
            }
            for s in &st.para {
                v.extend([s.parent.clone(), s.next.clone()].into_iter().filter(|x| !x.is_empty()));
            }
            v.insert(doc.set.footnotes.para_style.clone());
            v.insert(doc.set.endnotes.para_style.clone());
            for sec in doc.sections.values() {
                if let Some(ix) = &sec.index {
                    v.extend(ix.from_styles.iter().map(|(n, _)| n.clone()));
                }
            }
        }
        StyleKind::Char => {
            for s in doc.stories.values() {
                for p in s.blocks.iter().filter_map(Block::as_para) {
                    v.extend(p.runs.iter().filter(|r| !r.a.cs.is_empty()).map(|r| r.a.cs.clone()));
                }
            }
            for s in &st.chr {
                if !s.parent.is_empty() {
                    v.insert(s.parent.clone());
                }
            }
            for l in &st.list {
                v.extend(l.levels.iter().filter(|x| !x.char_style.is_empty()).map(|x| x.char_style.clone()));
            }
            for n in [&doc.set.footnotes, &doc.set.endnotes] {
                v.extend([n.anchor_style.clone(), n.label_style.clone()].into_iter().filter(|x| !x.is_empty()));
            }
        }
        StyleKind::Page => {
            for s in doc.stories.values() {
                for blk in &s.blocks {
                    match blk {
                        Block::Para(p) => v.extend(some_str(&p.p.page_style).map(String::from)),
                        Block::Table(t) => {
                            if !t.p.page_style.is_empty() {
                                v.insert(t.p.page_style.clone());
                            }
                        }
                    }
                }
            }
            for s in &st.para {
                v.extend(some_str(&s.p.page_style).map(String::from));
            }
            for s in &st.page {
                if !s.next.is_empty() {
                    v.insert(s.next.clone());
                }
            }
            v.insert(doc.set.first_page_style.clone());
        }
        StyleKind::List => {
            for s in doc.stories.values() {
                for p in s.blocks.iter().filter_map(Block::as_para) {
                    v.extend(some_str(&p.p.list).map(String::from));
                }
            }
            for s in &st.para {
                v.extend(some_str(&s.p.list).map(String::from));
            }
            if !doc.set.outline_list.is_empty() {
                v.insert(doc.set.outline_list.clone());
            }
        }
        StyleKind::Frame => {}
        StyleKind::Table => {
            for s in doc.stories.values() {
                for blk in &s.blocks {
                    if let Block::Table(t) = blk {
                        if !t.p.style.is_empty() {
                            v.insert(t.p.style.clone());
                        }
                    }
                }
            }
        }
    }
    v.remove("");
    v
}

// ---------------------------------------------------------------- Kopien von Seitenvorlagen

/// Kopiert eine Story (ohne Rahmen-/Notenanker und Tabellen) unter neuer ID.
fn copy_story(doc: &mut Doc, src: &Story) -> u32 {
    let mut blocks = Vec::new();
    for b in &src.blocks {
        if let Block::Para(p) = b {
            let mut p = (**p).clone();
            p.runs.retain(|r| !matches!(r.a.inl, Some(Inline::Frame(_) | Inline::Note(_))));
            p.id = 0;
            p.sec = 0;
            p.normalize();
            blocks.push(Block::para(p));
        }
    }
    let mut st = Story { blocks };
    st.fix();
    let id = doc.id();
    doc.stories.insert(id, st);
    id
}

/// Seiteneigenschaften mit eigenen Kopien der Kopf-/Fußzeilen-Stories (aus `src`, `None` = aus `doc` selbst).
fn copy_page_props(doc: &mut Doc, p: &PageProps, src: Option<&Doc>) -> PageProps {
    let mut p = p.clone();
    for footer in [false, true] {
        let ids = {
            let hf = if footer { &p.footer } else { &p.header };
            [hf.story, hf.story_left, hf.story_first]
        };
        let mut new = [0u32; 3];
        for (i, id) in ids.iter().enumerate() {
            if *id != 0 {
                let st = match src {
                    Some(d) => d.stories.get(id).cloned(),
                    None => doc.stories.get(id).cloned(),
                };
                if let Some(st) = st {
                    new[i] = copy_story(doc, &st);
                }
            }
        }
        let hf = if footer { &mut p.footer } else { &mut p.header };
        hf.story = new[0];
        hf.story_left = new[1];
        hf.story_first = new[2];
    }
    p
}

// ---------------------------------------------------------------- Anlegen

fn check_new_name(doc: &Doc, kind: StyleKind, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name fehlt".into());
    }
    if exists(doc, kind, name) {
        return Err("Name schon vergeben".into());
    }
    Ok(name.to_string())
}

/// Legt eine neue Vorlage an. Bei Absatz-/Zeichenvorlagen ist `parent` die Elternvorlage, bei den übrigen Arten
/// die Vorlage, deren Eigenschaften kopiert werden (leer/unbekannt: Grundwerte).
pub fn new_style(doc: &mut Doc, kind: StyleKind, name: &str, parent: &str) -> Result<(), String> {
    let name = check_new_name(doc, kind, name)?;
    let has = exists(doc, kind, parent);
    match kind {
        StyleKind::Para => doc.styles.para.push(ParaStyle { name, parent: if has { parent.into() } else { String::new() }, cat: StyleCat::Custom, user: true, ..Default::default() }),
        StyleKind::Char => doc.styles.chr.push(CharStyle { name, parent: if has { parent.into() } else { String::new() }, user: true, ..Default::default() }),
        StyleKind::Page => {
            let base = doc.styles.page_style(if has { parent } else { "Standard" }).map(|x| x.p.clone()).unwrap_or_default();
            let p = copy_page_props(doc, &base, None);
            doc.styles.page.push(PageStyle { name, next: String::new(), p, user: true, hidden: false });
        }
        StyleKind::List => {
            let levels = doc.styles.list_style(parent).map(|x| x.levels.clone()).unwrap_or_else(|| builtin().list[0].levels.clone());
            doc.styles.list.push(ListStyle { name, levels, user: true, hidden: false });
        }
        StyleKind::Frame => {
            // „Neu auf dieser Basis“: verknüpft, alle Werte kommen zunächst von der Basis
            let base = doc.styles.frame_style_resolved(parent).unwrap_or_default();
            let link = if doc.styles.frame_style(parent).is_some() { parent.to_string() } else { String::new() };
            let own = 0;
            doc.styles.frame.push(FrameStyle { name, user: true, hidden: false, parent: link, own, ..base });
        }
        StyleKind::Table => {
            let base = doc.styles.table_style(if has { parent } else { "Standard" }).cloned().unwrap_or_default();
            doc.styles.table.push(TableStyle { name, user: true, ..base });
        }
    }
    Ok(())
}

/// Direkte Zeichenformatierung, die alle Runs eines Absatzes gemeinsam haben.
fn common_char(p: &Para) -> CharProps {
    let mut common: Option<CharProps> = None;
    for r in &p.runs {
        match &mut common {
            None => common = Some(r.a.p.clone()),
            Some(c) => c.common(&r.a.p),
        }
    }
    common.unwrap_or_default()
}

/// Trennt Umbruch-Eigenschaften von den übrigen direkten Absatzeigenschaften (Umbrüche gehören nicht in Vorlagen).
fn split_breaks(p: &ParaProps) -> (ParaProps, ParaProps) {
    let mut rest = p.clone();
    let keep = ParaProps { break_before: rest.break_before.take(), break_after: rest.break_after.take(), page_style: rest.page_style.take(), page_number: rest.page_number.take(), ..Default::default() };
    (rest, keep)
}

/// Neue Vorlage aus dem Absatz/Zeichen bei `pos`. Absatz: Vorlage des Absatzes als Eltern, dessen direkte Absatz- und
/// Zeichenformatierung als Eigenschaften; danach wird der Absatz auf die neue Vorlage umgestellt und die direkte
/// Formatierung geleert (Umbrüche bleiben). Zeichen: direkte Zeichenformatierung an `pos`. Seiten-, Listen-, Rahmen-
/// und Tabellenvorlagen werden als Kopie der an `pos` geltenden Vorlage angelegt.
pub fn new_from_selection(doc: &mut Doc, kind: StyleKind, name: &str, pos: Pos) -> Result<(), String> {
    let name = check_new_name(doc, kind, name)?;
    if !doc.stories.contains_key(&pos.s) {
        return Err("Keine Auswahl".into());
    }
    let pos = para_pos(doc, pos);
    let Some(para) = doc.para(pos).cloned() else { return Err("Keine Auswahl".into()) };
    match kind {
        StyleKind::Para => {
            let (props, keep) = split_breaks(&para.p);
            let c = common_char(&para);
            doc.styles.para.push(ParaStyle { name: name.clone(), parent: para.style.clone(), next: String::new(), c: c.clone(), p: props, cat: StyleCat::Custom, user: true, hidden: false, auto_update: false, conds: Vec::new() });
            if let Some(p) = doc.para_mut(pos) {
                p.style = name;
                p.p = keep;
                for r in &mut p.runs {
                    r.a.p.unset(&c);
                }
                p.normalize();
            }
        }
        StyleKind::Char => {
            let a = para.attr_at(pos.o);
            doc.styles.chr.push(CharStyle { name, parent: if exists(doc, StyleKind::Char, &a.cs) { a.cs.clone() } else { String::new() }, c: a.p, user: true, hidden: false, auto_update: false });
        }
        StyleKind::Page => {
            let cur = some_str(&para.p.page_style).map(String::from).or_else(|| Some(doc.styles.para_fmt(&para).page_style).filter(|s| !s.is_empty())).or_else(|| if pos.s == BODY && pos.b == 0 { Some(doc.set.first_page_style.clone()) } else { None }).unwrap_or_else(|| "Standard".into());
            let base = doc.styles.page_or_default(&cur).p;
            let p = copy_page_props(doc, &base, None);
            doc.styles.page.push(PageStyle { name, next: String::new(), p, user: true, hidden: false });
        }
        StyleKind::List => {
            let cur = doc.styles.para_fmt(&para).list;
            let levels = doc.styles.list_style(&cur).map(|x| x.levels.clone()).unwrap_or_else(|| builtin().list[0].levels.clone());
            doc.styles.list.push(ListStyle { name, levels, user: true, hidden: false });
        }
        StyleKind::Frame => {
            let base = match doc.owner(pos.s) {
                Owner::Frame(id) => doc.frames.get(&id).map(|f| FrameStyle { name: String::new(), anchor: f.anchor, wrap: f.wrap, halign: f.halign, valign: f.valign, margin: f.margin, borders: f.borders, bg: f.bg, user: true, x: f.x, y: f.y, parent: String::new(), own: 0, hidden: false, fill: f.fill.clone(), transparency: (100.0 - f.opacity as f32 / 2.55).round().clamp(0.0, 100.0) as u8, ..Default::default() }),
                _ => None,
            };
            let base = base.or_else(|| doc.styles.frame_style("Rahmen").cloned()).unwrap_or_default();
            doc.styles.frame.push(FrameStyle { name, user: true, ..base });
        }
        StyleKind::Table => {
            let cur = cell_pos(doc, pos.s).and_then(|c| doc.table(c.story, c.b).map(|t| t.p.style.clone())).unwrap_or_default();
            let base = doc.styles.table_style(&cur).or_else(|| doc.styles.table_style("Standard")).cloned().unwrap_or_default();
            doc.styles.table.push(TableStyle { name, user: true, ..base });
        }
    }
    Ok(())
}

/// Vorlage aus dem Absatz/Zeichen bei `pos` aktualisieren (wie „Vorlage aktualisieren“). Absatz: die Formatierung des
/// Absatzes wird zur Vorlage, die direkte Formatierung geleert (Umbrüche bleiben). Zeichen: Zeichenformat an `pos`.
/// Andere Arten: `false`.
pub fn update_from_selection(doc: &mut Doc, kind: StyleKind, name: &str, pos: Pos) -> bool {
    if !exists(doc, kind, name) || !matches!(kind, StyleKind::Para | StyleKind::Char) || !doc.stories.contains_key(&pos.s) {
        return false;
    }
    let pos = para_pos(doc, pos);
    let Some(para) = doc.para(pos).cloned() else { return false };
    if kind == StyleKind::Char {
        let a = para.attr_at(pos.o);
        let mut c = if a.cs.is_empty() || a.cs == name { doc.styles.char_style(name).map(|s| s.c.clone()).unwrap_or_default() } else { doc.styles.char_style_props(&a.cs) };
        c.apply(&a.p);
        if let Some(s) = doc.styles.chr.iter_mut().find(|s| s.name == name) {
            s.c = c;
        }
        return true;
    }
    let (props, keep) = split_breaks(&para.p);
    let common = common_char(&para);
    let (np, nc) = if para.style == name {
        let s = doc.styles.para_style(name).cloned().unwrap_or_default();
        let (mut p, mut c) = (s.p, s.c);
        p.apply(&props);
        c.apply(&common);
        (p, c)
    } else {
        // Das bisher sichtbare Format (alte Vorlage + direkte Formatierung) wird zur Vorlage, soweit es nicht schon von den Eltern kommt.
        let parent = parent_of(doc, StyleKind::Para, name);
        let mut pp = doc.styles.para_fmt(&para).to_props();
        pp.page_style = None;
        pp.page_number = None;
        pp.break_before = None;
        pp.break_after = None;
        let mut cp = doc.styles.para_style_char(&para.style).to_props();
        cp.apply(&common);
        if !parent.is_empty() {
            pp.prune(&doc.styles.para_style_fmt(&parent));
            cp.prune(&doc.styles.para_style_char(&parent));
        }
        (pp, cp)
    };
    if let Some(s) = doc.styles.para.iter_mut().find(|s| s.name == name) {
        s.p = np;
        s.c = nc;
    }
    if let Some(p) = doc.para_mut(pos) {
        p.style = name.to_string();
        p.p = keep;
        for r in &mut p.runs {
            r.a.p.unset(&common);
        }
        p.normalize();
    }
    true
}

/// Bedingte Absatzvorlage: Die Vorlage, die für den Absatz `b` der Story `s` tatsächlich gilt (`None` = die eigene).
/// Die erste passende Bedingung der Vorlage gewinnt; die Zielvorlage muss es geben und wird nicht weiter aufgelöst.
pub fn cond_style(doc: &Doc, s: u32, p: &Para) -> Option<String> {
    let st = doc.styles.para_style(&p.style)?;
    if st.conds.is_empty() {
        return None;
    }
    let (root, owner) = doc.root_owner(s);
    let direct_cell = matches!(doc.owner(s), Owner::Cell { .. });
    let _ = root;
    for c in &st.conds {
        let hit = match c.ctx {
            CondCtx::Table => direct_cell,
            CondCtx::Header => matches!(owner, Owner::Header(_)),
            CondCtx::Footer => matches!(owner, Owner::Footer(_)),
            CondCtx::Footnote => matches!(owner, Owner::Note(_)),
            CondCtx::Frame => matches!(owner, Owner::Frame(_)),
            CondCtx::Section => p.sec != 0,
            CondCtx::Outline => {
                let f = doc.styles.para_fmt(p);
                f.outline_level == c.level.clamp(1, 10)
            }
            CondCtx::List => !doc.styles.para_fmt(p).list.is_empty(),
        };
        if hit && !c.style.is_empty() && c.style != p.style && doc.styles.para_style(&c.style).is_some() {
            return Some(c.style.clone());
        }
    }
    None
}

/// „Automatisch aktualisieren“: Nach direkter Formatierung der Absätze zwischen `a` und `b` übernehmen Absatz- und
/// Zeichenvorlagen mit dem Schalter die Formatierung. Rückgabe: Anzahl aktualisierter Vorlagen.
pub fn auto_update(doc: &mut Doc, a: Pos, b: Pos) -> usize {
    let (a, b) = ordered(a, b);
    let mut n = 0;
    for (s, k, _, _) in super::edit::deep_paras(doc, a, b) {
        let Some(p) = doc.stories.get(&s).and_then(|st| st.para(k)).cloned() else { continue };
        if doc.styles.para_style(&p.style).is_some_and(|x| x.auto_update) && update_from_selection(doc, StyleKind::Para, &p.style, Pos::new(s, k, 0)) {
            n += 1;
        }
        let mut done: Vec<String> = Vec::new();
        let mut off = 0;
        for r in &p.runs {
            let cs = &r.a.cs;
            off += r.len();
            if !cs.is_empty() && !done.contains(cs) && doc.styles.char_style(cs).is_some_and(|x| x.auto_update) {
                done.push(cs.clone());
                if update_from_selection(doc, StyleKind::Char, cs, Pos::new(s, k, off)) {
                    n += 1;
                }
            }
        }
    }
    n
}

// ---------------------------------------------------------------- Verweise umbiegen

/// Ersetzt in allen Verweisen den Namen `old` durch `new`. Ein leeres `new` entfernt Verweise, wo das möglich ist
/// (optionale Felder werden `None`, Namensfelder leer, Einstellungen fallen auf ihre Vorgabe zurück).
fn retarget(doc: &mut Doc, kind: StyleKind, old: &str, new: &str) {
    let opt = |s: &str| if s.is_empty() { None } else { Some(s.to_string()) };
    let sub = |s: &mut String| {
        if s == old {
            *s = new.to_string();
        }
    };
    match kind {
        StyleKind::Para => {
            if !new.is_empty() {
                edit_paras_where(doc, &|p| p.style == old, &mut |p| p.style = new.to_string());
            }
            for s in &mut doc.styles.para {
                sub(&mut s.parent);
                sub(&mut s.next);
            }
            if doc.set.footnotes.para_style == old {
                doc.set.footnotes.para_style = if new.is_empty() { "Fußnote".into() } else { new.into() };
            }
            if doc.set.endnotes.para_style == old {
                doc.set.endnotes.para_style = if new.is_empty() { "Endnote".into() } else { new.into() };
            }
            for sec in doc.sections.values_mut() {
                if let Some(ix) = &mut sec.index {
                    if new.is_empty() {
                        ix.from_styles.retain(|(n, _)| n != old);
                    } else {
                        for (n, _) in &mut ix.from_styles {
                            sub(n);
                        }
                    }
                }
            }
        }
        StyleKind::Char => {
            edit_paras_where(doc, &|p| p.runs.iter().any(|r| r.a.cs == old), &mut |p| {
                for r in &mut p.runs {
                    sub(&mut r.a.cs);
                }
                p.normalize();
            });
            for s in &mut doc.styles.chr {
                sub(&mut s.parent);
            }
            for l in &mut doc.styles.list {
                for lv in &mut l.levels {
                    sub(&mut lv.char_style);
                }
            }
            for n in [&mut doc.set.footnotes, &mut doc.set.endnotes] {
                sub(&mut n.anchor_style);
                sub(&mut n.label_style);
            }
        }
        StyleKind::Page => {
            edit_paras_where(doc, &|p| p.p.page_style.as_deref() == Some(old), &mut |p| p.p.page_style = opt(new));
            for s in &mut doc.styles.para {
                if s.p.page_style.as_deref() == Some(old) {
                    s.p.page_style = opt(new);
                }
            }
            edit_tables_where(doc, &|t| t.p.page_style == old, &mut |t| t.p.page_style = new.to_string());
            for s in &mut doc.styles.page {
                sub(&mut s.next);
            }
            if doc.set.first_page_style == old {
                doc.set.first_page_style = if new.is_empty() { "Standard".into() } else { new.into() };
            }
        }
        StyleKind::List => {
            edit_paras_where(doc, &|p| p.p.list.as_deref() == Some(old), &mut |p| p.p.list = opt(new));
            for s in &mut doc.styles.para {
                if s.p.list.as_deref() == Some(old) {
                    s.p.list = opt(new);
                }
            }
            sub(&mut doc.set.outline_list);
        }
        StyleKind::Frame => {}
        StyleKind::Table => edit_tables_where(doc, &|t| t.p.style == old, &mut |t| t.p.style = new.to_string()),
    }
}

fn set_name(doc: &mut Doc, kind: StyleKind, old: &str, new: &str) {
    let s = &mut doc.styles;
    match kind {
        StyleKind::Para => s.para.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
        StyleKind::Char => s.chr.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
        StyleKind::Page => s.page.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
        StyleKind::List => s.list.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
        StyleKind::Frame => s.frame.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
        StyleKind::Table => s.table.iter_mut().filter(|x| x.name == old).for_each(|x| x.name = new.into()),
    }
}

/// Benennt eine Vorlage um; alle Verweise (Absätze, Zeichenattribute, Eltern, Folgevorlagen, Seiten-/Listen-
/// zuordnungen, Einstellungen, Tabellen) ziehen mit. Mitgelieferte Vorlagen sind nicht umbenennbar.
pub fn rename(doc: &mut Doc, kind: StyleKind, old: &str, new: &str) -> Result<(), String> {
    let new = new.trim();
    if new.is_empty() {
        return Err("Name fehlt".into());
    }
    let Some(user) = is_user(doc, kind, old) else { return Err("Vorlage nicht gefunden".into()) };
    if old == new {
        return Ok(());
    }
    if exists(doc, kind, new) {
        return Err("Name schon vergeben".into());
    }
    if !user {
        return Err("Mitgelieferte Vorlagen können nicht umbenannt werden".into());
    }
    retarget(doc, kind, old, new);
    set_name(doc, kind, old, new);
    Ok(())
}

/// Löscht eine Vorlage (nur vom Benutzer angelegte). Verweise fallen auf die Elternvorlage bzw. „Standard“/leer zurück.
pub fn delete(doc: &mut Doc, kind: StyleKind, name: &str) -> Result<(), String> {
    let Some(user) = is_user(doc, kind, name) else { return Err("Vorlage nicht gefunden".into()) };
    if !user {
        return Err("Mitgelieferte Vorlagen können nicht gelöscht werden".into());
    }
    let parent = parent_of(doc, kind, name);
    let fallback = match kind {
        StyleKind::Para => {
            if !parent.is_empty() && parent != name && exists(doc, kind, &parent) {
                parent
            } else {
                "Standard".to_string()
            }
        }
        StyleKind::Char => {
            if parent != name && exists(doc, kind, &parent) {
                parent
            } else {
                String::new()
            }
        }
        _ => String::new(),
    };
    if kind == StyleKind::Para {
        for sec in doc.sections.values_mut() {
            if let Some(ix) = &mut sec.index {
                ix.from_styles.retain(|(n, _)| n != name);
            }
        }
    }
    retarget(doc, kind, name, &fallback);
    for s in &mut doc.styles.para {
        if s.parent == s.name {
            s.parent.clear();
        }
    }
    for s in &mut doc.styles.chr {
        if s.parent == s.name {
            s.parent.clear();
        }
    }
    let s = &mut doc.styles;
    match kind {
        StyleKind::Para => s.para.retain(|x| x.name != name),
        StyleKind::Char => s.chr.retain(|x| x.name != name),
        StyleKind::Page => s.page.retain(|x| x.name != name),
        StyleKind::List => s.list.retain(|x| x.name != name),
        StyleKind::Frame => s.frame.retain(|x| x.name != name),
        StyleKind::Table => s.table.retain(|x| x.name != name),
    }
    if kind == StyleKind::Page {
        doc.gc();
    }
    Ok(())
}

/// Dupliziert eine Vorlage als „Name Kopie“ (benutzerdefiniert); Rückgabe: neuer Name.
pub fn duplicate(doc: &mut Doc, kind: StyleKind, name: &str) -> Option<String> {
    if !exists(doc, kind, name) {
        return None;
    }
    let new = doc.styles.free_name(&format!("{name} Kopie"), &|n| exists(doc, kind, n));
    match kind {
        StyleKind::Para => {
            let mut s = doc.styles.para_style(name)?.clone();
            s.name = new.clone();
            s.user = true;
            s.hidden = false;
            doc.styles.para.push(s);
        }
        StyleKind::Char => {
            let mut s = doc.styles.char_style(name)?.clone();
            s.name = new.clone();
            s.user = true;
            s.hidden = false;
            doc.styles.chr.push(s);
        }
        StyleKind::Page => {
            let mut s = doc.styles.page_style(name)?.clone();
            s.p = copy_page_props(doc, &s.p, None);
            s.name = new.clone();
            s.user = true;
            s.hidden = false;
            doc.styles.page.push(s);
        }
        StyleKind::List => {
            let mut s = doc.styles.list_style(name)?.clone();
            s.name = new.clone();
            s.user = true;
            s.hidden = false;
            doc.styles.list.push(s);
        }
        StyleKind::Frame => {
            let mut s = doc.styles.frame_style(name)?.clone();
            s.name = new.clone();
            s.user = true;
            doc.styles.frame.push(s);
        }
        StyleKind::Table => {
            let mut s = doc.styles.table_style(name)?.clone();
            s.name = new.clone();
            s.user = true;
            doc.styles.table.push(s);
        }
    }
    Some(new)
}

/// Blendet eine Vorlage aus bzw. ein (Rahmen- und Tabellenvorlagen kennen das nicht).
pub fn set_hidden(doc: &mut Doc, kind: StyleKind, name: &str, hidden: bool) {
    let s = &mut doc.styles;
    match kind {
        StyleKind::Para => s.para.iter_mut().filter(|x| x.name == name).for_each(|x| x.hidden = hidden),
        StyleKind::Char => s.chr.iter_mut().filter(|x| x.name == name).for_each(|x| x.hidden = hidden),
        StyleKind::Page => s.page.iter_mut().filter(|x| x.name == name).for_each(|x| x.hidden = hidden),
        StyleKind::List => s.list.iter_mut().filter(|x| x.name == name).for_each(|x| x.hidden = hidden),
        StyleKind::Frame => s.frame.iter_mut().filter(|x| x.name == name).for_each(|x| x.hidden = hidden),
        StyleKind::Table => {}
    }
}

fn merge_vec<T: Clone>(dst: &mut Vec<T>, src: Vec<T>, name: &dyn Fn(&T) -> String, overwrite: bool) -> usize {
    let mut n = 0;
    for s in src {
        match dst.iter().position(|x| name(x) == name(&s)) {
            Some(i) => {
                if overwrite {
                    dst[i] = s;
                    n += 1;
                }
            }
            None => {
                dst.push(s);
                n += 1;
            }
        }
    }
    n
}

/// Übernimmt Vorlagen der genannten Arten aus einem anderen Dokument (`overwrite`: gleichnamige ersetzen).
/// Rückgabe: Anzahl neu angelegter oder ersetzter Vorlagen.
pub fn load_styles(doc: &mut Doc, from: &Doc, kinds: &[StyleKind], overwrite: bool) -> usize {
    let mut n = 0;
    for kind in kinds {
        let f = &from.styles;
        n += match kind {
            StyleKind::Para => merge_vec(&mut doc.styles.para, f.para.clone(), &|x| x.name.clone(), overwrite),
            StyleKind::Char => merge_vec(&mut doc.styles.chr, f.chr.clone(), &|x| x.name.clone(), overwrite),
            StyleKind::Page => {
                let wanted: Vec<&PageStyle> = f.page.iter().filter(|s| overwrite || doc.styles.page_style(&s.name).is_none()).collect();
                let mut src: Vec<PageStyle> = Vec::new();
                for s in wanted {
                    let mut s = s.clone();
                    s.p = copy_page_props(doc, &s.p, Some(from));
                    src.push(s);
                }
                let k = merge_vec(&mut doc.styles.page, src, &|x| x.name.clone(), overwrite);
                doc.gc();
                k
            }
            StyleKind::List => merge_vec(&mut doc.styles.list, f.list.clone(), &|x| x.name.clone(), overwrite),
            StyleKind::Frame => merge_vec(&mut doc.styles.frame, f.frame.clone(), &|x| x.name.clone(), overwrite),
            StyleKind::Table => merge_vec(&mut doc.styles.table, f.table.clone(), &|x| x.name.clone(), overwrite),
        };
    }
    n
}

// ---------------------------------------------------------------- Seitenvorlage und Umbrüche an einer Stelle

/// Wendet die Seitenvorlage ab der Stelle an: im ersten Block des Haupttexts gilt sie für die erste Seite
/// (`Settings::first_page_style`), sonst beginnt am Absatz (bzw. an der Tabelle) eine neue Seite mit dieser Vorlage.
pub fn apply_page_style(doc: &mut Doc, pos: Pos, name: &str) {
    if pos.s != BODY || !exists(doc, StyleKind::Page, name) {
        return;
    }
    let pos = doc.clamp(pos);
    if pos.b == 0 {
        doc.set.first_page_style = name.to_string();
        let st = doc.story_mut(BODY);
        if let Some(p) = st.para_mut(0) {
            if p.p.page_style.is_some() {
                p.p.page_style = None;
                p.p.page_number = None;
                p.p.break_before = None;
            }
        }
        if let Some(t) = st.table_mut(0) {
            t.p.page_style = String::new();
            t.p.break_before = Break::None;
        }
        return;
    }
    let st = doc.story_mut(BODY);
    if let Some(p) = st.para_mut(pos.b) {
        p.p.break_before = Some(Break::Page);
        p.p.page_style = Some(name.to_string());
    } else if let Some(t) = st.table_mut(pos.b) {
        t.p.break_before = Break::Page;
        t.p.page_style = name.to_string();
    }
}

fn break_at(doc: &mut Doc, pos: Pos, br: Break, style: Option<&str>, number: Option<u32>) -> Pos {
    if pos.s != BODY || !doc.stories.contains_key(&pos.s) {
        return doc.clamp(pos);
    }
    let pos = para_pos(doc, pos);
    let page = br == Break::Page;
    let apply = |q: &mut Para| {
        q.p.break_before = Some(br);
        q.p.page_style = if page { style.filter(|s| !s.is_empty()).map(String::from) } else { None };
        q.p.page_number = if page { number.filter(|n| *n > 0) } else { None };
    };
    let st = doc.story_mut(pos.s);
    let Some(p) = st.para_mut(pos.b) else { return pos };
    if pos.o == 0 {
        apply(p);
        return pos;
    }
    let mut tail = p.split_off(pos.o);
    p.p.break_after = None;
    apply(&mut tail);
    st.blocks.insert(pos.b + 1, Block::para(tail));
    Pos::new(pos.s, pos.b + 1, 0)
}

/// Einfügen ▸ Seitenumbruch: teilt den Absatz bei `pos`; der zweite Teil beginnt auf einer neuen Seite (optional mit
/// Seitenvorlage und neuer Seitennummer). Am Absatzanfang bekommt der Absatz selbst den Umbruch. Nur im Haupttext.
pub fn page_break(doc: &mut Doc, pos: Pos, style: Option<&str>, number: Option<u32>) -> Pos {
    break_at(doc, pos, Break::Page, style, number)
}

/// Einfügen ▸ Spaltenumbruch (wie [`page_break`]).
pub fn column_break(doc: &mut Doc, pos: Pos) -> Pos {
    break_at(doc, pos, Break::Column, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::notes::{ensure_header, HfSlot};
    use crate::ownwrite::table::{insert_table, tests::check, TableOpts};

    fn doc_with(lines: &[&str]) -> Doc {
        let mut d = Doc::new();
        d.story_mut(BODY).blocks = lines.iter().map(|t| Block::para(Para::with_text("Standard", t))).collect();
        d
    }

    #[test]
    fn bedingte_vorlage_greift_im_zusammenhang() {
        let mut d = doc_with(&["Text"]);
        new_style(&mut d, StyleKind::Para, "Bedingt", "Textkörper").unwrap();
        new_style(&mut d, StyleKind::Para, "In Tabelle", "Textkörper").unwrap();
        new_style(&mut d, StyleKind::Para, "Ebene Zwei", "Textkörper").unwrap();
        let st = d.styles.para.iter_mut().find(|s| s.name == "Bedingt").unwrap();
        st.conds = vec![
            StyleCond { ctx: CondCtx::Table, level: 1, style: "In Tabelle".into() },
            StyleCond { ctx: CondCtx::Outline, level: 2, style: "Ebene Zwei".into() },
            StyleCond { ctx: CondCtx::Footnote, level: 1, style: "gibt es nicht".into() },
        ];
        let p = Para::with_text("Bedingt", "x");
        // im Haupttext keine Bedingung
        assert_eq!(cond_style(&d, BODY, &p), None);
        // in einer Tabellenzelle
        let at = Pos::body(0, 0);
        insert_table(&mut d, at, 2, 2, &TableOpts::default());
        let cell_story = d.stories.keys().copied().find(|s| matches!(d.owner(*s), Owner::Cell { .. })).unwrap();
        assert_eq!(cond_style(&d, cell_story, &p).as_deref(), Some("In Tabelle"));
        // unbekannte Zielvorlage wird übergangen; eigene Vorlage ohne Bedingung bleibt
        assert_eq!(cond_style(&d, BODY, &Para::with_text("Standard", "x")), None);
    }

    #[test]
    fn automatisch_aktualisieren_uebernimmt_formatierung() {
        let mut d = doc_with(&["Eins"]);
        new_style(&mut d, StyleKind::Para, "Auto", "Textkörper").unwrap();
        d.styles.para.iter_mut().find(|s| s.name == "Auto").unwrap().auto_update = true;
        d.story_mut(BODY).para_mut(0).unwrap().style = "Auto".into();
        // direkte Absatzformatierung
        super::super::edit::set_para(&mut d, Pos::body(0, 0), Pos::body(0, 0), &ParaProps { align: Some(Align::Center), ..Default::default() });
        assert_eq!(auto_update(&mut d, Pos::body(0, 0), Pos::body(0, 0)), 1);
        assert_eq!(d.styles.para_style("Auto").unwrap().p.align, Some(Align::Center));
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().p.align, None);
        // ohne Schalter passiert nichts
        d.styles.para.iter_mut().find(|s| s.name == "Auto").unwrap().auto_update = false;
        super::super::edit::set_para(&mut d, Pos::body(0, 0), Pos::body(0, 0), &ParaProps { align: Some(Align::Right), ..Default::default() });
        assert_eq!(auto_update(&mut d, Pos::body(0, 0), Pos::body(0, 0)), 0);
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().p.align, Some(Align::Right));
    }

    #[test]
    fn arten_namen_und_baum() {
        assert_eq!(StyleKind::Para.label(), "Absatzvorlagen");
        assert_eq!(StyleKind::Table.label(), "Tabellenvorlagen");
        assert_eq!(StyleKind::ALL.len(), 6);
        let mut d = Doc::new();
        for k in StyleKind::ALL {
            let n = names(&d, k);
            assert!(!n.is_empty());
            assert!(exists(&d, k, &n[0]) && !exists(&d, k, "Gibt es nicht"));
        }
        new_style(&mut d, StyleKind::Para, "Zeta", "Textkörper").unwrap();
        new_style(&mut d, StyleKind::Para, "Alpha", "Textkörper").unwrap();
        new_style(&mut d, StyleKind::Para, "Tief", "Alpha").unwrap();
        let t = tree(&d, StyleKind::Para);
        assert_eq!(t.len(), d.styles.para.len());
        let pos = |n: &str| t.iter().position(|(x, _)| x == n).unwrap();
        assert_eq!(t[pos("Standard")].1, 0);
        assert_eq!(t[pos("Textkörper")].1, 1);
        assert_eq!(t[pos("Alpha")].1, 2);
        assert_eq!(t[pos("Tief")].1, 3);
        assert!(pos("Alpha") < pos("Tief") && pos("Tief") < pos("Zeta"));
        // flach bei anderen Arten, alphabetisch
        let f = tree(&d, StyleKind::Page);
        assert!(f.iter().all(|(_, depth)| *depth == 0));
        let mut sorted = f.iter().map(|(n, _)| n.to_lowercase()).collect::<Vec<_>>();
        let orig = sorted.clone();
        sorted.sort();
        assert_eq!(sorted, orig);
        // Zyklus und fehlende Eltern gehen nicht verloren und hängen nicht
        d.styles.para.iter_mut().find(|s| s.name == "Alpha").unwrap().parent = "Tief".into();
        d.styles.para.iter_mut().find(|s| s.name == "Zeta").unwrap().parent = "Zeta".into();
        d.styles.para.iter_mut().find(|s| s.name == "Tief").unwrap().parent = "Fehlt".into();
        let t = tree(&d, StyleKind::Para);
        assert_eq!(t.len(), d.styles.para.len());
        let c = tree(&d, StyleKind::Char);
        assert_eq!(c.len(), d.styles.chr.len());
    }

    #[test]
    fn neu_anlegen_und_fehler() {
        let mut d = Doc::new();
        assert_eq!(new_style(&mut d, StyleKind::Para, "", ""), Err("Name fehlt".into()));
        assert_eq!(new_style(&mut d, StyleKind::Para, "   ", ""), Err("Name fehlt".into()));
        assert_eq!(new_style(&mut d, StyleKind::Para, "Standard", ""), Err("Name schon vergeben".into()));
        assert_eq!(new_style(&mut d, StyleKind::Char, "Betont", ""), Err("Name schon vergeben".into()));
        for k in StyleKind::ALL {
            new_style(&mut d, k, " Neu ", "Standard").unwrap();
            assert!(exists(&d, k, "Neu"));
            assert_eq!(is_user(&d, k, "Neu"), Some(true));
            assert_eq!(new_style(&mut d, k, "Neu", ""), Err("Name schon vergeben".into()));
        }
        let s = d.styles.para_style("Neu").unwrap();
        assert_eq!((s.parent.as_str(), s.cat), ("Standard", StyleCat::Custom));
        // unbekannter Elternname → keine Eltern
        new_style(&mut d, StyleKind::Para, "Waise", "Fehlt").unwrap();
        assert_eq!(d.styles.para_style("Waise").unwrap().parent, "");
        // Seitenvorlage nach Vorbild mit Kopfzeile bekommt eigene Story
        ensure_header(&mut d, "Standard", HfSlot::All).unwrap();
        new_style(&mut d, StyleKind::Page, "Kopie", "Standard").unwrap();
        let (a, b) = (d.styles.page_style("Standard").unwrap().p.header.story, d.styles.page_style("Kopie").unwrap().p.header.story);
        assert!(a != 0 && b != 0 && a != b);
        check(&d);
        // Liste/Tabelle/Rahmen übernehmen die Eigenschaften der Vorlage
        new_style(&mut d, StyleKind::Table, "Tab", "Elegant").unwrap();
        assert_eq!(d.styles.table_style("Tab").unwrap().head, d.styles.table_style("Elegant").unwrap().head);
        new_style(&mut d, StyleKind::List, "Li", "Nummerierung 123").unwrap();
        assert_eq!(d.styles.list_style("Li").unwrap().levels.len(), 10);
        new_style(&mut d, StyleKind::Frame, "Fr", "Rahmen").unwrap();
        assert!(d.styles.frame_style("Fr").unwrap().borders.any());
    }

    /// Dokument mit einer benutzerdefinierten Vorlage jeder Art, die überall verwendet wird.
    fn verwendet() -> Doc {
        let mut d = doc_with(&["Absatz eins", "Absatz zwei", "Absatz drei"]);
        for k in StyleKind::ALL {
            new_style(&mut d, k, "Mein", if k == StyleKind::Para { "Textkörper" } else { "" }).unwrap();
        }
        new_style(&mut d, StyleKind::Para, "Kind", "Mein").unwrap();
        new_style(&mut d, StyleKind::Char, "KindZ", "Mein").unwrap();
        d.styles.para.iter_mut().find(|s| s.name == "Textkörper").unwrap().next = "Mein".into();
        {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            p.style = "Mein".into();
            p.p.page_style = Some("Mein".into());
            p.p.list = Some("Mein".into());
            p.restyle(0, 3, &mut |a| a.cs = "Mein".into());
        }
        d.story_mut(BODY).para_mut(1).unwrap().style = "Kind".into();
        d.styles.para.iter_mut().find(|s| s.name == "Zitat").unwrap().p.page_style = Some("Mein".into());
        d.styles.para.iter_mut().find(|s| s.name == "Liste").unwrap().p.list = Some("Mein".into());
        d.styles.list.iter_mut().find(|l| l.name == "Mein").unwrap().levels[0].char_style = "Mein".into();
        d.styles.page.iter_mut().find(|s| s.name == "Standard").unwrap().next = "Mein".into();
        d.set.footnotes.para_style = "Mein".into();
        d.set.footnotes.anchor_style = "Mein".into();
        d.set.endnotes.label_style = "Mein".into();
        d.set.first_page_style = "Mein".into();
        d.set.outline_list = "Mein".into();
        insert_table(&mut d, Pos::body(2, 0), 1, 1, &TableOpts::default());
        let t = d.table_mut(BODY, 2).unwrap();
        t.p.style = "Mein".into();
        t.p.page_style = "Mein".into();
        d.sections.insert(77, Section { index: Some(IndexDef { from_styles: vec![("Mein".into(), 2)], ..Default::default() }), ..Default::default() });
        d
    }

    #[test]
    fn in_use_findet_alle_verweise() {
        let d = verwendet();
        for k in [StyleKind::Para, StyleKind::Char, StyleKind::Page, StyleKind::List, StyleKind::Table] {
            assert!(in_use(&d, k).contains("Mein"), "{k:?}");
        }
        assert!(in_use(&d, StyleKind::Frame).is_empty());
        assert!(in_use(&d, StyleKind::Para).contains("Standard"));
        assert!(in_use(&d, StyleKind::Para).contains("Textkörper"));
        assert!(!in_use(&d, StyleKind::Para).contains("Gibt es nicht"));
        let d = Doc::new();
        assert!(!in_use(&d, StyleKind::Char).contains("Betont"));
        assert!(in_use(&d, StyleKind::Char).contains("Fußnotenanker"));
        assert!(!in_use(&d, StyleKind::Table).contains("Standard"));
    }

    #[test]
    fn umbenennen_zieht_alle_verweise_nach() {
        let mut d = verwendet();
        for k in StyleKind::ALL {
            rename(&mut d, k, "Mein", "Dein").unwrap();
            assert!(exists(&d, k, "Dein") && !exists(&d, k, "Mein"), "{k:?}");
        }
        check(&d);
        let p = d.body().para(0).unwrap();
        assert_eq!(p.style, "Dein");
        assert_eq!(p.p.page_style.as_deref(), Some("Dein"));
        assert_eq!(p.p.list.as_deref(), Some("Dein"));
        assert_eq!(p.runs[0].a.cs, "Dein");
        assert_eq!(d.body().para(1).unwrap().style, "Kind");
        assert_eq!(d.styles.para_style("Kind").unwrap().parent, "Dein");
        assert_eq!(d.styles.char_style("KindZ").unwrap().parent, "Dein");
        assert_eq!(d.styles.para_style("Textkörper").unwrap().next, "Dein");
        assert_eq!(d.styles.para_style("Zitat").unwrap().p.page_style.as_deref(), Some("Dein"));
        assert_eq!(d.styles.para_style("Liste").unwrap().p.list.as_deref(), Some("Dein"));
        assert_eq!(d.styles.list_style("Dein").unwrap().levels[0].char_style, "Dein");
        assert_eq!(d.styles.page_style("Standard").unwrap().next, "Dein");
        assert_eq!((d.set.footnotes.para_style.as_str(), d.set.footnotes.anchor_style.as_str(), d.set.endnotes.label_style.as_str()), ("Dein", "Dein", "Dein"));
        assert_eq!((d.set.first_page_style.as_str(), d.set.outline_list.as_str()), ("Dein", "Dein"));
        let t = d.body().table(2).unwrap();
        assert_eq!((t.p.style.as_str(), t.p.page_style.as_str()), ("Dein", "Dein"));
        assert_eq!(d.sections[&77].index.as_ref().unwrap().from_styles, vec![("Dein".to_string(), 2)]);
        assert!(in_use(&d, StyleKind::Para).contains("Dein") && !in_use(&d, StyleKind::Para).contains("Mein"));
        // Fehler
        assert_eq!(rename(&mut d, StyleKind::Para, "Dein", ""), Err("Name fehlt".into()));
        assert_eq!(rename(&mut d, StyleKind::Para, "Dein", "Standard"), Err("Name schon vergeben".into()));
        assert_eq!(rename(&mut d, StyleKind::Para, "Standard", "Neu"), Err("Mitgelieferte Vorlagen können nicht umbenannt werden".into()));
        assert!(rename(&mut d, StyleKind::Para, "Fehlt", "Neu").is_err());
        assert_eq!(rename(&mut d, StyleKind::Para, "Dein", "Dein"), Ok(()));
        assert_eq!(rename(&mut d, StyleKind::Para, "Dein", " Zack "), Ok(()));
        assert!(exists(&d, StyleKind::Para, "Zack"));
        assert_eq!(d.body().para(0).unwrap().style, "Zack");
        // Rückgängig-Stände bleiben geteilt: unbeteiligte Absätze werden nicht kopiert
        let mut d2 = verwendet();
        let before = d2.clone();
        rename(&mut d2, StyleKind::Para, "Mein", "Anders").unwrap();
        let (Block::Para(a), Block::Para(b)) = (&before.body().blocks[3], &d2.body().blocks[3]) else { panic!() };
        assert!(std::sync::Arc::ptr_eq(a, b));
    }

    #[test]
    fn loeschen_faellt_auf_eltern_zurueck() {
        let mut d = verwendet();
        for k in StyleKind::ALL {
            delete(&mut d, k, "Mein").unwrap();
            assert!(!exists(&d, k, "Mein"), "{k:?}");
        }
        check(&d);
        // Absatzvorlage → Eltern „Textkörper“
        assert_eq!(d.body().para(0).unwrap().style, "Textkörper");
        assert_eq!(d.styles.para_style("Kind").unwrap().parent, "Textkörper");
        assert_eq!(d.styles.para_style("Textkörper").unwrap().next, "Textkörper");
        assert_eq!(d.set.footnotes.para_style, "Textkörper");
        assert!(d.sections[&77].index.as_ref().unwrap().from_styles.is_empty());
        // Zeichenvorlage → ohne
        let p = d.body().para(0).unwrap();
        assert!(p.runs.iter().all(|r| r.a.cs.is_empty()));
        assert_eq!(p.runs.len(), 1, "Runs verschmolzen");
        assert_eq!(d.styles.char_style("KindZ").unwrap().parent, "");
        assert_eq!(d.set.footnotes.anchor_style, "");
        // Seiten-/Listenzuordnungen fallen weg, Einstellungen auf Standard
        assert_eq!(p.p.page_style, None);
        assert_eq!(p.p.list, None);
        assert_eq!(d.styles.para_style("Zitat").unwrap().p.page_style, None);
        assert_eq!(d.styles.para_style("Liste").unwrap().p.list, None);
        assert_eq!(d.styles.page_style("Standard").unwrap().next, "");
        assert_eq!(d.set.first_page_style, "Standard");
        assert_eq!(d.set.outline_list, "");
        let t = d.body().table(2).unwrap();
        assert_eq!((t.p.style.as_str(), t.p.page_style.as_str()), ("", ""));
        // mitgelieferte nicht löschbar, Unbekanntes meldet Fehler
        assert_eq!(delete(&mut d, StyleKind::Para, "Standard"), Err("Mitgelieferte Vorlagen können nicht gelöscht werden".into()));
        assert_eq!(delete(&mut d, StyleKind::Table, "Elegant"), Err("Mitgelieferte Vorlagen können nicht gelöscht werden".into()));
        assert_eq!(delete(&mut d, StyleKind::Para, "Fehlt"), Err("Vorlage nicht gefunden".into()));
        // ohne Eltern → „Standard“
        new_style(&mut d, StyleKind::Para, "Solo", "").unwrap();
        d.story_mut(BODY).para_mut(1).unwrap().style = "Solo".into();
        delete(&mut d, StyleKind::Para, "Solo").unwrap();
        assert_eq!(d.body().para(1).unwrap().style, "Standard");
        // Seitenvorlage mit Kopfzeile: Story verschwindet
        new_style(&mut d, StyleKind::Page, "Seite2", "Standard").unwrap();
        ensure_header(&mut d, "Seite2", HfSlot::All).unwrap();
        let n = d.stories.len();
        delete(&mut d, StyleKind::Page, "Seite2").unwrap();
        assert_eq!(d.stories.len(), n - 1);
        check(&d);
        // Zyklus in den Eltern verursacht keine Endlosschleife
        new_style(&mut d, StyleKind::Para, "Z1", "").unwrap();
        new_style(&mut d, StyleKind::Para, "Z2", "Z1").unwrap();
        d.styles.para.iter_mut().find(|s| s.name == "Z1").unwrap().parent = "Z2".into();
        delete(&mut d, StyleKind::Para, "Z1").unwrap();
        assert_eq!(d.styles.para_style("Z2").unwrap().parent, "");
    }

    #[test]
    fn neue_vorlage_aus_auswahl() {
        let mut d = doc_with(&["Hallo Welt", "zweiter"]);
        {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            p.style = "Textkörper".into();
            p.p.align = Some(Align::Center);
            p.p.indent_left = Some(20.0);
            p.p.break_before = Some(Break::Page);
            p.p.page_style = Some("Querformat".into());
            p.restyle(0, 10, &mut |a| {
                a.p.bold = Some(true);
                a.p.size = Some(18.0);
            });
            p.restyle(0, 5, &mut |a| a.p.italic = Some(true));
        }
        assert_eq!(new_from_selection(&mut d, StyleKind::Para, "", Pos::body(0, 2)), Err("Name fehlt".into()));
        assert_eq!(new_from_selection(&mut d, StyleKind::Para, "Standard", Pos::body(0, 2)), Err("Name schon vergeben".into()));
        new_from_selection(&mut d, StyleKind::Para, "Fett Mitte", Pos::body(0, 2)).unwrap();
        check(&d);
        let s = d.styles.para_style("Fett Mitte").unwrap().clone();
        assert!(s.user);
        assert_eq!(s.parent, "Textkörper");
        assert_eq!((s.p.align, s.p.indent_left), (Some(Align::Center), Some(20.0)));
        assert_eq!((s.c.bold, s.c.size, s.c.italic), (Some(true), Some(18.0), None), "nur gemeinsame Zeichenformatierung");
        assert_eq!((s.p.break_before, s.p.page_style.clone()), (None, None), "Umbrüche gehören nicht in die Vorlage");
        let p = d.body().para(0).unwrap();
        assert_eq!(p.style, "Fett Mitte");
        assert_eq!((p.p.align, p.p.indent_left), (None, None));
        assert_eq!((p.p.break_before, p.p.page_style.as_deref()), (Some(Break::Page), Some("Querformat")));
        assert!(p.runs.iter().all(|r| r.a.p.bold.is_none() && r.a.p.size.is_none()));
        assert_eq!(p.runs[0].a.p.italic, Some(true));
        // Aussehen bleibt gleich
        let f = d.styles.para_fmt(p);
        assert_eq!((f.align, f.indent_left), (Align::Center, 20.0));
        assert!(d.styles.char_fmt(&p.style, &p.runs[1].a).bold);
        // Zeichenvorlage aus der Formatierung an der Stelle
        new_from_selection(&mut d, StyleKind::Char, "Kursiv", Pos::body(0, 3)).unwrap();
        let c = d.styles.char_style("Kursiv").unwrap();
        assert_eq!(c.c.italic, Some(true));
        assert!(c.user);
        // andere Arten und ungültige Position
        for (k, n) in [(StyleKind::Page, "S1"), (StyleKind::List, "L1"), (StyleKind::Frame, "F1"), (StyleKind::Table, "T1")] {
            new_from_selection(&mut d, k, n, Pos::body(0, 0)).unwrap();
            assert!(exists(&d, k, n));
        }
        assert_eq!(d.styles.page_style("S1").unwrap().p.w, d.styles.page_style("Querformat").unwrap().p.w, "Seitenvorlage des Absatzes");
        assert_eq!(new_from_selection(&mut d, StyleKind::Para, "Nix", Pos::new(99, 0, 0)), Err("Keine Auswahl".into()));
        assert!(!d.stories.contains_key(&99));
        check(&d);
    }

    #[test]
    fn vorlage_aktualisieren() {
        let mut d = doc_with(&["Hallo"]);
        new_style(&mut d, StyleKind::Para, "V", "Textkörper").unwrap();
        {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            p.style = "V".into();
            p.p.align = Some(Align::Right);
            p.p.break_before = Some(Break::Column);
            p.restyle(0, 5, &mut |a| a.p.color = Some(0xFF112233));
        }
        assert!(update_from_selection(&mut d, StyleKind::Para, "V", Pos::body(0, 1)));
        let s = d.styles.para_style("V").unwrap();
        assert_eq!((s.p.align, s.c.color, s.p.break_before), (Some(Align::Right), Some(0xFF112233), None));
        let p = d.body().para(0).unwrap();
        assert_eq!((p.p.align, p.p.break_before), (None, Some(Break::Column)));
        assert!(p.runs.iter().all(|r| r.a.p.color.is_none()));
        // eine andere Vorlage aus dem aktuell sichtbaren Format ableiten
        new_style(&mut d, StyleKind::Para, "W", "Textkörper").unwrap();
        assert!(update_from_selection(&mut d, StyleKind::Para, "W", Pos::body(0, 1)));
        let w = d.styles.para_style("W").unwrap();
        assert_eq!((w.p.align, w.c.color), (Some(Align::Right), Some(0xFF112233)));
        assert_eq!(w.p.space_after, None, "von Textkörper geerbt, nicht doppelt gespeichert");
        assert_eq!(d.body().para(0).unwrap().style, "W");
        // Zeichen
        new_style(&mut d, StyleKind::Char, "C", "").unwrap();
        d.story_mut(BODY).para_mut(0).unwrap().restyle(0, 3, &mut |a| a.p.bold = Some(true));
        assert!(update_from_selection(&mut d, StyleKind::Char, "C", Pos::body(0, 2)));
        assert_eq!(d.styles.char_style("C").unwrap().c.bold, Some(true));
        // nicht unterstützt / unbekannt
        assert!(!update_from_selection(&mut d, StyleKind::Page, "Standard", Pos::body(0, 0)));
        assert!(!update_from_selection(&mut d, StyleKind::Para, "Fehlt", Pos::body(0, 0)));
        check(&d);
    }

    #[test]
    fn duplizieren_und_ausblenden() {
        let mut d = Doc::new();
        let n = duplicate(&mut d, StyleKind::Para, "Überschrift 1").unwrap();
        assert_eq!(n, "Überschrift 1 Kopie");
        let (a, b) = (d.styles.para_style("Überschrift 1").unwrap(), d.styles.para_style(&n).unwrap());
        assert!(b.user && !a.user && a.c == b.c && a.p == b.p && a.parent == b.parent);
        assert_eq!(duplicate(&mut d, StyleKind::Para, "Überschrift 1").unwrap(), "Überschrift 1 Kopie 2");
        ensure_header(&mut d, "Standard", HfSlot::All).unwrap();
        let p = duplicate(&mut d, StyleKind::Page, "Standard").unwrap();
        let (h1, h2) = (d.styles.page_style("Standard").unwrap().p.header.story, d.styles.page_style(&p).unwrap().p.header.story);
        assert!(h1 != h2 && h2 != 0);
        for k in StyleKind::ALL {
            let first = names(&d, k)[0].clone();
            let c = duplicate(&mut d, k, &first).unwrap();
            assert!(exists(&d, k, &c) && is_user(&d, k, &c) == Some(true));
        }
        assert_eq!(duplicate(&mut d, StyleKind::Para, "Fehlt"), None);
        check(&d);
        set_hidden(&mut d, StyleKind::Para, "Zitat", true);
        assert!(d.styles.para_style("Zitat").unwrap().hidden);
        set_hidden(&mut d, StyleKind::Para, "Zitat", false);
        assert!(!d.styles.para_style("Zitat").unwrap().hidden);
        set_hidden(&mut d, StyleKind::Char, "Betont", true);
        set_hidden(&mut d, StyleKind::Page, "Standard", true);
        set_hidden(&mut d, StyleKind::List, LIST_BULLET, true);
        set_hidden(&mut d, StyleKind::Frame, "Rahmen", true);
        set_hidden(&mut d, StyleKind::Table, "Standard", true);
        set_hidden(&mut d, StyleKind::Para, "Fehlt", true);
        assert!(d.styles.char_style("Betont").unwrap().hidden && d.styles.page_style("Standard").unwrap().hidden && d.styles.list_style(LIST_BULLET).unwrap().hidden);
    }

    #[test]
    fn vorlagen_laden() {
        let mut src = Doc::new();
        new_style(&mut src, StyleKind::Para, "Fremd", "Textkörper").unwrap();
        src.styles.para.iter_mut().find(|s| s.name == "Fremd").unwrap().c.size = Some(33.0);
        new_style(&mut src, StyleKind::Char, "FremdZ", "").unwrap();
        src.styles.para.iter_mut().find(|s| s.name == "Zitat").unwrap().c.size = Some(44.0);
        let hs = ensure_header(&mut src, "Standard", HfSlot::All).unwrap();
        src.story_mut(hs).para_mut(0).unwrap().insert(0, "Kopf", &Attr::default());
        let mut d = Doc::new();
        let n = load_styles(&mut d, &src, &[StyleKind::Para, StyleKind::Char], false);
        assert_eq!(n, 2, "nur neue Vorlagen");
        assert_eq!(d.styles.para_style("Fremd").unwrap().c.size, Some(33.0));
        assert_eq!(d.styles.para_style("Zitat").unwrap().c.size, None);
        let n = load_styles(&mut d, &src, &[StyleKind::Para], true);
        assert_eq!(n, src.styles.para.len(), "alle ersetzt bzw. neu");
        assert_eq!(d.styles.para_style("Zitat").unwrap().c.size, Some(44.0));
        assert_eq!(load_styles(&mut d, &src, &[], true), 0);
        // Seitenvorlage mit Kopfzeile: Story wird ins Zieldokument kopiert
        let n = load_styles(&mut d, &src, &[StyleKind::Page], true);
        assert!(n > 0);
        let h = d.styles.page_style("Standard").unwrap().p.header.story;
        assert!(h != 0 && d.stories.contains_key(&h));
        assert_eq!(d.story(h).para(0).unwrap().text(), "Kopf");
        check(&d);
        // ohne Überschreiben bleiben vorhandene Seitenvorlagen und es entstehen keine Waisen
        let before = d.stories.len();
        assert_eq!(load_styles(&mut d, &src, &[StyleKind::Page], false), 0);
        assert_eq!(d.stories.len(), before);
        for k in StyleKind::ALL {
            load_styles(&mut d, &src, &[k], true);
        }
        check(&d);
    }

    #[test]
    fn seitenvorlage_an_einer_stelle() {
        let mut d = doc_with(&["eins", "zwei", "drei"]);
        apply_page_style(&mut d, Pos::body(0, 2), "Querformat");
        assert_eq!(d.set.first_page_style, "Querformat");
        assert_eq!(d.body().para(0).unwrap().p.break_before, None);
        apply_page_style(&mut d, Pos::body(1, 2), "Linke Seite");
        let p = d.body().para(1).unwrap();
        assert_eq!((p.p.break_before, p.p.page_style.as_deref()), (Some(Break::Page), Some("Linke Seite")));
        // erster Block hatte schon einen Umbruch: wird zur Einstellung der ersten Seite
        d.story_mut(BODY).para_mut(0).unwrap().p.page_style = Some("X".into());
        d.story_mut(BODY).para_mut(0).unwrap().p.break_before = Some(Break::Page);
        apply_page_style(&mut d, Pos::body(0, 0), "Standard");
        assert_eq!(d.set.first_page_style, "Standard");
        assert_eq!(d.body().para(0).unwrap().p.page_style, None);
        // unbekannte Vorlage, andere Story: nichts
        let before = d.clone();
        apply_page_style(&mut d, Pos::body(2, 0), "Gibt es nicht");
        apply_page_style(&mut d, Pos::new(99, 0, 0), "Standard");
        assert_eq!(d, before);
        // Tabelle
        insert_table(&mut d, Pos::body(2, 0), 1, 1, &TableOpts::default());
        apply_page_style(&mut d, Pos::body(2, 0), "Querformat");
        assert_eq!((d.body().table(2).unwrap().p.break_before, d.body().table(2).unwrap().p.page_style.as_str()), (Break::Page, "Querformat"));
        check(&d);
    }

    #[test]
    fn umbrueche() {
        let mut d = doc_with(&["Hallo Welt", "zwei"]);
        d.story_mut(BODY).para_mut(0).unwrap().p.align = Some(Align::Center);
        let p = page_break(&mut d, Pos::body(0, 5), Some("Querformat"), Some(3));
        check(&d);
        assert_eq!(p, Pos::body(1, 0));
        assert_eq!(d.body().para(0).unwrap().text(), "Hallo");
        let t = d.body().para(1).unwrap();
        assert_eq!(t.text(), " Welt");
        assert_eq!((t.p.break_before, t.p.page_style.as_deref(), t.p.page_number, t.p.align), (Some(Break::Page), Some("Querformat"), Some(3), Some(Align::Center)));
        assert_eq!(d.body().para(0).unwrap().p.break_before, None);
        // am Absatzanfang: der Absatz selbst bekommt den Umbruch, es entsteht kein leerer Absatz
        let p = page_break(&mut d, Pos::body(2, 0), None, None);
        assert_eq!((p, d.body().len()), (Pos::body(2, 0), 3));
        assert_eq!(d.body().para(2).unwrap().p.break_before, Some(Break::Page));
        assert_eq!(d.body().para(2).unwrap().p.page_style, None);
        // am Ende: leerer Absatz mit Umbruch
        let p = page_break(&mut d, Pos::body(2, 4), None, Some(0));
        assert_eq!((p, d.body().len()), (Pos::body(3, 0), 4));
        assert!(d.body().para(3).unwrap().is_empty());
        assert_eq!(d.body().para(3).unwrap().p.page_number, None);
        // Spaltenumbruch ignoriert Seitenvorlage
        let p = column_break(&mut d, Pos::body(1, 2));
        assert_eq!(p, Pos::body(2, 0));
        assert_eq!(d.body().para(2).unwrap().p.break_before, Some(Break::Column));
        assert_eq!(d.body().para(1).unwrap().p.break_before, Some(Break::Page));
        // Umbruch nach schon vorhandenem „Umbruch danach“ wandert nicht doppelt
        d.story_mut(BODY).para_mut(0).unwrap().p.break_after = Some(Break::Page);
        page_break(&mut d, Pos::body(0, 2), None, None);
        assert_eq!(d.body().para(0).unwrap().p.break_after, None);
        check(&d);
        // nicht im Haupttext / ungültig
        let before = d.clone();
        assert_eq!(page_break(&mut d, Pos::new(99, 0, 0), None, None), Pos::new(99, 0, 0));
        assert_eq!(d, before);
        let mut d = doc_with(&["x"]);
        insert_table(&mut d, Pos::body(0, 0), 1, 1, &TableOpts::default());
        let cs = d.body().table(0).unwrap().cell(0, 0).unwrap().story;
        let before = d.clone();
        assert_eq!(page_break(&mut d, Pos::new(cs, 0, 0), None, None), Pos::new(cs, 0, 0));
        assert_eq!(d, before);
        // Position auf Tabelle: Absatz dahinter
        let p = page_break(&mut d, Pos::body(0, 0), None, None);
        assert_eq!(p.b, 1);
        check(&d);
    }
}
