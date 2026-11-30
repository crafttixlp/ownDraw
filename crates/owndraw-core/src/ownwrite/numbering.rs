//! Zählungen im Dokument: Listennummern, Kapitelnummern, Nummernkreise (Beschriftungen), Fuß-/Endnotenzeichen.
//!
//! [`Numbers::new`] zählt das ganze Dokument in einem Durchlauf über [`Doc::reading_order`]; der Satz, die Felder
//! ([`super::fields`]) und die Verzeichnisse ([`super::index`]) fragen danach nur noch ab.

use super::model::*;
use super::props::{ListLevel, NumKind};
use super::style::ListStyle;
use std::collections::HashMap;

/// Nummer/Aufzählungszeichen eines Listenabsatzes.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLabel {
    /// Fertiger Text samt Präfix/Suffix („1.“, „•“, „2.1“); leer bei „ohne Nummer“.
    pub text: String,
    /// Die geltende Ebene der Listenvorlage (Einzüge, Zeichenvorlage …).
    pub level: ListLevel,
    /// Name der Listenvorlage.
    pub style: String,
}

/// Eine Überschrift des Haupttexts (für Navigator und Verzeichnisse).
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    /// Blockindex im Haupttext.
    pub b: usize,
    /// Gliederungsebene 1..=10.
    pub level: u8,
    /// Kapitel- bzw. Listennummer („2.1“); leer, wenn der Absatz keine Nummer hat.
    pub number: String,
    /// Reiner Text ohne Felder und eingebettete Elemente.
    pub text: String,
}

/// Alle Zählungen eines Dokuments, einmal je Satzlauf berechnet.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    labels: HashMap<(u32, usize), ListLabel>,
    /// Reine Nummern (ohne Präfix/Suffix) von Listen- und Kapitelabsätzen.
    pure: HashMap<(u32, usize), String>,
    chapters: HashMap<(u32, usize), String>,
    seqs: HashMap<Pos, u32>,
    notes: HashMap<u32, String>,
    heads: Vec<Heading>,
    /// Platz eines Blocks in der Lesereihenfolge.
    rank: HashMap<(u32, usize), usize>,
    /// Gesetzte Variablen: (Rang des Blocks, Zeichenabstand, Name, Wert) in Lesereihenfolge.
    vars: Vec<(usize, usize, String, String)>,
    /// Nummern mit allen Ebenen („2.1.3“) und nur der eigenen Ebene („3“).
    full: HashMap<(u32, usize), String>,
    own: HashMap<(u32, usize), String>,
    /// Formatierter Nummernkreis: (vollständig samt Kapitelnummer, nur eigene Nummer).
    seq_t: HashMap<Pos, (String, String)>,
    /// „Seitenvariable setzen“: (Rang, Zeichenabstand, Position, an, Versatz).
    pvars: Vec<(usize, usize, Pos, bool, i32)>,
    /// Textmarken mit Eigenschaften (Ausblenden): (Name, Beginn, Ende) – Ende `None` = nur der Absatz des Beginns.
    marks: Vec<(String, Pos, Option<Pos>)>,
}

/// Alle Ebenen 0..=level formatiert und mit „.“ verbunden.
fn full_number(c: &Counters, ls: &ListStyle, level: usize) -> String {
    (0..=level)
        .map(|i| {
            let l = ls.level(i as u8);
            format_num(&l.kind, c[i].unwrap_or(l.start))
        })
        .collect::<Vec<_>>()
        .join(".")
}

type Counters = [Option<u32>; 10];

/// Zählt Ebene `level` um eins weiter (oder setzt sie neu) und setzt tiefere Ebenen zurück.
fn count(c: &mut Counters, ls: &ListStyle, level: usize, restart: u32) {
    let n = if restart > 0 {
        restart
    } else {
        match c[level] {
            Some(v) => v.saturating_add(1),
            None => ls.level(level as u8).start,
        }
    };
    c[level] = Some(n);
    for x in c.iter_mut().skip(level + 1) {
        *x = None;
    }
}

