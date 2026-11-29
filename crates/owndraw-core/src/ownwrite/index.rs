//! Verzeichnisse: Inhalts-, Stichwort-, Abbildungs-, Tabellen-, Benutzer- und Literaturverzeichnis erzeugen/aktualisieren.
//!
//! Ein Verzeichnis ist ein Bereich ([`Section`] mit [`IndexDef`]); die erzeugten Absätze tragen [`Para::sec`].
//! Seitenzahlen kommen aus einem fertigen [`Layout`] (der Satz des Dokuments, wie es vor dem Aktualisieren aussah);
//! unbekannte Seiten erscheinen als „?“.

use super::fields::display_text;
use super::layout::Layout;
use super::model::*;
use super::numbering::Numbers;
use super::props::{ParaProps, Tab, TabKind};
use std::collections::HashMap;

/// Kurzverweis auf eine Quelle: „[key]“, ohne Kurzbezeichnung „(Müller 2020)“.
pub fn cite_text(src: &Source) -> String {
    let key = src.key.trim();
    if !key.is_empty() {
        return format!("[{key}]");
    }
    let a = src.author.split([',', ';']).next().unwrap_or("").trim();
    let a = a.rsplit(' ').next().unwrap_or(a);
    match (a.is_empty(), src.year.trim().is_empty()) {
        (true, _) => format!("({})", src.title.trim()),
        (false, true) => format!("({a})"),
        (false, false) => format!("({a} {})", src.year.trim()),
    }
}

/// Eintrag im Literaturverzeichnis: „[key] Autor (Jahr). Titel. Verlag, Ort. S. 1–2. URL“.
pub fn source_entry(src: &Source) -> String {
    let t = |s: &str| s.trim().to_string();
    let mut parts: Vec<String> = Vec::new();
    if !src.key.trim().is_empty() {
        parts.push(format!("[{}]", src.key.trim()));
    }
    let mut head = t(&src.author);
    if !src.year.trim().is_empty() {
        if !head.is_empty() {
            head.push(' ');
        }
        head.push_str(&format!("({})", src.year.trim()));
    }
    if !head.is_empty() {
        if !head.ends_with('.') {
            head.push('.');
        }
        parts.push(head);
    }
    let title = t(&src.title);
    if !title.is_empty() {
        parts.push(if title.ends_with(['.', '?', '!']) { title } else { format!("{title}.") });
    }
    let place: Vec<String> = [t(&src.publisher), t(&src.place)].into_iter().filter(|s| !s.is_empty()).collect();
    if !place.is_empty() {
        parts.push(format!("{}.", place.join(", ")));
    }
    if !src.pages.trim().is_empty() {
        parts.push(format!("S. {}.", src.pages.trim()));
    }
    if !src.url.trim().is_empty() {
        parts.push(t(&src.url));
    }
    parts.join(" ")
}

// ---------------------------------------------------------------- Sammeln

/// Ein Eintrag des Verzeichnisses vor dem Erzeugen des Absatzes.
struct Entry {
    text: String,
    style: String,
    /// Absatz, auf den der Eintrag zeigt (für Links).
    target: Option<(u32, usize)>,
    /// Seitenangabe nach dem Tabulator.
    page: Option<String>,
    indent: f32,
}

impl Entry {
    fn new(text: String, style: &str) -> Entry {
        Entry { text, style: style.to_string(), target: None, page: None, indent: 0.0 }
    }
}

/// Sortierschlüssel: deutsche Sortierung (ä=a, ö=o, ü=u, ß=ss, Groß-/Kleinschreibung egal).
fn german_key(s: &str) -> String {
    s.trim()
        .chars()
        .flat_map(|c| match c {
            'ä' | 'Ä' => "a".chars().collect::<Vec<_>>(),
            'ö' | 'Ö' => vec!['o'],
            'ü' | 'Ü' => vec!['u'],
            'ß' => vec!['s', 's'],
            c => c.to_lowercase().collect(),
        })
        .collect()
}

/// Beschriftung der Seite mit Index `i` (ab 0).
fn page_name(lay: &Layout, i: usize) -> String {
    lay.pages.get(i).map(|p| p.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| (i + 1).to_string())
}

/// Seite, auf der der Block beginnt, als Beschriftung („?“ = unbekannt).
fn page_of(lay: &Layout, s: u32, b: usize) -> String {
    lay.page_of_block(s, b).map(|i| page_name(lay, i)).unwrap_or_else(|| "?".into())
}

