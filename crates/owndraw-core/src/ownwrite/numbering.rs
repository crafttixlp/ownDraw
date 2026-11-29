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
                    n.labels.insert((s, b), ListLabel { text: label_text(&lv, &pure), level: lv, style: ls.name.clone() });
                    if !pure.is_empty() {
                        n.pure.insert((s, b), pure);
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
                        n.labels.insert((s, b), ListLabel { text: label_text(&lv, &pure), level: lv, style: ls.name.clone() });
                        n.chapters.insert((s, b), pure.clone());
                        n.pure.insert((s, b), pure);
                    }
                }
            }
            if s == BODY && outline_lvl >= 1 {
                let number = n.number(s, b).unwrap_or("").to_string();
                n.heads.push(Heading { b, level: outline_lvl.min(10), number, text: plain_of(p).trim().to_string() });
            }
            // Nummernkreise, Noten, Variablen
            for (o, inl) in p.inlines() {
                match inl {
                    Inline::Field(Field::Seq { cat }) => {
                        let c = seq.entry(cat.trim().to_lowercase()).or_insert(0);
                        *c += 1;
                        n.seqs.insert(Pos::new(s, b, o), *c);
                    }
                    Inline::Field(Field::SetVar { name, value, .. }) => n.vars.push((rank, o, name.clone(), value.clone())),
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
        d.para_mut(Pos::body(2, 0)).unwrap().insert_inline(1, Inline::Field(Field::SetVar { name: "x".into(), value: "1".into(), show: false }), &Attr::default());
        d.para_mut(Pos::body(2, 0)).unwrap().insert_inline(2, Inline::Field(Field::SetVar { name: "x".into(), value: "2".into(), show: false }), &Attr::default());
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
}