/// Reine Nummer der Ebene (die letzten `show_levels` Ebenen mit „.“ verbunden); leer bei Zeichen/ohne Nummer.
fn pure_number(c: &Counters, ls: &ListStyle, level: usize, lv: &ListLevel) -> String {
    match lv.kind {
        NumKind::None | NumKind::Bullet(_) => String::new(),
        _ => {
            let show = (lv.show_levels.max(1) as usize).min(level + 1);
            (level + 1 - show..=level)
                .map(|i| {
                    let l = ls.level(i as u8);
                    format_num(&l.kind, c[i].unwrap_or(l.start))
                })
                .collect::<Vec<_>>()
                .join(".")
        }
    }
}

fn label_text(lv: &ListLevel, pure: &str) -> String {
    match &lv.kind {
        NumKind::None => String::new(),
        NumKind::Bullet(ch) => format!("{}{}{}", lv.prefix, ch, lv.suffix),
        _ => format!("{}{}{}", lv.prefix, pure, lv.suffix),
    }
}

/// Reiner Text eines Absatzes ohne eingebettete Elemente und gelöschte Änderungen.
fn plain_of(p: &Para) -> String {
    p.runs.iter().filter(|r| r.a.inl.is_none() && r.a.del == 0).map(|r| r.t.as_str()).collect::<String>().replace(LINE_BREAK, " ")
}