/// Seitenliste „3, 7–9“: Folgen ab drei aufeinanderfolgenden Seiten werden zum Bereich zusammengefasst.
fn page_list(lay: &Layout, pages: &[Option<usize>]) -> String {
    let mut known: Vec<usize> = pages.iter().flatten().copied().collect();
    known.sort_unstable();
    known.dedup();
    if known.is_empty() {
        return "?".into();
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < known.len() {
        let mut j = i;
        while j + 1 < known.len() && known[j + 1] == known[j] + 1 {
            j += 1;
        }
        if j - i >= 2 {
            out.push(format!("{}–{}", page_name(lay, known[i]), page_name(lay, known[j])));
        } else {
            out.extend(known[i..=j].iter().map(|p| page_name(lay, *p)));
        }
        i = j + 1;
    }
    out.join(", ")
}

/// Absätze, die in Verzeichnisse eingehen: Lesereihenfolge, ohne Kopf-/Fußzeilen und ohne Verzeichnisabsätze.
fn counted_paras(doc: &Doc) -> Vec<(u32, usize)> {
    let mut cache: HashMap<u32, bool> = HashMap::new();
    let mut v = Vec::new();
    for (s, b) in doc.reading_order() {
        let ok = *cache.entry(s).or_insert_with(|| !matches!(doc.root_owner(s).1, Owner::Header(_) | Owner::Footer(_) | Owner::Orphan));
        let Some(p) = doc.story(s).para(b) else { continue };
        if !ok || (p.sec != 0 && doc.sections.get(&p.sec).is_some_and(|x| x.index.is_some())) {
            continue;
        }
        v.push((s, b));
    }
    v
}

fn collect(doc: &Doc, def: &IndexDef, lay: &Layout) -> Vec<Entry> {
    let nums = Numbers::new(doc);
    let paras = counted_paras(doc);
    let page = |s: u32, b: usize| if def.page_numbers { Some(page_of(lay, s, b)) } else { None };
    let mut out: Vec<Entry> = Vec::new();
    match def.kind {
        IndexKind::Toc => {
            let maxl = if def.levels == 0 { 10 } else { def.levels.min(10) };
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                let style = |l: u8| format!("Inhaltsverzeichnis {}", l.clamp(1, 10));
                if s == BODY {
                    let ol = if def.from_outline { doc.styles.para_fmt(p).outline_level } else { 0 };
                    let lvl = if (1..=maxl).contains(&ol) { Some(ol) } else { def.from_styles.iter().find(|(n, _)| *n == p.style).map(|(_, l)| (*l).clamp(1, 10)) };
                    if let Some(l) = lvl {
                        let text = display_text(doc, &nums, s, b);
                        let text = text.trim();
                        let num = nums.number(s, b).unwrap_or("");
                        let full = if num.is_empty() { text.to_string() } else { format!("{num} {text}").trim().to_string() };
                        if !full.is_empty() {
                            out.push(Entry { target: Some((s, b)), page: page(s, b), ..Entry::new(full, &style(l)) });
                        }
                    }
                }
                if def.from_marks {
                    for (_, i) in p.inlines() {
                        if let Inline::IndexMark { entry, index, level, .. } = i {
                            if index == "toc" && !entry.trim().is_empty() {
                                out.push(Entry { target: Some((s, b)), page: page(s, b), ..Entry::new(entry.trim().to_string(), &style((*level).max(1))) });
                            }
                        }
                    }
                }
            }
        }
        IndexKind::Figures | IndexKind::Tables => {
            let default = if def.kind == IndexKind::Figures { "Abbildung" } else { "Tabelle" };
            let want = if def.cat.trim().is_empty() { default } else { def.cat.trim() }.to_lowercase();
            let style = if def.kind == IndexKind::Figures { "Abbildungsverzeichnis 1" } else { "Tabellenverzeichnis 1" };
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                if p.inlines().iter().any(|(_, i)| matches!(i, Inline::Field(Field::Seq { cat }) if cat.trim().to_lowercase() == want)) {
                    let text = display_text(doc, &nums, s, b);
                    out.push(Entry { target: Some((s, b)), page: page(s, b), ..Entry::new(text.trim().to_string(), style) });
                }
            }
        }
        IndexKind::User => {
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                for (_, i) in p.inlines() {
                    if let Inline::IndexMark { entry, index, .. } = i {
                        if *index == def.name && !entry.trim().is_empty() {
                            out.push(Entry { target: Some((s, b)), page: page(s, b), ..Entry::new(entry.trim().to_string(), "Benutzerverzeichnis 1") });
                        }
                    }
                }
            }
        }
        IndexKind::Bibliography => {
            let mut seen: Vec<u32> = Vec::new();
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                for (_, i) in p.inlines() {
                    if let Inline::Field(Field::Cite { source }) = i {
                        if !seen.contains(source) {
                            seen.push(*source);
                            if let Some(src) = doc.sources.iter().find(|x| x.id == *source) {
                                out.push(Entry::new(source_entry(src), "Literaturverzeichnis 1"));
                            }
                        }
                    }
                }
            }
        }
        IndexKind::Alphabetical => {
            struct Mark {
                main: String,
                sub: Option<String>,
                page: Option<usize>,
            }
            let mut marks: Vec<Mark> = Vec::new();
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                for (_, i) in p.inlines() {
                    if let Inline::IndexMark { entry, key, index, .. } = i {
                        let (e, k) = (entry.trim(), key.trim());
                        if !index.is_empty() || (e.is_empty() && k.is_empty()) {
                            continue;
                        }
                        let (main, sub) = if k.is_empty() { (e, None) } else { (k, Some(e).filter(|x| !x.is_empty())) };
                        marks.push(Mark { main: main.to_string(), sub: sub.map(str::to_string), page: lay.page_of_block(s, b) });
                    }
                }
            }
            marks.sort_by(|a, b| (german_key(&a.main), a.main.as_str(), a.sub.as_deref().map(german_key)).cmp(&(german_key(&b.main), b.main.as_str(), b.sub.as_deref().map(german_key))));
            let pages = |ms: &[&Mark]| if def.page_numbers { Some(page_list(lay, &ms.iter().map(|m| m.page).collect::<Vec<_>>())) } else { None };
            let (mut i, mut last) = (0, None);
            while i < marks.len() {
                let k = german_key(&marks[i].main);
                let mut j = i;
                while j < marks.len() && german_key(&marks[j].main) == k {
                    j += 1;
                }
                let group = &marks[i..j];
                let letter = k.chars().next().filter(|c| c.is_alphabetic()).map(|c| c.to_uppercase().next().unwrap_or(c)).unwrap_or('#');
                if last != Some(letter) {
                    out.push(Entry::new(letter.to_string(), "Stichwortverzeichnis Trenner"));
                    last = Some(letter);
                }
                let own: Vec<&Mark> = group.iter().filter(|m| m.sub.is_none()).collect();
                out.push(Entry { page: if own.is_empty() { None } else { pages(&own) }, ..Entry::new(group[0].main.clone(), "Stichwortverzeichnis 1") });
                let subs: Vec<&Mark> = group.iter().filter(|m| m.sub.is_some()).collect();
                let mut a = 0;
                while a < subs.len() {
                    let sk = german_key(subs[a].sub.as_deref().unwrap_or(""));
                    let mut z = a;
                    while z < subs.len() && german_key(subs[z].sub.as_deref().unwrap_or("")) == sk {
                        z += 1;
                    }
                    out.push(Entry { page: pages(&subs[a..z]), indent: 14.0, ..Entry::new(subs[a].sub.clone().unwrap_or_default(), "Stichwortverzeichnis 1") });
                    a = z;
                }
                i = j;
            }
        }
    }
    out
}

