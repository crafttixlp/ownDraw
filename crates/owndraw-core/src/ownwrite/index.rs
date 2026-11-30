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
    if !src.editor.trim().is_empty() {
        parts.push(format!("Hrsg. {}.", src.editor.trim()));
    }
    // Zeitschrift bzw. Reihe mit Band und Monat
    let mut inn = [t(&src.journal), t(&src.series)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    if !src.volume.trim().is_empty() {
        inn = [inn, format!("Bd. {}", src.volume.trim())].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    }
    if !src.month.trim().is_empty() {
        inn = [inn, t(&src.month)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    }
    if !inn.is_empty() {
        parts.push(format!("In: {inn}."));
    }
    if !src.edition.trim().is_empty() {
        let e = src.edition.trim();
        parts.push(if e.chars().all(|c| c.is_ascii_digit()) { format!("{e}. Aufl.") } else { format!("{e}.") });
    }
    let place: Vec<String> = [t(&src.publisher), t(&src.institution), t(&src.place)].into_iter().filter(|s| !s.is_empty()).collect();
    if !place.is_empty() {
        parts.push(format!("{}.", place.join(", ")));
    }
    if !src.pages.trim().is_empty() {
        parts.push(format!("S. {}.", src.pages.trim()));
    }
    if !src.isbn.trim().is_empty() {
        parts.push(format!("ISBN {}.", src.isbn.trim()));
    }
    if !src.doi.trim().is_empty() {
        parts.push(format!("DOI {}.", src.doi.trim()));
    }
    if !src.url.trim().is_empty() {
        parts.push(t(&src.url));
    }
    if !src.note.trim().is_empty() {
        parts.push(format!("({})", src.note.trim()));
    }
    parts.join(" ")
}

// ---------------------------------------------------------------- Sammeln

/// Ein Eintrag des Verzeichnisses vor dem Erzeugen des Absatzes.
struct Entry {
    text: String,
    /// Kapitel- bzw. Listennummer (Baustein „E#“).
    num: String,
    style: String,
    /// Ebene 1..=10 (für den Aufbau je Ebene).
    level: u8,
    /// Absatz, auf den der Eintrag zeigt (für Links).
    target: Option<(u32, usize)>,
    /// Seitenangabe nach dem Tabulator: Teile mit „fett“ (Haupteinträge).
    page: Option<Vec<(String, bool)>>,
    indent: f32,
}

impl Entry {
    fn new(text: String, style: &str) -> Entry {
        Entry { text, num: String::new(), style: style.to_string(), level: 1, target: None, page: None, indent: 0.0 }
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

/// Sortier- und Gruppenschlüssel; mit `case` bleiben Groß- und Kleinschreibung getrennt (Kleinbuchstaben zuerst
/// nur bei sonst gleichem Wort).
fn sort_key(s: &str, case: bool) -> String {
    if case {
        format!("{}\u{0}{}", german_key(s), s.trim())
    } else {
        german_key(s)
    }
}

/// Schreibweise eines Stichworts nach Option (0 wie eingegeben, 1 Anfangsbuchstabe groß, 2 alles klein).
fn key_case(s: &str, mode: u8) -> String {
    match mode {
        1 => {
            let mut c = s.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        }
        2 => s.to_lowercase(),
        _ => s.to_string(),
    }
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
#[cfg(test)]
fn page_list(lay: &Layout, pages: &[Option<usize>]) -> String {
    page_parts(lay, &pages.iter().map(|p| (*p, false)).collect::<Vec<_>>(), false).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(", ")
}

/// Wie [`page_list`], aber je Teil mit „fett“ (eine Seite mit Haupteintrag; ein Bereich, wenn eine Seite darin einer ist).
fn page_parts(lay: &Layout, pages: &[(Option<usize>, bool)], ff: bool) -> Vec<(String, bool)> {
    let mut known: Vec<(usize, bool)> = Vec::new();
    for (p, m) in pages {
        let Some(p) = p else { continue };
        match known.iter_mut().find(|k| k.0 == *p) {
            Some(k) => k.1 |= *m,
            None => known.push((*p, *m)),
        }
    }
    known.sort_unstable();
    if known.is_empty() {
        return vec![("?".into(), false)];
    }
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut i = 0;
    while i < known.len() {
        let mut j = i;
        while j + 1 < known.len() && known[j + 1].0 == known[j].0 + 1 {
            j += 1;
        }
        if ff && j > i {
            // „5 f.“ (zwei Seiten) bzw. „5 ff.“ (mehr)
            out.push((format!("{} {}", page_name(lay, known[i].0), if j - i == 1 { "f." } else { "ff." }), known[i..=j].iter().any(|k| k.1)));
        } else if j - i >= 2 {
            out.push((format!("{}–{}", page_name(lay, known[i].0), page_name(lay, known[j].0)), known[i..=j].iter().any(|k| k.1)));
        } else {
            out.extend(known[i..=j].iter().map(|p| (page_name(lay, p.0), p.1)));
        }
        i = j + 1;
    }
    out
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

/// Gehört der Rahmen ins Objektverzeichnis (Formeln, Diagramme, Zeichnungen je nach Auswahl)?
fn object_kind(f: &Frame, objs: &[bool; 3]) -> bool {
    match &f.kind {
        FrameKind::Formula { .. } => objs[0],
        FrameKind::Chart { .. } => objs[1],
        FrameKind::Shape { .. } | FrameKind::Drawing { .. } | FrameKind::Fontwork { .. } => objs[2],
        _ => false,
    }
}

fn collect(doc: &Doc, def: &IndexDef, lay: &Layout) -> Vec<Entry> {
    let nums = Numbers::new(doc);
    let paras = counted_paras(doc);
    let page = |s: u32, b: usize| if def.page_numbers { Some(vec![(page_of(lay, s, b), false)]) } else { None };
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
                        let text = text.trim().to_string();
                        let num = nums.number(s, b).unwrap_or("").to_string();
                        if !text.is_empty() || !num.is_empty() {
                            out.push(Entry { num, level: l, target: Some((s, b)), page: page(s, b), ..Entry::new(text, &style(l)) });
                        }
                    }
                }
                if def.from_marks {
                    for (_, i) in p.inlines() {
                        if let Inline::IndexMark { entry, index, level, .. } = i {
                            if index == "toc" && !entry.trim().is_empty() {
                                out.push(Entry { level: (*level).clamp(1, 10), target: Some((s, b)), page: page(s, b), ..Entry::new(entry.trim().to_string(), &style((*level).max(1))) });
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
        IndexKind::Objects => {
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                for (_, i) in p.inlines() {
                    let Inline::Frame(id) = i else { continue };
                    let Some(f) = doc.frames.get(id) else { continue };
                    if object_kind(f, &def.objects) {
                        let name = if f.name.trim().is_empty() { f.label().to_string() } else { f.name.trim().to_string() };
                        out.push(Entry { target: Some((s, b)), page: page(s, b), ..Entry::new(name, "Abbildungsverzeichnis 1") });
                    }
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
            /// Eine Marke: Pfad (1. Schlüssel, 2. Schlüssel, Eintrag), Seite, Haupteintrag.
            struct Mark {
                path: Vec<String>,
                keys: Vec<String>,
                page: Option<usize>,
                main: bool,
            }
            let case = def.case_sensitive;
            let mut marks: Vec<Mark> = Vec::new();
            for (s, b) in paras {
                let Some(p) = doc.story(s).para(b) else { continue };
                for (_, i) in p.inlines() {
                    if let Inline::IndexMark { entry, key, index, key2, main, .. } = i {
                        if !index.is_empty() {
                            continue;
                        }
                        let path: Vec<String> = [key.trim(), key2.trim(), entry.trim()].into_iter().filter(|x| !x.is_empty()).map(|x| key_case(x, def.key_case)).collect();
                        if path.is_empty() {
                            continue;
                        }
                        let keys = path.iter().map(|x| sort_key(x, case)).collect();
                        marks.push(Mark { path, keys, page: lay.page_of_block(s, b), main: *main && def.main_bold });
                    }
                }
            }
            marks.sort_by(|a, b| a.keys.cmp(&b.keys));
            let ff = def.pages_ff;
            let mut last_letter = None;
            let mut emitted: Vec<String> = Vec::new();
            let mut i = 0;
            while i < marks.len() {
                // alle Marken mit demselben Pfad
                let mut j = i + 1;
                while !def.no_merge && j < marks.len() && marks[j].keys == marks[i].keys {
                    j += 1;
                }
                let m = &marks[i];
                let letter = m.keys[0].chars().next().filter(|c| c.is_alphabetic()).map(|c| c.to_uppercase().next().unwrap_or(c)).unwrap_or('#');
                if last_letter != Some(letter) {
                    out.push(Entry::new(letter.to_string(), "Stichwortverzeichnis Trenner"));
                    last_letter = Some(letter);
                    emitted.clear();
                }
                // fehlende übergeordnete Ebenen ohne eigene Seiten
                let depth = m.keys.len();
                let same = emitted.iter().zip(&m.keys).take_while(|(a, b)| a == b).count();
                emitted.truncate(same);
                // ohne Zusammenfassen steht jede Marke einzeln (auch der gleiche Pfad noch einmal)
                if def.no_merge && same == depth && depth > 0 {
                    emitted.truncate(depth - 1);
                }
                let same = if def.no_merge { same.min(depth.saturating_sub(1)) } else { same };
                for d in same..depth {
                    let pages = if d + 1 == depth && def.page_numbers {
                        Some(page_parts(lay, &marks[i..j].iter().map(|x| (x.page, x.main)).collect::<Vec<_>>(), ff))
                    } else if d + 1 < depth && def.page_numbers && def.keys_as_entries {
                        // Schlüssel als eigener Eintrag: Seiten aller Marken unter diesem Schlüssel
                        let under: Vec<(Option<usize>, bool)> = marks.iter().filter(|x| x.keys.len() > d && x.keys[..=d] == m.keys[..=d]).map(|x| (x.page, x.main)).collect();
                        Some(page_parts(lay, &under, ff))
                    } else {
                        None
                    };
                    out.push(Entry { page: pages, level: d as u8 + 1, indent: 14.0 * d as f32, ..Entry::new(m.path[d].clone(), "Stichwortverzeichnis 1") });
                    emitted.push(m.keys[d].clone());
                }
                i = j;
            }
        }
    }
    out
}

/// Baustein des Eintragsaufbaus.
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// Kapitelnummer („E#“), Eintragstext („E“), Tabulator mit Füllzeichen („T.“), Seitenzahl („#“),
    /// Hyperlink-Anfang/-Ende („LS“/„LE“), fester Text.
    Chapter,
    Entry,
    Tab(Option<char>),
    Page,
    LinkStart,
    LinkEnd,
    Text(String),
}

/// Liest einen Eintragsaufbau („LS E# E T. # LE“, Text in Anführungszeichen); Unbekanntes wird zu Text.
pub fn parse_structure(s: &str) -> Vec<Token> {
    let ch: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i].is_whitespace() {
            i += 1;
            continue;
        }
        if ch[i] == '"' {
            let mut t = String::new();
            i += 1;
            while i < ch.len() && ch[i] != '"' {
                t.push(ch[i]);
                i += 1;
            }
            i += 1;
            out.push(Token::Text(t));
            continue;
        }
        let st = i;
        while i < ch.len() && !ch[i].is_whitespace() && ch[i] != '"' {
            i += 1;
        }
        let w: String = ch[st..i].iter().collect();
        out.push(match w.as_str() {
            "E#" => Token::Chapter,
            "E" => Token::Entry,
            "#" => Token::Page,
            "LS" => Token::LinkStart,
            "LE" => Token::LinkEnd,
            "T" => Token::Tab(None),
            _ if w.starts_with('T') && w.chars().count() == 2 => Token::Tab(w.chars().nth(1)),
            _ => Token::Text(w),
        });
    }
    out
}

/// Schreibt einen Eintragsaufbau zurück (Gegenstück zu [`parse_structure`]).
pub fn structure_text(t: &[Token]) -> String {
    t.iter()
        .map(|x| match x {
            Token::Chapter => "E#".to_string(),
            Token::Entry => "E".into(),
            Token::Tab(None) => "T".into(),
            Token::Tab(Some(c)) => format!("T{c}"),
            Token::Page => "#".into(),
            Token::LinkStart => "LS".into(),
            Token::LinkEnd => "LE".into(),
            Token::Text(s) => format!("\"{s}\""),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Standardaufbau eines Eintrags.
pub fn default_structure(def: &IndexDef) -> Vec<Token> {
    let mut v = Vec::new();
    let link = def.links && def.kind != IndexKind::Alphabetical && def.kind != IndexKind::Bibliography;
    if link {
        v.push(Token::LinkStart);
    }
    if def.kind == IndexKind::Toc {
        v.push(Token::Chapter);
    }
    v.push(Token::Entry);
    if def.page_numbers && def.kind != IndexKind::Bibliography {
        let fill = if def.leader == ' ' || def.leader == '\0' { None } else { Some(def.leader) };
        v.push(Token::Tab(fill));
        v.push(Token::Page);
    }
    if link {
        v.push(Token::LinkEnd);
    }
    v
}

/// Aufbau für Ebene `level` (1..=10): eigener Eintrag aus [`IndexDef::structure`] oder der Standard.
pub fn structure_for(def: &IndexDef, level: u8) -> Vec<Token> {
    let i = (level.clamp(1, 10) - 1) as usize;
    match def.structure.get(i).filter(|s| !s.trim().is_empty()) {
        Some(s) => parse_structure(s),
        None => default_structure(def),
    }
}

/// Erzeugt Titel- und Eintragsabsätze (vergibt dabei Kennungen für Linkziele).
fn build(doc: &mut Doc, sec: u32, def: &IndexDef, lay: &Layout) -> Vec<Para> {
    let entries = collect(doc, def, lay);
    let width = doc.styles.page_or_default("Standard").p.content_w();
    let uses_link = |l: u8| structure_for(def, l).contains(&Token::LinkStart);
    // Linkziele bekommen eine Kennung
    let mut ids: HashMap<(u32, usize), u32> = HashMap::new();
    for e in entries.iter().filter(|e| uses_link(e.level)) {
        let Some(t) = e.target else { continue };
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
    let title_style = match def.kind {
        IndexKind::Toc => "Inhaltsverzeichnis Überschrift",
        IndexKind::Alphabetical => "Stichwortverzeichnis Überschrift",
        IndexKind::Figures | IndexKind::Objects => "Abbildungsverzeichnis Überschrift",
        IndexKind::Tables => "Tabellenverzeichnis Überschrift",
        IndexKind::User => "Benutzerverzeichnis Überschrift",
        IndexKind::Bibliography => "Literaturverzeichnis Überschrift",
    };
    let mut out = Vec::new();
    if !def.title.trim().is_empty() {
        out.push(Para { sec, ..Para::with_text(title_style, &def.title) });
    }
    for mut e in entries {
        // Reiter „Vorlagen“: gewählte Absatzvorlage der Ebene (Trenner bleiben schlicht)
        if e.style != "Stichwortverzeichnis Trenner" {
            if let Some(s) = def.level_styles.get(e.level.max(1) as usize - 1).filter(|s| !s.trim().is_empty() && doc.styles.para_style(s).is_some()) {
                e.style = s.clone();
            }
        }
        // Trenner (Buchstaben) im Stichwortverzeichnis bleiben schlicht
        let tokens = if e.style == "Stichwortverzeichnis Trenner" { vec![Token::Entry] } else { structure_for(def, e.level) };
        let mut props = ParaProps::default();
        let mut runs: Vec<Run> = Vec::new();
        let link = e.target.and_then(|t| ids.get(&t)).filter(|id| **id != 0).map(|id| format!("#p{id}"));
        let mut in_link = false;
        let mut tabs: Vec<Tab> = Vec::new();
        let attr = |in_link: bool| Attr { link: if in_link { link.clone().unwrap_or_default() } else { String::new() }, ..Attr::default() };
        for t in &tokens {
            match t {
                Token::LinkStart => in_link = link.is_some(),
                Token::LinkEnd => in_link = false,
                Token::Chapter => {
                    if !e.num.is_empty() {
                        runs.push(Run::new(&format!("{} ", e.num), attr(in_link)));
                    }
                }
                Token::Entry => runs.push(Run::new(&e.text, attr(in_link))),
                Token::Text(s) => runs.push(Run::new(s, attr(in_link))),
                Token::Tab(fill) => {
                    if e.page.is_none() && !tokens.iter().any(|x| matches!(x, Token::Text(_))) {
                        continue;
                    }
                    runs.push(Run::new("\t", attr(in_link)));
                    if tabs.is_empty() {
                        tabs.push(Tab { pos: width, kind: TabKind::Right, fill: *fill, dec: None });
                    }
                }
                Token::Page => {
                    if let Some(parts) = &e.page {
                        for (k, (pg, bold)) in parts.iter().enumerate() {
                            if k > 0 {
                                runs.push(Run::new(", ", attr(in_link)));
                            }
                            let mut a = attr(in_link);
                            if *bold {
                                a.p.bold = Some(true);
                            }
                            runs.push(Run::new(pg, a));
                        }
                    }
                }
            }
        }
        // Tabulator am Ende ohne Seitenzahl entfernen
        while runs.last().is_some_and(|r| r.t == "\t") {
            runs.pop();
        }
        if runs.iter().any(|r| r.t.contains('\t')) && !tabs.is_empty() {
            props.tabs = Some(tabs);
        }
        if e.indent > 0.0 {
            props.indent_left = Some(e.indent);
        }
        if runs.is_empty() {
            runs.push(Run::default());
        }
        let mut p = Para { style: e.style, p: props, runs, sec, ..Para::default() };
        p.normalize();
        out.push(p);
    }
    if out.is_empty() {
        out.push(Para { sec, ..Para::default() });
    }
    out
}

// ---------------------------------------------------------------- Konkordanzdatei

/// Eine Zeile der Konkordanzdatei.
#[derive(Clone, Debug, PartialEq)]
pub struct Concord {
    pub search: String,
    pub entry: String,
    pub key: String,
    pub key2: String,
    pub case: bool,
    pub word: bool,
}

/// Liest eine Konkordanzdatei: je Zeile „Suchbegriff;Eintrag;1. Schlüssel;2. Schlüssel;Groß/Klein;Ganze Wörter“
/// (fehlende Spalten leer bzw. 0; Zeilen mit „#“ am Anfang sind Kommentare).
pub fn parse_concordance(text: &str) -> Vec<Concord> {
    let mut v = Vec::new();
    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        let c: Vec<&str> = l.split(';').collect();
        let get = |i: usize| c.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
        let flag = |i: usize| matches!(get(i).as_str(), "1" | "ja" | "j" | "x" | "true" | "wahr");
        let search = get(0);
        if search.is_empty() {
            continue;
        }
        let entry = get(1);
        v.push(Concord { entry: if entry.is_empty() { search.clone() } else { entry }, search, key: get(2), key2: get(3), case: flag(4), word: flag(5) });
    }
    v
}

/// Fundstellen (Zeichenabstände) eines Suchbegriffs in einem Text.
fn find_all(text: &[char], needle: &[char], case: bool, word: bool) -> Vec<usize> {
    let mut v = Vec::new();
    if needle.is_empty() || needle.len() > text.len() {
        return v;
    }
    let eq = |a: char, b: char| if case { a == b } else { a.to_lowercase().eq(b.to_lowercase()) };
    let mut i = 0;
    while i + needle.len() <= text.len() {
        if needle.iter().enumerate().all(|(k, c)| eq(text[i + k], *c)) {
            // eingebettete Elemente (z. B. schon gesetzte Marken) trennen keine Wörter
            let before = text[..i].iter().rev().find(|c| **c != OBJ).is_none_or(|c| !c.is_alphanumeric());
            let after = text[i + needle.len()..].iter().find(|c| **c != OBJ).is_none_or(|c| !c.is_alphanumeric());
            if !word || (before && after) {
                v.push(i);
                i += needle.len();
                continue;
            }
        }
        i += 1;
    }
    v
}

/// Markiert alle Fundstellen der Konkordanzdatei mit Stichwort-Marken (vor dem Fundwort); schon vorhandene gleiche
/// Marken davor bleiben stehen. Liefert die Zahl neuer Marken.
pub fn apply_concordance(doc: &mut Doc, text: &str) -> usize {
    let rules = parse_concordance(text);
    if rules.is_empty() {
        return 0;
    }
    let mut n = 0;
    for (s, b) in counted_paras(doc) {
        let Some(p) = doc.story(s).para(b) else { continue };
        let chars: Vec<char> = p.text().chars().collect();
        // (Abstand, Marke) – Fundstellen in Elementen (OBJ) zählen nicht
        let mut todo: Vec<(usize, Inline)> = Vec::new();
        for r in &rules {
            let needle: Vec<char> = r.search.chars().collect();
            for at in find_all(&chars, &needle, r.case, r.word) {
                let exists = (0..at).rev().take_while(|o| matches!(p.inline_at(*o), Some(Inline::IndexMark { .. }))).any(|o| matches!(p.inline_at(o), Some(Inline::IndexMark { entry, key, index, .. }) if *entry == r.entry && *key == r.key && index.is_empty()));
                if !exists && !todo.iter().any(|(o, _)| *o == at) {
                    todo.push((at, Inline::IndexMark { entry: r.entry.clone(), key: r.key.clone(), index: String::new(), level: 0, key2: r.key2.clone(), main: false }));
                }
            }
        }
        if todo.is_empty() {
            continue;
        }
        todo.sort_by_key(|t| std::cmp::Reverse(t.0));
        if let Some(pm) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(b)) {
            for (at, inl) in todo {
                let a = pm.attr_at(at);
                pm.insert_inline(at, inl, &a);
                n += 1;
            }
        }
    }
    n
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
    if def.kind == IndexKind::Alphabetical && !def.concordance.trim().is_empty() {
        apply_concordance(doc, &def.concordance);
    }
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
        Inline::IndexMark { entry: entry.into(), key: key.into(), index: index.into(), level: 0, key2: String::new(), main: false }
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
        let s = Source { author: "Eva Kern".into(), title: "Böden".into(), journal: "Gartenwelt".into(), volume: "12".into(), edition: "2".into(), isbn: "978-3".into(), doi: "10.1/x".into(), note: "gekürzt".into(), ..Default::default() };
        assert_eq!(source_entry(&s), "Eva Kern. Böden. In: Gartenwelt Bd. 12. 2. Aufl. ISBN 978-3. DOI 10.1/x. (gekürzt)");
    }

    #[test]
    fn ebenen_vorlagen_im_verzeichnis() {
        let mut d = sample();
        d.styles.para.push(super::super::style::ParaStyle { name: "Mein Eintrag".into(), parent: "Standard".into(), ..Default::default() });
        let def = IndexDef { levels: 2, level_styles: vec!["Mein Eintrag".into(), "gibt es nicht".into()], ..IndexDef::default() };
        let sec = insert_index(&mut d, Pos::body(0, 0), def, &Layout::default());
        let blocks: Vec<&Para> = d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).collect();
        assert_eq!(blocks[0].style, "Inhaltsverzeichnis Überschrift");
        assert_eq!(blocks[1].style, "Mein Eintrag");
        // unbekannte Vorlage: Standard bleibt
        assert_eq!(blocks[3].style, "Inhaltsverzeichnis 2");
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

    fn mark2(entry: &str, key: &str, key2: &str, main: bool) -> Inline {
        Inline::IndexMark { entry: entry.into(), key: key.into(), index: String::new(), level: 0, key2: key2.into(), main }
    }

    #[test]
    fn stichwortverzeichnis_zweiter_schluessel_haupteintrag_und_schreibweise() {
        let mut d = Doc::new();
        let paras = vec![
            text_para("Textkörper", "Eins ", vec![mark2("Dach", "Haus", "Teile", true), mark2("apfel", "", "", false)]),
            text_para("Textkörper", "Zwei ", vec![mark2("Dach", "Haus", "Teile", false), mark2("Apfel", "", "", false)]),
            Para::with_text("Textkörper", "Ende"),
        ];
        d.stories.insert(BODY, Story::from_paras(paras));
        let e = d.end(BODY);
        let sec = insert_index(&mut d, e, IndexDef { kind: IndexKind::Alphabetical, title: "S".into(), ..IndexDef::default() }, &Layout::default());
        let lay = lay_for(&d, &[&["Eins"], &["Zwei"]]);
        assert!(update_index(&mut d, sec, &lay));
        let t = section_texts(&d, sec);
        assert_eq!(t, ["S", "A", "apfel\t1, 2", "H", "Haus", "Teile", "Dach\t1, 2"]);
        // Haupteintrag: Seite 1 fett, Seite 2 nicht
        let dach = d.body().blocks.iter().filter(|b| b.sec() == sec).filter_map(|b| b.as_para()).find(|p| p.text().starts_with("Dach")).unwrap();
        let bold_at = |o: usize| dach.attr_at(o + 1).p.bold == Some(true);
        let tab = dach.text().find('\t').unwrap();
        assert!(bold_at(tab + 1) && !bold_at(tab + 4));
        // Groß-/Kleinschreibung unterscheiden
        d.sections.get_mut(&sec).unwrap().index.as_mut().unwrap().case_sensitive = true;
        let lay = lay_for(&d, &[&["Eins"], &["Zwei"]]);
        update_index(&mut d, sec, &lay);
        let t = section_texts(&d, sec);
        assert!(t.contains(&"apfel\t1".to_string()) && t.contains(&"Apfel\t2".to_string()), "{t:?}");
        // eigener Eintragsaufbau
        let def = d.sections.get_mut(&sec).unwrap().index.as_mut().unwrap();
        def.case_sensitive = false;
        def.structure = vec!["E \" – S. \" #".into()];
        update_index(&mut d, sec, &lay);
        assert!(section_texts(&d, sec).contains(&"apfel – S. 1, 2".to_string()));
    }

    #[test]
    fn stichwortverzeichnis_optionen_zusammenfassen_ff_schreibweise_schluessel() {
        let mut d = Doc::new();
        let paras = vec![
            text_para("Textkörper", "Eins ", vec![mark2("apfel", "", "", false), mark2("Birne", "Obst", "", false)]),
            text_para("Textkörper", "Zwei ", vec![mark2("apfel", "", "", false), mark2("Quitte", "Obst", "", false)]),
            Para::with_text("Textkörper", "Ende"),
        ];
        d.stories.insert(BODY, Story::from_paras(paras));
        let e = d.end(BODY);
        let sec = insert_index(&mut d, e, IndexDef { kind: IndexKind::Alphabetical, title: "S".into(), ..IndexDef::default() }, &Layout::default());
        let lay = lay_for(&d, &[&["Eins"], &["Zwei"]]);
        let set = |d: &mut Doc, f: &dyn Fn(&mut IndexDef)| f(d.sections.get_mut(&sec).unwrap().index.as_mut().unwrap());
        // f./ff.
        set(&mut d, &|x| x.pages_ff = true);
        update_index(&mut d, sec, &lay);
        assert!(section_texts(&d, sec).contains(&"apfel\t1 f.".to_string()), "{:?}", section_texts(&d, sec));
        // nicht zusammenfassen
        set(&mut d, &|x| {
            x.pages_ff = false;
            x.no_merge = true;
        });
        update_index(&mut d, sec, &lay);
        let t = section_texts(&d, sec);
        assert_eq!(t.iter().filter(|x| x.starts_with("apfel")).count(), 2, "{t:?}");
        assert!(t.contains(&"apfel\t1".to_string()) && t.contains(&"apfel\t2".to_string()));
        // Schreibweise
        set(&mut d, &|x| {
            x.no_merge = false;
            x.key_case = 1;
        });
        update_index(&mut d, sec, &lay);
        assert!(section_texts(&d, sec).contains(&"Apfel\t1, 2".to_string()));
        set(&mut d, &|x| x.key_case = 2);
        update_index(&mut d, sec, &lay);
        assert!(section_texts(&d, sec).contains(&"quitte\t2".to_string()), "{:?}", section_texts(&d, sec));
        // Schlüssel als eigener Eintrag mit Seiten
        set(&mut d, &|x| {
            x.key_case = 0;
            x.keys_as_entries = true;
        });
        update_index(&mut d, sec, &lay);
        assert!(section_texts(&d, sec).contains(&"Obst\t1, 2".to_string()), "{:?}", section_texts(&d, sec));
    }

    #[test]
    fn konkordanzdatei_und_eintragsaufbau() {
        let rules = parse_concordance("# Kommentar\nGarten;Gärten;Natur;;0;1\nHaus\n;leer\n");
        assert_eq!(rules.len(), 2);
        assert_eq!((rules[0].entry.as_str(), rules[0].key.as_str(), rules[0].word), ("Gärten", "Natur", true));
        assert_eq!(rules[1].entry, "Haus");
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Textkörper", "Im Garten steht ein Haus, im Gartenhaus nicht.")]));
        assert_eq!(apply_concordance(&mut d, "Garten;Gärten;Natur;;0;1\nhaus"), 3);
        // zweites Anwenden setzt keine doppelten Marken
        assert_eq!(apply_concordance(&mut d, "Garten;Gärten;Natur;;0;1\nhaus"), 0);
        assert_eq!(apply_concordance(&mut d, ""), 0);
        // Eintragsaufbau lesen und schreiben
        let t = parse_structure("LS E# E T. # LE \"(x)\" Tz");
        assert_eq!(t, [Token::LinkStart, Token::Chapter, Token::Entry, Token::Tab(Some('.')), Token::Page, Token::LinkEnd, Token::Text("(x)".into()), Token::Tab(Some('z'))]);
        assert_eq!(parse_structure(&structure_text(&t)), t);
        assert!(parse_structure("").is_empty());
        let _ = parse_structure("\"offen");
        let def = IndexDef::default();
        assert_eq!(structure_for(&def, 0), default_structure(&def));
        assert_eq!(structure_for(&def, 200), default_structure(&def));
    }

    #[test]
    fn objektverzeichnis() {
        let mut d = Doc::new();
        let mut p = Para::with_text("Textkörper", "Formel hier ");
        let add = |d: &mut Doc, p: &mut Para, kind: FrameKind, name: &str| {
            let id = d.id();
            d.frames.insert(id, Frame { kind, name: name.into(), anchor: crate::ownwrite::props::Anchor::AsChar, ..Frame::default() });
            let o = p.len();
            p.insert_inline(o, Inline::Frame(id), &Attr::default());
        };
        add(&mut d, &mut p, FrameKind::Formula { src: "a+b".into() }, "Formel1");
        add(&mut d, &mut p, FrameKind::Chart { kind: Default::default(), title: String::new(), data: vec![], legend: false }, "Diagramm1");
        d.stories.insert(BODY, Story::from_paras(vec![p]));
        let sec = insert_index(&mut d, Pos::body(0, 0), IndexDef { kind: IndexKind::Objects, title: "Objekte".into(), page_numbers: false, ..IndexDef::default() }, &Layout::default());
        assert_eq!(section_texts(&d, sec), ["Objekte", "Formel1", "Diagramm1"]);
        d.sections.get_mut(&sec).unwrap().index.as_mut().unwrap().objects = [false, true, false];
        update_index(&mut d, sec, &Layout::default());
        assert_eq!(section_texts(&d, sec), ["Objekte", "Diagramm1"]);
    }
}