impl Numbers {
    /// Zählt das ganze Dokument durch (Haupttext in Lesereihenfolge samt Tabellenzellen und Rahmen).
    pub fn new(doc: &Doc) -> Numbers {
        let mut n = Numbers::default();
        // je Story: aktuelle Liste (leer = keine) und Zähler
        let mut state: HashMap<u32, (String, Counters)> = HashMap::new();
        // je Story und Listeninstanz (`Para::list_id` ≠ 0): Vorlage und Zähler, die über Unterbrechungen hinweg gelten
        let mut named: HashMap<(u32, u32), (String, Counters)> = HashMap::new();
        let mut chap: Counters = [None; 10];
        let mut seq: HashMap<String, u32> = HashMap::new();
        let mut seq_chap: HashMap<String, String> = HashMap::new();
        let (mut foot, mut end) = (0u32, 0u32);
        let outline = doc.styles.list_style(&doc.set.outline_list);
        for (rank, (s, b)) in doc.reading_order().into_iter().enumerate() {
            n.rank.insert((s, b), rank);
            let st = state.entry(s).or_insert_with(|| (String::new(), [None; 10]));
            let Some(p) = doc.story(s).para(b) else {
                st.0.clear(); // Tabellen unterbrechen jede Liste
                continue;
            };
            let fmt = doc.styles.para_fmt(p);
            let level = (p.level as usize).min(9);
            let outline_lvl = fmt.outline_level;
            // Liste des Absatzes
            let own = if fmt.list.is_empty() { None } else { doc.styles.list_style(&fmt.list) };
            if let Some(ls) = own {
                let key = if p.list_id != 0 { format!("{}\u{1}{}", ls.name, p.list_id) } else { ls.name.clone() };
                if st.0 != key {
                    st.0 = key;
                    st.1 = match named.get(&(s, p.list_id)) {
                        Some((nm, c)) if p.list_id != 0 && *nm == ls.name => *c,
                        _ => [None; 10],
                    };
                }
                if p.no_num {
                    n.labels.insert((s, b), ListLabel { text: String::new(), level: ls.level(level as u8), style: ls.name.clone() });
                } else {
                    count(&mut st.1, ls, level, p.restart);
                    if p.list_id != 0 {
                        named.insert((s, p.list_id), (ls.name.clone(), st.1));
                    }
                    let lv = ls.level(level as u8);
                    let pure = pure_number(&st.1, ls, level, &lv);
                    let own = format_num(&lv.kind, st.1[level].unwrap_or(lv.start));
                    n.labels.insert((s, b), ListLabel { text: label_text(&lv, &pure), level: lv, style: ls.name.clone() });
                    if !pure.is_empty() {
                        n.pure.insert((s, b), pure);
                        n.full.insert((s, b), full_number(&st.1, ls, level));
                        n.own.insert((s, b), own);
                    }
                }
            } else {
                st.0.clear();
                // Kapitelnummerierung
                if s == BODY && outline_lvl >= 1 && !p.no_num {
                    if let Some(ls) = outline {
                        let lvl = (outline_lvl as usize - 1).min(9);
                        count(&mut chap, ls, lvl, p.restart);
                        let lv = ls.level(lvl as u8);
                        let pure = pure_number(&chap, ls, lvl, &lv);
                        let own = format_num(&lv.kind, chap[lvl].unwrap_or(lv.start));
                        n.labels.insert((s, b), ListLabel { text: label_text(&lv, &pure), level: lv, style: ls.name.clone() });
                        n.chapters.insert((s, b), pure.clone());
                        if !pure.is_empty() {
                            n.full.insert((s, b), full_number(&chap, ls, lvl));
                            n.own.insert((s, b), own);
                        }
                        n.pure.insert((s, b), pure);
                    }
                }
            }
            // Fußnoten je Kapitel neu zählen: jede Überschrift der Ebene 1 im Haupttext beginnt ein Kapitel
            if s == BODY && outline_lvl == 1 && doc.set.footnotes.per_chapter && !doc.set.footnotes.per_page {
                foot = 0;
            }
            if s == BODY && outline_lvl >= 1 {
                let number = n.number(s, b).unwrap_or("").to_string();
                n.heads.push(Heading { b, level: outline_lvl.min(10), number, text: plain_of(p).trim().to_string() });
            }
            // Nummernkreise, Noten, Variablen
            for (o, inl) in p.inlines() {
                match inl {
                    Inline::Field(Field::Seq { cat }) => {
                        let key = cat.trim().to_lowercase();
                        let decl = doc.set.seq.iter().find(|d| d.cat.trim().to_lowercase() == key);
                        // Kapitelnummer davor: die Zählung beginnt in jedem Kapitel dieser Ebene neu
                        let prefix = match (decl, outline) {
                            (Some(d), Some(ls)) if d.chapter > 0 => {
                                let lv = (d.chapter as usize).min(10);
                                let parts: Vec<String> = (0..lv).map(|i| format_num(&ls.level(i as u8).kind, chap[i].unwrap_or(0))).collect();
                                Some(parts.join("."))
                            }
                            _ => None,
                        };
                        let c = seq.entry(key.clone()).or_insert(0);
                        let ck = seq_chap.entry(key).or_default();
                        if let Some(pf) = &prefix {
                            if ck != pf {
                                *c = 0;
                                *ck = pf.clone();
                            }
                        }
                        *c += 1;
                        n.seqs.insert(Pos::new(s, b, o), *c);
                        let kind = decl.map(|d| d.num.clone()).unwrap_or(NumKind::Arabic);
                        let kind = if matches!(kind, NumKind::None | NumKind::Bullet(_)) { NumKind::Arabic } else { kind };
                        let own = format_num(&kind, *c);
                        let full = match (&prefix, decl) {
                            (Some(pf), Some(d)) => format!("{pf}{}{own}", d.sep),
                            _ => own.clone(),
                        };
                        n.seq_t.insert(Pos::new(s, b, o), (full, own));
                    }
                    Inline::Field(Field::SetVar { name, value, .. }) => n.vars.push((rank, o, name.clone(), value.clone())),
                    Inline::Field(Field::Input { var, text, .. }) if !var.trim().is_empty() => n.vars.push((rank, o, var.trim().to_string(), text.clone())),
                    Inline::Field(Field::DropDown { name, items, value }) if !name.trim().is_empty() => {
                        let v = if value.is_empty() { items.first().cloned().unwrap_or_default() } else { value.clone() };
                        n.vars.push((rank, o, name.trim().to_string(), v))
                    }
                    Inline::Field(Field::PageVarSet { on, offset }) => n.pvars.push((rank, o, Pos::new(s, b, o), *on, *offset)),
                    Inline::Bookmark(name) if doc.bookmark_props.contains_key(name) => n.marks.push((name.clone(), Pos::new(s, b, o), None)),
                    Inline::BookmarkEnd(name) => {
                        if let Some(m) = n.marks.iter_mut().rev().find(|m| m.0 == *name && m.1.s == s && m.2.is_none()) {
                            m.2 = Some(Pos::new(s, b, o));
                        }
                    }
                    Inline::Note(id) => {
                        if let Some(note) = doc.notes.get(id) {
                            let (set, cnt) = if note.end { (&doc.set.endnotes, &mut end) } else { (&doc.set.footnotes, &mut foot) };
                            let text = if note.label.is_empty() { format!("{}{}{}", set.prefix, format_num(&set.num, set.start.saturating_add(*cnt)), set.suffix) } else { note.label.clone() };
                            *cnt += 1;
                            n.notes.insert(*id, text);
                        }
                    }
                    _ => {}
                }
            }
        }
        n
    }
    /// Listennummer des Absatzes (`None`, wenn er in keiner Liste steht).
    pub fn label(&self, s: u32, b: usize) -> Option<&ListLabel> {
        self.labels.get(&(s, b))
    }
    /// Kapitelnummer einer Überschrift („2.1“), falls die Kapitelnummerierung an ist; sonst `None`.
    pub fn chapter(&self, s: u32, b: usize) -> Option<&str> {
        self.chapters.get(&(s, b)).map(String::as_str)
    }
    /// Reine Nummer eines Absatzes: Kapitelnummer oder Nummer seiner Liste („3“, „2.1“); `None` bei Aufzählungen/ohne Liste.
    pub fn number(&self, s: u32, b: usize) -> Option<&str> {
        self.pure.get(&(s, b)).map(String::as_str)
    }
    /// Wert des Nummernkreis-Felds ([`Field::Seq`]) an dieser Position.
    pub fn seq(&self, pos: Pos) -> u32 {
        self.seqs.get(&pos).copied().unwrap_or(1)
    }
    /// Angezeigter Text des Nummernkreis-Felds an dieser Position (Zählweise und Kapitelnummer der Kategorie).
    pub fn seq_text(&self, pos: Pos) -> String {
        self.seq_t.get(&pos).map(|t| t.0.clone()).unwrap_or_else(|| self.seq(pos).to_string())
    }
    /// Nur die eigene Nummer des Nummernkreis-Felds (ohne Kapitelnummer).
    pub fn seq_own(&self, pos: Pos) -> String {
        self.seq_t.get(&pos).map(|t| t.1.clone()).unwrap_or_else(|| self.seq(pos).to_string())
    }
    /// Nummer mit allen übergeordneten Ebenen („2.1.3“).
    pub fn number_full(&self, s: u32, b: usize) -> Option<&str> {
        self.full.get(&(s, b)).map(String::as_str)
    }
    /// Nur die Nummer der eigenen Ebene („3“).
    pub fn number_own(&self, s: u32, b: usize) -> Option<&str> {
        self.own.get(&(s, b)).map(String::as_str)
    }
    /// Letztes „Seitenvariable setzen“ vor `pos`: (Position, an, Versatz).
    pub fn page_var_before(&self, pos: Pos) -> Option<(Pos, bool, i32)> {
        let r = self.rank(pos.s, pos.b).unwrap_or(usize::MAX);
        self.pvars.iter().rev().find(|(vr, vo, ..)| (*vr, *vo) < (r, pos.o)).map(|v| (v.2, v.3, v.4))
    }
    /// Textmarken mit Eigenschaften und ihr Bereich (für „Ausblenden“).
    pub fn prop_marks(&self) -> &[(String, Pos, Option<Pos>)] {
        &self.marks
    }
    /// Fußnoten je Seite neu zählen: `pages` ordnet jeder Fußnote die Seite (Index) zu, auf der sie steht. Die Noten
    /// werden in Lesereihenfolge je Seite ab dem Startwert gezählt; Noten mit eigenem Zeichen bleiben unverändert.
    /// Liefert `true`, wenn sich ein Zeichen geändert hat.
    pub fn number_notes_by_page(&mut self, doc: &Doc, pages: &HashMap<u32, usize>) -> bool {
        let set = &doc.set.footnotes;
        let mut order: Vec<(usize, usize, usize, u32)> = Vec::new();
        for (rank, (s, b)) in doc.reading_order().into_iter().enumerate() {
            let Some(p) = doc.story(s).para(b) else { continue };
            for (o, inl) in p.inlines() {
                if let Inline::Note(id) = inl {
                    if doc.notes.get(id).is_some_and(|n| !n.end && n.label.is_empty()) {
                        if let Some(pg) = pages.get(id) {
                            order.push((*pg, rank, o, *id));
                        }
                    }
                }
            }
        }
        order.sort();
        let mut changed = false;
        let mut cur_page = usize::MAX;
        let mut cnt = 0u32;
        for (pg, _, _, id) in order {
            if pg != cur_page {
                cur_page = pg;
                cnt = 0;
            }
            let text = format!("{}{}{}", set.prefix, format_num(&set.num, set.start.saturating_add(cnt)), set.suffix);
            cnt += 1;
            if self.notes.get(&id) != Some(&text) {
                self.notes.insert(id, text);
                changed = true;
            }
        }
        changed
    }