/// Erzeugt Titel- und Eintragsabsätze (vergibt dabei Kennungen für Linkziele).
fn build(doc: &mut Doc, sec: u32, def: &IndexDef, lay: &Layout) -> Vec<Para> {
    let entries = collect(doc, def, lay);
    let width = doc.styles.page_or_default("Standard").p.content_w();
    // Linkziele bekommen eine Kennung
    let mut ids: HashMap<(u32, usize), u32> = HashMap::new();
    if def.links {
        for t in entries.iter().filter_map(|e| e.target) {
            if ids.contains_key(&t) {
                continue;
            }
            let have = doc.story(t.0).para(t.1).map(|p| p.id).unwrap_or(0);
            let id = if have != 0 {
                have
            } else {
                let n = doc.id();
                match doc.stories.get_mut(&t.0).and_then(|st| st.para_mut(t.1)) {
                    Some(p) => {
                        p.id = n;
                        n
                    }
                    None => 0,
                }
            };
            ids.insert(t, id);
        }
    }
    let title_style = match def.kind {
        IndexKind::Toc => "Inhaltsverzeichnis Überschrift",
        IndexKind::Alphabetical => "Stichwortverzeichnis Überschrift",
        IndexKind::Figures => "Abbildungsverzeichnis Überschrift",
        IndexKind::Tables => "Tabellenverzeichnis Überschrift",
        IndexKind::User => "Benutzerverzeichnis Überschrift",
        IndexKind::Bibliography => "Literaturverzeichnis Überschrift",
    };
    let mut out = Vec::new();
    if !def.title.trim().is_empty() {
        out.push(Para { sec, ..Para::with_text(title_style, &def.title) });
    }
    let fill = if def.leader == ' ' || def.leader == '\0' { None } else { Some(def.leader) };
    for e in entries {
        let mut text = e.text.clone();
        let mut props = ParaProps::default();
        if let Some(pg) = e.page.as_ref().filter(|_| def.page_numbers) {
            text.push('\t');
            text.push_str(pg);
            props.tabs = Some(vec![Tab { pos: width, kind: TabKind::Right, fill, dec: None }]);
        }
        if e.indent > 0.0 {
            props.indent_left = Some(e.indent);
        }
        let mut attr = Attr::default();
        if let Some(id) = e.target.and_then(|t| ids.get(&t)).filter(|id| **id != 0) {
            attr.link = format!("#p{id}");
        }
        out.push(Para { style: e.style, p: props, runs: vec![Run::new(&text, attr)], sec, ..Para::default() });
    }
    if out.is_empty() {
        out.push(Para { sec, ..Para::default() });
    }
    out
}

// ---------------------------------------------------------------- Verwalten

/// Story und Blockbereich `a..=b` (zusammenhängend) eines Bereichs.
fn section_range(doc: &Doc, sec: u32) -> Option<(u32, usize, usize)> {
    for (s, st) in &doc.stories {
        if let Some(a) = st.blocks.iter().position(|b| b.sec() == sec) {
            let mut e = a;
            while e + 1 < st.blocks.len() && st.blocks[e + 1].sec() == sec {
                e += 1;
            }
            return Some((*s, a, e));
        }
    }
    None
}

/// Legt an der Blockgrenze bei `pos` ein Verzeichnis an (ein Absatz wird dort geteilt) und füllt es; liefert die Bereichs-ID.
pub fn insert_index(doc: &mut Doc, pos: Pos, def: IndexDef, lay: &Layout) -> u32 {
    let pos = doc.clamp(pos);
    let id = doc.id();
    let base = if def.title.trim().is_empty() { "Verzeichnis".to_string() } else { def.title.trim().to_string() };
    let name = doc.styles.free_name(&base, &|n| doc.sections.values().any(|s| s.name == n));
    doc.sections.insert(id, Section { name, protect: def.protect, index: Some(def), ..Section::default() });
    let st = doc.story_mut(pos.s);
    let mut at = pos.b.min(st.blocks.len());
    match st.blocks.get(pos.b) {
        Some(Block::Para(p)) => {
            let len = p.len();
            if len > 0 && pos.o >= len {
                at += 1;
            } else if pos.o > 0 {
                let rest = st.para_mut(pos.b).map(|p| p.split_off(pos.o));
                if let Some(rest) = rest {
                    st.blocks.insert(pos.b + 1, Block::para(rest));
                }
                at = pos.b + 1;
            }
        }
        Some(Block::Table(_)) => {
            if pos.o > 0 {
                at += 1;
            }
        }
        None => {}
    }
    st.blocks.insert(at.min(st.blocks.len()), Block::para(Para { sec: id, ..Para::default() }));
    st.fix();
    update_index(doc, id, lay);
    id
}

/// Erzeugt den Inhalt eines Verzeichnisses neu; `false`, wenn der Bereich kein Verzeichnis ist.
pub fn update_index(doc: &mut Doc, sec: u32, lay: &Layout) -> bool {
    let Some(def) = doc.sections.get(&sec).and_then(|s| s.index.clone()) else { return false };
    let Some((s, a, b)) = section_range(doc, sec) else { return false };
    let paras = build(doc, sec, &def, lay);
    let st = doc.story_mut(s);
    let b = b.min(st.blocks.len().saturating_sub(1));
    st.blocks.splice(a..=b, paras.into_iter().map(Block::para));
    st.fix();
    true
}