    /// Angezeigtes Zeichen einer Fuß-/Endnote („1“, „iv“, eigenes Zeichen).
    pub fn note(&self, id: u32) -> String {
        self.notes.get(&id).cloned().unwrap_or_else(|| "?".into())
    }
    /// Letzte Überschrift bis Gliederungsebene `level` vor bzw. an Block `b` des Haupttexts: (Block, Nummer, Text).
    /// `level` 0 = jede Ebene.
    pub fn heading_before(&self, b: usize, level: u8) -> Option<(usize, String, String)> {
        self.heads.iter().rev().find(|h| h.b <= b && (level == 0 || h.level <= level)).map(|h| (h.b, h.number.clone(), h.text.clone()))
    }
    /// Alle Überschriften des Haupttexts (für Navigator und Verzeichnis).
    pub fn headings(&self) -> &[Heading] {
        &self.heads
    }
    /// Platz eines Blocks in der Lesereihenfolge (für „oben/unten“ und Variablen).
    pub fn rank(&self, s: u32, b: usize) -> Option<usize> {
        self.rank.get(&(s, b)).copied()
    }
    /// Wert der zuletzt vor `pos` gesetzten Variable `name` (Benutzerfeld).
    pub fn var_before(&self, name: &str, pos: Pos) -> Option<&str> {
        let r = self.rank(pos.s, pos.b).unwrap_or(usize::MAX);
        self.vars.iter().rev().find(|(vr, vo, n, _)| n == name && (*vr, *vo) < (r, pos.o)).map(|v| v.3.as_str())
    }
}