/// Aktualisiert alle Verzeichnisse; liefert, wie viele es waren.
pub fn update_all(doc: &mut Doc, lay: &Layout) -> usize {
    indexes(doc).into_iter().filter(|(id, _)| update_index(doc, *id, lay)).count()
}

/// Löscht das Verzeichnis; mit `keep_text` bleiben die erzeugten Absätze als gewöhnlicher Text stehen.
pub fn remove_index(doc: &mut Doc, sec: u32, keep_text: bool) {
    if let Some((s, a, b)) = section_range(doc, sec) {
        let st = doc.story_mut(s);
        if keep_text {
            for i in a..=b.min(st.blocks.len().saturating_sub(1)) {
                if let Some(p) = st.para_mut(i) {
                    p.sec = 0;
                } else if let Some(t) = st.table_mut(i) {
                    t.sec = 0;
                }
            }
        } else {
            st.blocks.drain(a..=b.min(st.blocks.len().saturating_sub(1)));
        }
        st.fix();
    }
    doc.sections.remove(&sec);
}

/// Alle Verzeichnisse des Dokuments (Bereichs-ID, Einstellungen).
pub fn indexes(doc: &Doc) -> Vec<(u32, IndexDef)> {
    doc.sections.iter().filter_map(|(id, s)| s.index.clone().map(|d| (*id, d))).collect()
}

/// Verzeichnis, in dem die Position liegt.
pub fn index_at(doc: &Doc, pos: Pos) -> Option<u32> {
    let sec = doc.story(pos.s).blocks.get(pos.b)?.sec();
    (sec != 0 && doc.sections.get(&sec).is_some_and(|s| s.index.is_some())).then_some(sec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::layout::{Item, Line, Page};
    use crate::ownwrite::style::LIST_OUTLINE;

    fn mark(entry: &str, key: &str, index: &str) -> Inline {
        Inline::IndexMark { entry: entry.into(), key: key.into(), index: index.into(), level: 0 }
    }
    fn text_para(style: &str, text: &str, inl: Vec<Inline>) -> Para {
        let mut p = Para::with_text(style, text);
        for i in inl {
            let o = p.len();
            p.insert_inline(o, i, &Attr::default());
        }
        p
    }
    fn caption(style: &str, cat: &str, text: &str) -> Para {
        let mut p = Para::with_text(style, &format!("{cat} "));
        let o = p.len();
        p.insert_inline(o, Inline::Field(Field::Seq { cat: cat.into() }), &Attr::default());
        let o = p.len();
        p.insert(o, &format!(": {text}"), &Attr::default());
        p
    }

    /// Haupttext: Einleitung, Marken, Ziel, Schluss, Beschriftungen, Zitate.
    fn sample() -> Doc {
        let mut d = Doc::new();
        d.set.outline_list = LIST_OUTLINE.into();
        d.sources.push(Source { id: 1, key: "Mül20".into(), author: "Anna Müller".into(), year: "2020".into(), title: "Hausbau".into(), publisher: "Verlag".into(), place: "Köln".into(), url: "https://x.de".into(), ..Default::default() });
        d.sources.push(Source { id: 2, author: "Kern, Eva".into(), year: "2021".into(), title: "Gärten".into(), ..Default::default() });
        d.sources.push(Source { id: 3, author: "Nie Zitiert".into(), title: "Nichts".into(), ..Default::default() });
        let paras = vec![
            Para::with_text("Überschrift 1", "Einleitung"),
            text_para("Textkörper", "Text mit Marke ", vec![mark("Zebra", "", ""), mark("Ärger", "", ""), mark("Streifen", "Zebra", ""), mark("Eigener Punkt", "", "toc"), mark("Begriff", "", "Glossar"), Inline::Field(Field::Cite { source: 1 })]),
            Para::with_text("Überschrift 2", "Ziel"),
            Para::with_text("Überschrift 1", "Schluss"),
            caption("Abbildung", "Abbildung", "Haus"),
            caption("Tabelle", "Tabelle", "Preise"),
            text_para("Textkörper", "Zebra 4", vec![mark("Zebra", "", ""), Inline::Field(Field::Cite { source: 2 }), Inline::Field(Field::Cite { source: 1 })]),
            text_para("Textkörper", "Zebra 5", vec![mark("Zebra", "", "")]),
            text_para("Textkörper", "Zebra 6", vec![mark("Zebra", "", "")]),
            caption("Abbildung", "Abbildung", "Baum"),
        ];
        d.stories.insert(BODY, Story::from_paras(paras));
        d
    }

    fn line(s: u32, b: usize) -> Item {
        Item::Line(Line { story: s, b, root: 0, start: 0, end: 0, x: 0.0, y: 0.0, w: 0.0, h: 0.0, base: 0.0, xs: vec![0.0], segs: vec![], label: None, first: true, last: true })
    }

    /// Satz von Hand: Seite je nach Stichwort im Absatztext (`pages[i]` = Suchtexte der Seite i + 1).
    fn lay_for(d: &Doc, pages: &[&[&str]]) -> Layout {
        let mut out = Vec::new();
        for (i, needles) in pages.iter().enumerate() {
            let mut page = Page { number: i as u32 + 1, label: (i + 1).to_string(), ..Default::default() };
            for (b, blk) in d.body().blocks.iter().enumerate() {
                let t = blk.as_para().map(|p| p.text()).unwrap_or_default();
                if needles.iter().any(|n| t.contains(n)) {
                    page.items.push(line(BODY, b));
                }
            }
            out.push(page);
        }
        Layout { pages: out, ..Default::default() }.finish()
    }

    fn lay_sample(d: &Doc) -> Layout {
        lay_for(d, &[&["Einleitung", "Text mit Marke"], &["Ziel", "Haus", "Zebra 5"], &["Schluss", "Preise", "Baum", "Zebra 4", "Zebra 6"]])
    }

    fn section_texts(d: &Doc, sec: u32) -> Vec<String> {
        d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).map(|p| p.text()).collect()
    }

    #[test]
    fn zitat_und_quelleneintrag() {
        let d = sample();
        assert_eq!(cite_text(&d.sources[0]), "[Mül20]");
        assert_eq!(cite_text(&d.sources[1]), "(Kern 2021)");
        assert_eq!(cite_text(&Source { title: "T".into(), ..Default::default() }), "(T)");
        assert_eq!(cite_text(&Source { author: "Eva Kern".into(), ..Default::default() }), "(Kern)");
        assert_eq!(source_entry(&d.sources[0]), "[Mül20] Anna Müller (2020). Hausbau. Verlag, Köln. https://x.de");
        assert_eq!(source_entry(&d.sources[1]), "Kern, Eva (2021). Gärten.");
        assert_eq!(source_entry(&Source::default()), "");
        assert_eq!(source_entry(&Source { author: "Kern, E.".into(), title: "Wie?".into(), pages: "3–4".into(), ..Default::default() }), "Kern, E. Wie? S. 3–4.");
    }

    #[test]
    fn inhaltsverzeichnis_mit_seiten_und_links() {
        let mut d = sample();
        let lay = lay_sample(&d);
        let def = IndexDef { levels: 2, ..IndexDef::default() };
        let sec = insert_index(&mut d, Pos::body(0, 0), def, &Layout::default());
        // ohne Satz: Seiten unbekannt
        let t = section_texts(&d, sec);
        assert_eq!(t[0], "Inhaltsverzeichnis");
        assert_eq!(t[1], "1 Einleitung\t?");
        assert_eq!(index_at(&d, Pos::body(1, 0)), Some(sec));
        assert_eq!(index_at(&d, Pos::body(0, 0)), Some(sec));
        // neuer Satz mit verschobenen Blöcken
        let lay2 = lay_sample(&d);
        assert!(update_index(&mut d, sec, &lay2));
        let t = section_texts(&d, sec);
        assert_eq!(t, ["Inhaltsverzeichnis", "1 Einleitung\t1", "Eigener Punkt\t1", "1.1 Ziel\t2", "2 Schluss\t3"]);
        let _ = lay;
        // Vorlagen, Tabulator, Link
        let blocks: Vec<&Para> = d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).collect();
        assert_eq!(blocks[0].style, "Inhaltsverzeichnis Überschrift");
        assert_eq!(blocks[1].style, "Inhaltsverzeichnis 1");
        assert_eq!(blocks[3].style, "Inhaltsverzeichnis 2");
        let w = d.styles.page_or_default("Standard").p.content_w();
        let tab = &blocks[1].p.tabs.as_ref().unwrap()[0];
        assert_eq!((tab.pos, tab.kind, tab.fill), (w, TabKind::Right, Some('.')));
        let link = blocks[1].runs[0].a.link.clone();
        assert!(link.starts_with("#p"));
        let id: u32 = link[2..].parse().unwrap();
        let target = d.body().blocks.iter().filter_map(|b| b.as_para()).find(|p| p.text() == "Einleitung").unwrap();
        assert_eq!(target.id, id);
        // zweimal aktualisieren ändert nichts Wesentliches
        let before = section_texts(&d, sec);
        let lay3 = lay_sample(&d);
        assert_eq!(update_all(&mut d, &lay3), 1);
        assert_eq!(section_texts(&d, sec), before);
        // Ebenen 1
        let sec2 = insert_index(&mut d, Pos::body(0, 0), IndexDef { levels: 1, links: false, page_numbers: false, ..IndexDef::default() }, &lay3);
        let t = section_texts(&d, sec2);
        assert_eq!(t, ["Inhaltsverzeichnis", "1 Einleitung", "Eigener Punkt", "2 Schluss"]);
        let p = d.body().blocks[1].as_para().unwrap();
        assert!(p.runs[0].a.link.is_empty() && p.p.tabs.is_none());
    }

    #[test]
    fn verzeichnis_aus_absatzvorlagen_und_ohne_kapitelnummer() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Zitat", "Wichtiger Satz"), Para::with_text("Überschrift 1", "Kopf")]));
        let def = IndexDef { from_styles: vec![("Zitat".into(), 2)], from_outline: false, page_numbers: false, ..IndexDef::default() };
        let sec = insert_index(&mut d, Pos::body(0, 0), def, &Layout::default());
        assert_eq!(section_texts(&d, sec), ["Inhaltsverzeichnis", "Wichtiger Satz"]);
        assert_eq!(d.body().blocks[1].as_para().unwrap().style, "Inhaltsverzeichnis 2");
    }

    #[test]
    fn stichwortverzeichnis_sortierung_und_seitenliste() {
        let mut d = sample();
        let e = d.end(BODY);
        let sec = insert_index(&mut d, e, IndexDef { kind: IndexKind::Alphabetical, title: "Stichwörter".into(), ..IndexDef::default() }, &Layout::default());
        let lay = lay_sample(&d);
        assert!(update_index(&mut d, sec, &lay));
        let t = section_texts(&d, sec);
        // Ä sortiert bei A; Zebra: Seiten 1 (Marke im Text), 2, 3 → Bereich; Untereintrag „Streifen“
        assert_eq!(t, ["Stichwörter", "A", "Ärger\t1", "Z", "Zebra\t1–3", "Streifen\t1"]);
        let styles: Vec<String> = d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).map(|p| p.style.clone()).collect();
        assert_eq!(styles[1], "Stichwortverzeichnis Trenner");
        assert_eq!(styles[2], "Stichwortverzeichnis 1");
        assert!(d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).nth(5).unwrap().p.indent_left.unwrap_or(0.0) > 0.0);
        // Seitenliste: nicht zusammenhängende Seiten
        let l = lay_for(&d, &[&["Zebra 4"], &[], &["Zebra 5"], &["Zebra 6"]]);
        assert_eq!(page_list(&l, &[Some(0), Some(2), Some(3), Some(0)]), "1, 3, 4");
        assert_eq!(page_list(&l, &[Some(0), Some(1), Some(2), Some(3)]), "1–4");
        assert_eq!(page_list(&l, &[None]), "?");
        // deutsche Sortierung
        assert!(german_key("Äpfel") < german_key("Banane") && german_key("Straße") == german_key("STRASSE"));
        assert!(german_key("Öl") < german_key("Pf") && german_key("Übel") < german_key("Vogel"));
    }

    #[test]
    fn abbildungs_und_tabellenverzeichnis() {
        let mut d = sample();
        let lay = lay_sample(&d);
        let sec = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::Figures, title: "Abbildungsverzeichnis".into(), links: false, ..IndexDef::default() }, &Layout::default());
        let lay2 = lay_sample(&d);
        let _ = lay;
        update_index(&mut d, sec, &lay2);
        assert_eq!(section_texts(&d, sec), ["Abbildungsverzeichnis", "Abbildung 1: Haus\t2", "Abbildung 2: Baum\t3"]);
        assert_eq!(d.body().blocks[1].as_para().unwrap().style, "Abbildungsverzeichnis 1");
        let sec_t = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::Tables, title: "Tabellenverzeichnis".into(), ..IndexDef::default() }, &Layout::default());
        let t = section_texts(&d, sec_t);
        assert_eq!(t, ["Tabellenverzeichnis", "Tabelle 1: Preise\t?"]);
        // eigene Kategorie
        let sec_c = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::Figures, cat: "tabelle".into(), title: "X".into(), page_numbers: false, ..IndexDef::default() }, &Layout::default());
        assert_eq!(section_texts(&d, sec_c), ["X", "Tabelle 1: Preise"]);
    }

    #[test]
    fn benutzer_und_literaturverzeichnis() {
        let mut d = sample();
        let sec = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::User, name: "Glossar".into(), title: "Glossar".into(), ..IndexDef::default() }, &Layout::default());
        assert_eq!(section_texts(&d, sec), ["Glossar", "Begriff\t?"]);
        assert_eq!(d.body().blocks[1].as_para().unwrap().style, "Benutzerverzeichnis 1");
        let e = d.end(BODY);
        let bib = insert_index(&mut d, e, IndexDef { kind: IndexKind::Bibliography, title: "Literatur".into(), ..IndexDef::default() }, &Layout::default());
        // Reihenfolge der ersten Zitate: Mül20 (Absatz 1), dann Kern; „Nie Zitiert“ fehlt
        assert_eq!(section_texts(&d, bib), ["Literatur", "[Mül20] Anna Müller (2020). Hausbau. Verlag, Köln. https://x.de", "Kern, Eva (2021). Gärten."]);
        assert_eq!(d.body().blocks.iter().filter_map(|b| b.as_para()).find(|p| p.sec == bib && p.style == "Literaturverzeichnis 1").unwrap().p.tabs, None);
    }

    #[test]
    fn einfuegen_teilt_absatz_und_entfernen() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Vor Nach"), Para::with_text("Überschrift 1", "K")]));
        let sec = insert_index(&mut d, Pos::body(0, 4), IndexDef { page_numbers: false, ..IndexDef::default() }, &Layout::default());
        let texts: Vec<String> = d.body().blocks.iter().map(|b| b.as_para().unwrap().text()).collect();
        assert_eq!(texts, ["Vor ", "Inhaltsverzeichnis", "K", "Nach", "K"]);
        assert_eq!(d.body().blocks[1].sec(), sec);
        assert_eq!(d.body().blocks[3].sec(), 0);
        assert_eq!(indexes(&d).len(), 1);
        // Einfügen am Anfang und Ende
        let s2 = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::Alphabetical, ..IndexDef::default() }, &Layout::default());
        assert_eq!(d.body().blocks[0].sec(), s2);
        let e = d.end(BODY);
        let s3 = insert_index(&mut d, e, IndexDef { kind: IndexKind::Bibliography, ..IndexDef::default() }, &Layout::default());
        assert_eq!(d.body().blocks.last().unwrap().sec(), s3);
        assert_eq!(indexes(&d).len(), 3);
        // Text behalten
        remove_index(&mut d, sec, true);
        assert!(d.sections.get(&sec).is_none());
        assert_eq!(index_at(&d, Pos::body(2, 0)), None);
        assert!(d.body().blocks.iter().any(|b| b.as_para().is_some_and(|p| p.text() == "Inhaltsverzeichnis")));
        // Text entfernen
        let n = d.body().len();
        remove_index(&mut d, s2, false);
        assert!(d.body().len() < n);
        remove_index(&mut d, s3, false);
        remove_index(&mut d, 4711, false);
        assert!(indexes(&d).is_empty());
        assert!(!update_index(&mut d, 4711, &Layout::default()));
        assert!(d.body().blocks.last().unwrap().as_para().is_some());
    }

    #[test]
    fn verzeichnis_vor_tabelle_und_ungueltige_position() {
        let mut d = Doc::new();
        let cell = d.new_story("Tabelleninhalt");
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: cell, ..Default::default() }], ..Default::default() }], ..Default::default() };
        d.story_mut(BODY).blocks.insert(0, Block::table(t));
        let sec = insert_index(&mut d, Pos::body(0, 1), IndexDef::default(), &Layout::default());
        assert!(d.body().blocks[0].is_table() && d.body().blocks[1].sec() == sec);
        let sec2 = insert_index(&mut d, Pos::new(BODY, 99, 99), IndexDef::default(), &Layout::default());
        assert_ne!(sec, sec2);
        assert!(d.body().blocks.last().unwrap().as_para().is_some());
        // Namen sind eindeutig
        let names: Vec<&str> = d.sections.values().map(|s| s.name.as_str()).collect();
        assert_ne!(names[0], names[1]);
    }
}