/// Formatiert eine Zahl in der Zählweise („3“, „C“, „iii“ …); Aufzählungszeichen liefern das Zeichen.
pub fn format_num(kind: &NumKind, n: u32) -> String {
    match kind {
        NumKind::None => String::new(),
        NumKind::Bullet(c) => c.to_string(),
        NumKind::Arabic => n.to_string(),
        NumKind::AlphaUpper | NumKind::AlphaLower => {
            if n == 0 {
                return "0".into();
            }
            let base = if matches!(kind, NumKind::AlphaUpper) { b'A' } else { b'a' };
            let mut v = Vec::new();
            let mut k = n;
            while k > 0 {
                k -= 1;
                v.push(base + (k % 26) as u8);
                k /= 26;
            }
            v.reverse();
            String::from_utf8(v).unwrap_or_default()
        }
        NumKind::RomanUpper | NumKind::RomanLower => {
            if n == 0 || n > 3999 {
                return n.to_string();
            }
            let t = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
            let mut s = String::new();
            let mut k = n;
            for (v, r) in t {
                while k >= v {
                    s.push_str(r);
                    k -= v;
                }
            }
            if matches!(kind, NumKind::RomanLower) {
                s.to_lowercase()
            } else {
                s
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::props::ParaProps;
    use crate::ownwrite::style::{LIST_BULLET, LIST_NUMBER, LIST_OUTLINE};

    fn lp(style: &str, text: &str, list: &str, level: u8) -> Para {
        Para { p: ParaProps { list: Some(list.into()), ..Default::default() }, level, ..Para::with_text(style, text) }
    }
    fn doc_of(paras: Vec<Para>) -> Doc {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(paras));
        d
    }
    fn labels(d: &Doc) -> Vec<String> {
        let n = Numbers::new(d);
        (0..d.body().len()).map(|b| n.label(BODY, b).map(|l| l.text.clone()).unwrap_or_else(|| "-".into())).collect()
    }

    #[test]
    fn zahlformate() {
        assert_eq!(format_num(&NumKind::Arabic, 7), "7");
        assert_eq!(format_num(&NumKind::AlphaUpper, 1), "A");
        assert_eq!(format_num(&NumKind::AlphaUpper, 26), "Z");
        assert_eq!(format_num(&NumKind::AlphaUpper, 27), "AA");
        assert_eq!(format_num(&NumKind::AlphaLower, 28), "ab");
        assert_eq!(format_num(&NumKind::AlphaLower, 702), "zz");
        assert_eq!(format_num(&NumKind::AlphaLower, 703), "aaa");
        assert_eq!(format_num(&NumKind::RomanUpper, 1994), "MCMXCIV");
        assert_eq!(format_num(&NumKind::RomanLower, 4), "iv");
        assert_eq!(format_num(&NumKind::RomanUpper, 3999), "MMMCMXCIX");
        assert_eq!(format_num(&NumKind::RomanUpper, 4000), "4000");
        assert_eq!(format_num(&NumKind::None, 3), "");
        assert_eq!(format_num(&NumKind::Bullet('•'), 3), "•");
        assert_eq!(format_num(&NumKind::AlphaUpper, 0), "0");
    }

    #[test]
    fn listen_zaehlen_ebenen_und_neubeginn() {
        let d = doc_of(vec![
            lp("Standard", "a", LIST_NUMBER, 0),
            lp("Standard", "b", LIST_NUMBER, 0),
            lp("Standard", "b1", LIST_NUMBER, 1),
            lp("Standard", "b2", LIST_NUMBER, 1),
            lp("Standard", "c", LIST_NUMBER, 0),
            lp("Standard", "c1", LIST_NUMBER, 1),
            Para::with_text("Standard", "Unterbrechung"),
            lp("Standard", "neu", LIST_NUMBER, 0),
        ]);
        assert_eq!(labels(&d), ["1.", "2.", "1.", "2.", "3.", "1.", "-", "1."]);
    }

    #[test]
    fn listen_restart_start_ohne_nummer_und_andere_liste() {
        let mut d = doc_of(vec![lp("Standard", "a", LIST_NUMBER, 0), lp("Standard", "b", LIST_NUMBER, 0), lp("Standard", "c", LIST_NUMBER, 0), lp("Standard", "d", LIST_NUMBER, 0)]);
        d.story_mut(BODY).para_mut(1).unwrap().no_num = true;
        d.story_mut(BODY).para_mut(3).unwrap().restart = 10;
        assert_eq!(labels(&d), ["1.", "", "2.", "10."]);
        // andere Liste unterbricht
        let d = doc_of(vec![lp("Standard", "a", LIST_NUMBER, 0), lp("Standard", "•", LIST_BULLET, 0), lp("Standard", "b", LIST_NUMBER, 0)]);
        assert_eq!(labels(&d), ["1.", "•", "1."]);
        // Start der Ebene
        let mut d = doc_of(vec![lp("Standard", "a", "Eigene", 0), lp("Standard", "b", "Eigene", 0)]);
        let mut ls = d.styles.list_style(LIST_NUMBER).unwrap().clone();
        ls.name = "Eigene".into();
        ls.levels[0].start = 5;
        ls.levels[0].prefix = "(".into();
        ls.levels[0].suffix = ")".into();
        d.styles.list.push(ls);
        assert_eq!(labels(&d), ["(5)", "(6)"]);
    }

    #[test]
    fn tabelle_unterbricht_und_stories_zaehlen_getrennt() {
        let mut d = doc_of(vec![lp("Standard", "a", LIST_NUMBER, 0), Para::with_text("Standard", "x")]);
        let cell = d.new_story("Tabelleninhalt");
        d.story_mut(cell).para_mut(0).unwrap().p.list = Some(LIST_NUMBER.into());
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: cell, ..Default::default() }], ..Default::default() }], ..Default::default() };
        let st = d.story_mut(BODY);
        st.blocks.insert(1, Block::table(t));
        st.blocks.insert(2, Block::para(lp("Standard", "b", LIST_NUMBER, 0)));
        st.blocks.insert(3, Block::para(lp("Standard", "c", LIST_NUMBER, 0)));
        let n = Numbers::new(&d);
        assert_eq!(n.label(BODY, 0).unwrap().text, "1.");
        assert_eq!(n.label(cell, 0).unwrap().text, "1.");
        assert_eq!(n.label(BODY, 2).unwrap().text, "1.");
        assert_eq!(n.label(BODY, 3).unwrap().text, "2.");
    }

    #[test]
    fn roemisch_buchstaben_und_mehrere_ebenen() {
        let d = doc_of(vec![lp("Standard", "a", "Nummerierung IVX", 0), lp("Standard", "b", "Nummerierung IVX", 0), lp("Standard", "c", "Nummerierung IVX", 0), lp("Standard", "d", "Nummerierung IVX", 0)]);
        assert_eq!(labels(&d), ["I.", "II.", "III.", "IV."]);
        let d = doc_of(vec![lp("Standard", "a", "Nummerierung abc", 0), lp("Standard", "b", "Nummerierung abc", 0)]);
        assert_eq!(labels(&d), ["a)", "b)"]);
        let d = doc_of(vec![lp("Standard", "a", "Gliederung 1.1.1", 0), lp("Standard", "b", "Gliederung 1.1.1", 1), lp("Standard", "c", "Gliederung 1.1.1", 2), lp("Standard", "d", "Gliederung 1.1.1", 1), lp("Standard", "e", "Gliederung 1.1.1", 0)]);
        assert_eq!(labels(&d), ["1", "1.1", "1.1.1", "1.2", "2"]);
    }

    #[test]
    fn kapitelnummern_und_ueberschriften() {
        let mut d = doc_of(vec![
            Para::with_text("Überschrift 1", "Einleitung"),
            Para::with_text("Textkörper", "Text"),
            Para::with_text("Überschrift 2", "Ziel"),
            Para::with_text("Überschrift 2", "Methode"),
            Para::with_text("Überschrift 1", "Ergebnis"),
            Para::with_text("Überschrift 2", "Daten"),
        ]);
        let n = Numbers::new(&d);
        assert!(n.chapter(BODY, 0).is_none() && n.label(BODY, 0).is_none());
        assert_eq!(n.headings().len(), 5);
        assert_eq!(n.headings()[0].number, "");
        d.set.outline_list = LIST_OUTLINE.into();
        let n = Numbers::new(&d);
        assert_eq!([2, 3, 4, 5].map(|b| n.chapter(BODY, b).unwrap()), ["1.1", "1.2", "2", "2.1"]);
        assert_eq!(n.chapter(BODY, 0), Some("1"));
        assert!(n.chapter(BODY, 1).is_none());
        assert_eq!(n.label(BODY, 3).unwrap().text, "1.2");
        let h = n.headings();
        assert_eq!((h[3].b, h[3].level, h[3].number.as_str(), h[3].text.as_str()), (4, 1, "2", "Ergebnis"));
        assert_eq!(n.heading_before(3, 2), Some((3, "1.2".into(), "Methode".into())));
        assert_eq!(n.heading_before(3, 1), Some((0, "1".into(), "Einleitung".into())));
        assert_eq!(n.heading_before(1, 2), Some((0, "1".into(), "Einleitung".into())));
        assert_eq!(n.heading_before(5, 0).unwrap().1, "2.1");
        // eigene Liste hat Vorrang
        let mut p = Para::with_text("Überschrift 1", "Eigen");
        p.p.list = Some(LIST_NUMBER.into());
        d.story_mut(BODY).blocks.insert(0, Block::para(p));
        let n = Numbers::new(&d);
        assert_eq!(n.label(BODY, 0).unwrap().text, "1.");
        assert!(n.chapter(BODY, 0).is_none());
        assert_eq!(n.chapter(BODY, 1), Some("1"));
    }

    #[test]
    fn nummernkreise_und_variablen() {
        let mut d = doc_of(vec![Para::with_text("Standard", ""), Para::with_text("Standard", ""), Para::with_text("Standard", "")]);
        let seq = |c: &str| Inline::Field(Field::Seq { cat: c.into() });
        d.para_mut(Pos::body(0, 0)).unwrap().insert_inline(0, seq("Abbildung"), &Attr::default());
        d.para_mut(Pos::body(1, 0)).unwrap().insert_inline(0, seq("Tabelle"), &Attr::default());
        d.para_mut(Pos::body(2, 0)).unwrap().insert_inline(0, seq("abbildung"), &Attr::default());
        d.para_mut(Pos::body(2, 0)).unwrap().insert_inline(1, Inline::Field(Field::SetVar { name: "x".into(), value: "1".into(), show: false, fmt: String::new() }), &Attr::default());
        d.para_mut(Pos::body(2, 0)).unwrap().insert_inline(2, Inline::Field(Field::SetVar { name: "x".into(), value: "2".into(), show: false, fmt: String::new() }), &Attr::default());
        let n = Numbers::new(&d);
        assert_eq!((n.seq(Pos::body(0, 0)), n.seq(Pos::body(1, 0)), n.seq(Pos::body(2, 0))), (1, 1, 2));
        assert_eq!(n.var_before("x", Pos::body(2, 3)), Some("2"));
        assert_eq!(n.var_before("x", Pos::body(2, 2)), Some("1"));
        assert_eq!(n.var_before("x", Pos::body(2, 1)), None);
        assert_eq!(n.var_before("y", Pos::body(2, 3)), None);
    }

    #[test]
    fn notenzeichen() {
        let mut d = doc_of(vec![Para::with_text("Standard", "ab")]);
        let mut ids = Vec::new();
        for (i, end) in [false, true, false, true, false].into_iter().enumerate() {
            let st = d.new_story("Fußnote");
            let id = d.id();
            d.notes.insert(id, Note { end, story: st, label: if i == 4 { "*".into() } else { String::new() } });
            let o = d.para(Pos::body(0, 0)).unwrap().len();
            d.para_mut(Pos::body(0, 0)).unwrap().insert_inline(o, Inline::Note(id), &Attr::default());
            ids.push(id);
        }
        let n = Numbers::new(&d);
        assert_eq!(ids.iter().map(|i| n.note(*i)).collect::<Vec<_>>(), ["1", "i", "2", "ii", "*"]);
        assert_eq!(n.note(9999), "?");
        d.set.footnotes.num = NumKind::AlphaUpper;
        d.set.footnotes.start = 3;
        d.set.footnotes.prefix = "[".into();
        d.set.footnotes.suffix = "]".into();
        let n = Numbers::new(&d);
        assert_eq!(ids.iter().map(|i| n.note(*i)).collect::<Vec<_>>(), ["[C]", "i", "[D]", "ii", "*"]);
    }

    #[test]
    fn nummernkreis_formate_und_kapitelnummer() {
        let seq = |c: &str| Inline::Field(Field::Seq { cat: c.into() });
        let mut d = doc_of(vec![
            Para::with_text("Überschrift 1", "A"),
            Para::with_text("Standard", ""),
            Para::with_text("Standard", ""),
            Para::with_text("Überschrift 1", "B"),
            Para::with_text("Standard", ""),
        ]);
        d.set.outline_list = LIST_OUTLINE.into();
        for b in [1, 2, 4] {
            d.para_mut(Pos::body(b, 0)).unwrap().insert_inline(0, seq("Abbildung"), &Attr::default());
            d.para_mut(Pos::body(b, 0)).unwrap().insert_inline(1, seq("Tabelle"), &Attr::default());
        }
        d.set.seq.push(SeqDecl { cat: "Abbildung".into(), num: NumKind::AlphaLower, chapter: 1, sep: "-".into() });
        d.set.seq.push(SeqDecl { cat: "tabelle".into(), num: NumKind::RomanUpper, chapter: 0, sep: ".".into() });
        let n = Numbers::new(&d);
        let t = |b: usize, o: usize| n.seq_text(Pos::body(b, o));
        assert_eq!((t(1, 0), t(2, 0), t(4, 0)), ("1-a".to_string(), "1-b".to_string(), "2-a".to_string()));
        assert_eq!((t(1, 1), t(2, 1), t(4, 1)), ("I".to_string(), "II".to_string(), "III".to_string()));
        assert_eq!(n.seq_own(Pos::body(2, 0)), "b");
        // Seitenvariable merken
        d.para_mut(Pos::body(4, 0)).unwrap().insert_inline(2, Inline::Field(Field::PageVarSet { on: true, offset: 2 }), &Attr::default());
        let n = Numbers::new(&d);
        assert_eq!(n.page_var_before(Pos::body(4, 3)), Some((Pos::body(4, 2), true, 2)));
        assert_eq!(n.page_var_before(Pos::body(4, 1)), None);
    }
}
