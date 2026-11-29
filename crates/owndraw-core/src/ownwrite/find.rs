//! Suchen und Ersetzen (Groß/Klein, ganze Wörter, reguläre Ausdrücke, Absatzvorlagen, Bereich).
//!
//! Reguläre Ausdrücke laufen über eine eigene kleine Maschine mit Rückverfolgung auf `char` (keine Abhängigkeit):
//! `. * + ? {n,m} [] [^] ^ $ | ()` mit Gruppen (auch `(?:…)`), genügsame Wiederholung (`*?`, `+?` …),
//! `\d \w \s \b` (groß geschrieben verneint), `\t`, Maskierung mit `\`. Eine Schrittgrenze schützt vor
//! katastrophalem Rückverfolgen; fehlerhafte Ausdrücke finden nichts.

use super::edit::{self, deep_paras};
use super::model::*;
use super::nav::is_word;
use super::track;
use std::collections::BTreeMap;

/// Sucheinstellungen (Dialog „Suchen und Ersetzen“).
#[derive(Clone, Debug, PartialEq)]
pub struct FindOpts {
    /// Groß-/Kleinschreibung beachten.
    pub case: bool,
    /// Nur ganze Wörter.
    pub whole_word: bool,
    /// Regulärer Ausdruck.
    pub regex: bool,
    /// Nur Absätze dieser Vorlage (mit leerem Suchtext: ganze Absätze dieser Vorlage).
    pub para_style: Option<String>,
    /// Alle Stories (sonst nur Haupttext samt seiner Tabellen).
    pub all_stories: bool,
    /// Nur in diesem Bereich (aktuelle Auswahl).
    pub range: Option<(Pos, Pos)>,
}

impl Default for FindOpts {
    fn default() -> Self {
        FindOpts { case: false, whole_word: false, regex: false, para_style: None, all_stories: true, range: None }
    }
}

// ---------------------------------------------------------------- Reguläre Ausdrücke

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cls {
    Digit,
    Word,
    Space,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Lit(char),
    Any,
    /// Bereiche, Klassen (mit Verneinung je Klasse), ganze Menge verneint.
    Set(Vec<(char, char)>, Vec<(Cls, bool)>, bool),
    Start,
    End,
    /// Wortgrenze (`true`) bzw. keine Wortgrenze.
    WordB(bool),
    Group(Box<Node>, Option<usize>),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    /// Wiederholung: Inhalt, min, max, gierig.
    Rep(Box<Node>, usize, Option<usize>, bool),
}

/// Übersetzter regulärer Ausdruck.
#[derive(Clone, Debug)]
struct Regex {
    node: Node,
    groups: usize,
}

struct Parser {
    c: Vec<char>,
    i: usize,
    groups: usize,
}

const MAX_REP: usize = 1000;

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn alt(&mut self, depth: usize) -> Result<Node, ()> {
        if depth > 100 {
            return Err(());
        }
        let mut alts = vec![self.cat(depth)?];
        while self.peek() == Some('|') {
            self.i += 1;
            alts.push(self.cat(depth)?);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap_or(Node::Cat(Vec::new())) } else { Node::Alt(alts) })
    }
    fn cat(&mut self, depth: usize) -> Result<Node, ()> {
        let mut v = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom(depth)?;
            v.push(self.quant(atom)?);
        }
        Ok(Node::Cat(v))
    }
    /// Versucht `{n}`, `{n,}`, `{n,m}` ab der aktuellen Stelle; `None` = kein Quantor (Zeichen „{“ wörtlich).
    fn brace(&self) -> Option<(usize, Option<usize>, usize)> {
        let mut j = self.i + 1;
        let num = |j: &mut usize| -> Option<usize> {
            let s = *j;
            while self.c.get(*j).is_some_and(char::is_ascii_digit) {
                *j += 1;
            }
            if *j == s {
                return None;
            }
            self.c[s..*j].iter().collect::<String>().parse().ok()
        };
        let lo = num(&mut j)?;
        let hi = if self.c.get(j) == Some(&',') {
            j += 1;
            if self.c.get(j) == Some(&'}') {
                None
            } else {
                Some(num(&mut j)?)
            }
        } else {
            Some(lo)
        };
        (self.c.get(j) == Some(&'}')).then_some((lo, hi, j + 1))
    }
    fn quant(&mut self, atom: Node) -> Result<Node, ()> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => match self.brace() {
                Some((lo, hi, end)) => {
                    if hi.is_some_and(|h| h < lo) || lo > MAX_REP || hi.is_some_and(|h| h > MAX_REP) {
                        return Err(());
                    }
                    self.i = end - 1;
                    (lo, hi)
                }
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        self.i += 1;
        let greedy = if self.peek() == Some('?') {
            self.i += 1;
            false
        } else {
            true
        };
        if matches!(self.peek(), Some('*' | '+' | '?')) || (self.peek() == Some('{') && self.brace().is_some()) {
            return Err(());
        }
        Ok(Node::Rep(Box::new(atom), min, max, greedy))
    }
    fn escape_class(c: char) -> Option<(Cls, bool)> {
        match c {
            'd' => Some((Cls::Digit, false)),
            'D' => Some((Cls::Digit, true)),
            'w' => Some((Cls::Word, false)),
            'W' => Some((Cls::Word, true)),
            's' => Some((Cls::Space, false)),
            'S' => Some((Cls::Space, true)),
            _ => None,
        }
    }
    fn escape_char(c: char) -> char {
        match c {
            't' => '\t',
            'n' => '\n',
            c => c,
        }
    }
    fn atom(&mut self, depth: usize) -> Result<Node, ()> {
        let c = self.peek().ok_or(())?;
        self.i += 1;
        Ok(match c {
            '(' => {
                let cap = if self.peek() == Some('?') && self.c.get(self.i + 1) == Some(&':') {
                    self.i += 2;
                    None
                } else {
                    self.groups += 1;
                    Some(self.groups)
                };
                let n = self.alt(depth + 1)?;
                if self.peek() != Some(')') {
                    return Err(());
                }
                self.i += 1;
                Node::Group(Box::new(n), cap)
            }
            '[' => self.set()?,
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '*' | '+' | '?' => return Err(()),
            '{' if {
                self.i -= 1;
                let q = self.brace().is_some();
                self.i += 1;
                q
            } =>
            {
                return Err(())
            }
            '\\' => {
                let e = self.peek().ok_or(())?;
                self.i += 1;
                match e {
                    'b' => Node::WordB(true),
                    'B' => Node::WordB(false),
                    e => match Self::escape_class(e) {
                        Some(cl) => Node::Set(Vec::new(), vec![cl], false),
                        None => Node::Lit(Self::escape_char(e)),
                    },
                }
            }
            c => Node::Lit(c),
        })
    }
    fn set(&mut self) -> Result<Node, ()> {
        let neg = self.peek() == Some('^');
        if neg {
            self.i += 1;
        }
        let mut ranges = Vec::new();
        let mut classes = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or(())?;
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' {
                let e = self.peek().ok_or(())?;
                self.i += 1;
                if let Some(cl) = Self::escape_class(e) {
                    classes.push(cl);
                    continue;
                }
                Self::escape_char(e)
            } else {
                c
            };
            if self.peek() == Some('-') && self.c.get(self.i + 1).is_some_and(|x| *x != ']') {
                self.i += 1;
                let mut hi = self.peek().ok_or(())?;
                self.i += 1;
                if hi == '\\' {
                    hi = Self::escape_char(self.peek().ok_or(())?);
                    self.i += 1;
                }
                if hi < lo {
                    return Err(());
                }
                ranges.push((lo, hi));
            } else {
                ranges.push((lo, lo));
            }
        }
        Ok(Node::Set(ranges, classes, neg))
    }
}

fn parse(q: &str) -> Option<Regex> {
    let mut p = Parser { c: q.chars().collect(), i: 0, groups: 0 };
    let node = p.alt(0).ok()?;
    if p.i != p.c.len() {
        return None;
    }
    Some(Regex { node, groups: p.groups })
}

/// Ist `q` ein gültiger regulärer Ausdruck (für die Oberfläche)?
pub fn regex_ok(q: &str) -> bool {
    parse(q).is_some()
}

const STEP_LIMIT: usize = 2_000_000;
const DEPTH_LIMIT: usize = 2_000;

type Caps = Vec<Option<(usize, usize)>>;

struct M<'t> {
    t: &'t [char],
    case: bool,
    steps: usize,
    depth: usize,
    abort: bool,
    caps: Caps,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn upper(c: char) -> char {
    c.to_uppercase().next().unwrap_or(c)
}

fn cls_has(cl: Cls, c: char) -> bool {
    match cl {
        Cls::Digit => c.is_numeric(),
        Cls::Word => c.is_alphanumeric() || c == '_',
        Cls::Space => c.is_whitespace(),
    }
}

impl<'t> M<'t> {
    fn one(&self, n: &Node, c: char) -> bool {
        match n {
            Node::Lit(x) => *x == c || (!self.case && fold(*x) == fold(c)),
            Node::Any => true,
            Node::Set(ranges, classes, neg) => {
                let test = |c: char| ranges.iter().any(|(a, b)| *a <= c && c <= *b) || classes.iter().any(|(cl, n)| cls_has(*cl, c) != *n);
                let hit = test(c) || (!self.case && (test(fold(c)) || test(upper(c))));
                hit != *neg
            }
            _ => false,
        }
    }
    fn single(n: &Node) -> bool {
        matches!(n, Node::Lit(_) | Node::Any | Node::Set(..))
    }
    fn m(&mut self, n: &Node, i: usize, k: &mut dyn FnMut(&mut M<'t>, usize) -> bool) -> bool {
        if self.abort {
            return false;
        }
        self.steps += 1;
        if self.steps > STEP_LIMIT || self.depth > DEPTH_LIMIT {
            self.abort = true;
            return false;
        }
        self.depth += 1;
        let len = self.t.len();
        let r = match n {
            Node::Lit(_) | Node::Any | Node::Set(..) => i < len && self.one(n, self.t[i]) && k(self, i + 1),
            Node::Start => i == 0 && k(self, i),
            Node::End => i == len && k(self, i),
            Node::WordB(want) => {
                let a = i > 0 && is_word(self.t[i - 1]);
                let b = i < len && is_word(self.t[i]);
                ((a != b) == *want) && k(self, i)
            }
            Node::Group(inner, None) => self.m(inner, i, k),
            Node::Group(inner, Some(g)) => {
                let g = *g;
                self.m(inner, i, &mut |s: &mut M<'t>, j: usize| {
                    let old = s.caps.get(g).copied().flatten();
                    if let Some(c) = s.caps.get_mut(g) {
                        *c = Some((i, j));
                    }
                    if k(s, j) {
                        return true;
                    }
                    if let Some(c) = s.caps.get_mut(g) {
                        *c = old;
                    }
                    false
                })
            }
            Node::Cat(v) => self.seq(v, i, k),
            Node::Alt(v) => {
                let mut ok = false;
                for a in v {
                    if self.m(a, i, k) {
                        ok = true;
                        break;
                    }
                    if self.abort {
                        break;
                    }
                }
                ok
            }
            Node::Rep(inner, min, max, greedy) => self.rep(inner, *min, *max, *greedy, 0, i, k),
        };
        self.depth -= 1;
        r
    }
    fn seq(&mut self, v: &[Node], i: usize, k: &mut dyn FnMut(&mut M<'t>, usize) -> bool) -> bool {
        match v.split_first() {
            None => k(self, i),
            Some((h, rest)) => self.m(h, i, &mut |s: &mut M<'t>, j: usize| s.seq(rest, j, k)),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn rep(&mut self, n: &Node, min: usize, max: Option<usize>, greedy: bool, count: usize, i: usize, k: &mut dyn FnMut(&mut M<'t>, usize) -> bool) -> bool {
        if self.abort {
            return false;
        }
        if Self::single(n) {
            // einfache Wiederholung eines Zeichens ohne Rekursion
            let lim = max.unwrap_or(usize::MAX);
            let mut cnt = 0;
            while cnt < lim && i + cnt < self.t.len() && self.one(n, self.t[i + cnt]) {
                cnt += 1;
            }
            if cnt < min {
                return false;
            }
            let order: Box<dyn Iterator<Item = usize>> = if greedy { Box::new((min..=cnt).rev()) } else { Box::new(min..=cnt) };
            for c in order {
                self.steps += 1;
                if self.steps > STEP_LIMIT {
                    self.abort = true;
                    return false;
                }
                if k(self, i + c) {
                    return true;
                }
                if self.abort {
                    return false;
                }
            }
            return false;
        }
        let can_more = max.is_none_or(|m| count < m);
        if greedy {
            if can_more
                && self.m(n, i, &mut |s: &mut M<'t>, j: usize| {
                    if j == i && count >= min {
                        return false;
                    }
                    s.rep(n, min, max, greedy, count + 1, j, &mut *k)
                })
            {
                return true;
            }
            count >= min && !self.abort && k(self, i)
        } else {
            if count >= min && k(self, i) {
                return true;
            }
            can_more
                && !self.abort
                && self.m(n, i, &mut |s: &mut M<'t>, j: usize| {
                    if j == i && count >= min {
                        return false;
                    }
                    s.rep(n, min, max, greedy, count + 1, j, &mut *k)
                })
        }
    }
}

impl Regex {
    /// Treffer, der genau bei `st` beginnt: (Ende, Gruppen). `Err` bei Abbruch wegen der Schrittgrenze.
    fn match_at(&self, t: &[char], st: usize, case: bool, steps: &mut usize) -> Result<Option<(usize, Caps)>, ()> {
        let mut m = M { t, case, steps: *steps, depth: 0, abort: false, caps: vec![None; self.groups + 1] };
        let mut end = None;
        let ok = m.m(&self.node, st, &mut |_, j| {
            end = Some(j);
            true
        });
        *steps = m.steps;
        if m.abort {
            return Err(());
        }
        Ok(if ok { end.map(|e| (e, m.caps)) } else { None })
    }
}

// ---------------------------------------------------------------- Suchen

/// Treffer in einem Absatztext innerhalb `lo..=hi`: (Anfang, Ende, Gruppen).
fn hits_in(t: &[char], lo: usize, hi: usize, q: &[char], re: Option<&Regex>, o: &FindOpts) -> Vec<(usize, usize, Caps)> {
    let mut out = Vec::new();
    let ww = |a: usize, b: usize| !o.whole_word || ((a == 0 || !is_word(t[a - 1])) && (b >= t.len() || !is_word(t[b])));
    let mut i = lo;
    let mut steps = 0;
    while i <= hi {
        let found = match re {
            Some(re) => match re.match_at(t, i, o.case, &mut steps) {
                Err(()) => return out,
                Ok(r) => r.filter(|(e, _)| *e > i && *e <= hi),
            },
            None => {
                let n = q.len();
                (i + n <= hi && n > 0 && (0..n).all(|j| if o.case { t[i + j] == q[j] } else { fold(t[i + j]) == fold(q[j]) })).then(|| (i + n, Vec::new()))
            }
        };
        match found {
            Some((e, caps)) if ww(i, e) => {
                out.push((i, e, caps));
                i = e;
            }
            _ => i += 1,
        }
    }
    out
}

/// Fundstellen mit Gruppen (intern für das Ersetzen).
fn find_caps(doc: &Doc, q: &str, o: &FindOpts) -> Vec<(Pos, Pos, String, Caps)> {
    let re = if o.regex {
        match parse(q) {
            Some(r) => Some(r),
            None => return Vec::new(),
        }
    } else {
        None
    };
    let qc: Vec<char> = q.chars().collect();
    let whole = qc.is_empty() && o.para_style.is_some();
    if qc.is_empty() && !whole {
        return Vec::new();
    }
    // Fenster je Absatz bei Suche im Bereich
    let window: Option<BTreeMap<(u32, usize), (usize, usize)>> = o.range.map(|(a, b)| deep_paras(doc, a, b).into_iter().map(|(s, k, lo, hi)| ((s, k), (lo, hi))).collect());
    let mut roots: BTreeMap<u32, bool> = BTreeMap::new();
    let mut out = Vec::new();
    for (s, k) in doc.reading_order() {
        let Some(p) = doc.story(s).para(k) else { continue };
        if !o.all_stories && !*roots.entry(s).or_insert_with(|| doc.root_owner(s).1 == Owner::Body) {
            continue;
        }
        if o.para_style.as_ref().is_some_and(|st| *st != p.style) {
            continue;
        }
        let t: Vec<char> = p.text().chars().collect();
        let (lo, hi) = match &window {
            Some(w) => match w.get(&(s, k)) {
                Some(&(lo, hi)) => (lo, hi.min(t.len())),
                None => continue,
            },
            None => (0, t.len()),
        };
        if whole {
            if lo < hi || t.is_empty() {
                out.push((Pos::new(s, k, lo), Pos::new(s, k, hi), String::new(), Vec::new()));
            }
            continue;
        }
        for (a, b, caps) in hits_in(&t, lo, hi, &qc, re.as_ref(), o) {
            out.push((Pos::new(s, k, a), Pos::new(s, k, b), t[a..b].iter().collect(), caps));
        }
    }
    out
}

/// Alle Fundstellen in Lesereihenfolge; jeder Treffer liegt innerhalb eines Absatzes. Mit `para_style` und leerem
/// Suchtext: ganze Absätze dieser Vorlage.
pub fn find_all(doc: &Doc, q: &str, o: &FindOpts) -> Vec<(Pos, Pos)> {
    find_caps(doc, q, o).into_iter().map(|(a, b, _, _)| (a, b)).collect()
}

/// Ersatztext mit `$0`…`$9` und `&` (ganzer Treffer); `\&`, `\$`, `\\`, `\n` (neuer Absatz), `\t`.
fn expand(with: &str, text: &[char], caps: &Caps, whole: &str) -> String {
    let mut out = String::new();
    let w: Vec<char> = with.chars().collect();
    let grp = |g: usize| -> String {
        if g == 0 {
            return whole.to_string();
        }
        match caps.get(g).copied().flatten() {
            Some((a, b)) if b <= text.len() && a <= b => text[a..b].iter().collect(),
            _ => String::new(),
        }
    };
    let mut i = 0;
    while i < w.len() {
        match w[i] {
            '\\' if i + 1 < w.len() => {
                out.push(match w[i + 1] {
                    'n' => '\n',
                    't' => '\t',
                    c => c,
                });
                i += 2;
            }
            '$' if i + 1 < w.len() && w[i + 1].is_ascii_digit() => {
                out.push_str(&grp(w[i + 1] as usize - '0' as usize));
                i += 2;
            }
            '&' => {
                out.push_str(whole);
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Ersetzt einen Treffer und liefert die Position hinter dem Ersatz. Bei regulären Ausdrücken werden `$1`…`$9`
/// und `&` ersetzt. Der Ersatz bekommt das Format des ersten ersetzten Zeichens; `rev != 0` zeichnet als Änderung auf.
pub fn replace(doc: &mut Doc, hit: (Pos, Pos), with: &str, q: &str, o: &FindOpts, rev: u32) -> Pos {
    let Some((a, b)) = edit::span(doc, hit.0, hit.1) else { return hit.0 };
    if a.b != b.b {
        return a;
    }
    let Some(p) = doc.para(a) else { return a };
    let t: Vec<char> = p.text().chars().collect();
    let text = if o.regex {
        let caps = parse(q).and_then(|re| re.match_at(&t, a.o, o.case, &mut 0).ok().flatten()).map(|(_, c)| c).unwrap_or_default();
        let whole: String = t[a.o..b.o.min(t.len())].iter().collect();
        expand(with, &t, &caps, &whole)
    } else {
        with.to_string()
    };
    replace_with(doc, a, b, &text, rev)
}

fn replace_with(doc: &mut Doc, a: Pos, b: Pos, text: &str, rev: u32) -> Pos {
    let Some(p) = doc.para(a) else { return a };
    let mut attr = if a.o < b.o { p.attr_of(a.o).map(Attr::for_typing).unwrap_or_else(|| p.attr_at(a.o)) } else { p.attr_at(a.o) };
    attr.del = 0;
    if rev == 0 {
        attr.ins = 0;
        attr.fmt = 0;
        let at = edit::delete(doc, a, b);
        edit::insert_text(doc, at, text, &attr)
    } else {
        let at = track::delete(doc, a, b, rev);
        track::insert(doc, at, text, &attr, rev)
    }
}

/// Ersetzt alle Fundstellen (von hinten nach vorn); liefert die Anzahl.
pub fn replace_all(doc: &mut Doc, q: &str, with: &str, o: &FindOpts, rev: u32) -> usize {
    let hits = find_caps(doc, q, o);
    let n = hits.len();
    // Ersatztexte vorab berechnen (der Text ändert sich beim Ersetzen)
    let jobs: Vec<(Pos, Pos, String)> = hits
        .into_iter()
        .map(|(a, b, whole, caps)| {
            let text = if o.regex {
                let t: Vec<char> = doc.para(a).map(|p| p.text().chars().collect()).unwrap_or_default();
                expand(with, &t, &caps, &whole)
            } else {
                with.to_string()
            };
            (a, b, text)
        })
        .collect();
    for (a, b, text) in jobs.into_iter().rev() {
        replace_with(doc, a, b, &text, rev);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit::tests::{check, doc_of, frame_at, table_at};

    fn re(q: &str, t: &str) -> Vec<(usize, usize)> {
        let r = parse(q).expect("gültig");
        let t: Vec<char> = t.chars().collect();
        hits_in(&t, 0, t.len(), &[], Some(&r), &FindOpts { case: true, ..Default::default() }).into_iter().map(|(a, b, _)| (a, b)).collect()
    }

    #[test]
    fn regex_grundlagen() {
        assert_eq!(re("a+", "caaab a"), vec![(1, 4), (6, 7)]);
        assert_eq!(re("a.c", "abc axc ac"), vec![(0, 3), (4, 7)]);
        assert_eq!(re("colou?r", "color colour colouur"), vec![(0, 5), (6, 12)]);
        assert_eq!(re("\\d{2,3}", "1 12 1234"), vec![(2, 4), (5, 8)]);
        assert_eq!(re("x{2}", "xxxxx"), vec![(0, 2), (2, 4)]);
        assert_eq!(re("x{2,}", "x xxxx"), vec![(2, 6)]);
        assert_eq!(re("[a-c]+", "xabcax"), vec![(1, 5)]);
        assert_eq!(re("[^a-c ]+", "ab xy c"), vec![(3, 5)]);
        assert_eq!(re("^ab", "abab"), vec![(0, 2)]);
        assert_eq!(re("ab$", "abab"), vec![(2, 4)]);
        assert_eq!(re("cat|dog", "a dog, a cat"), vec![(2, 5), (9, 12)]);
        assert_eq!(re("(ab)+", "abababx"), vec![(0, 6)]);
        assert_eq!(re("\\bin\\b", "in inner tin in"), vec![(0, 2), (13, 15)]);
        assert_eq!(re("\\w+", "äh, ok_1!"), vec![(0, 2), (4, 8)]);
        assert_eq!(re("\\s", "a b\tc"), vec![(1, 2), (3, 4)]);
        assert_eq!(re("\\t", "a\tb"), vec![(1, 2)]);
        assert_eq!(re("a\\.b", "a.b axb"), vec![(0, 3)]);
        assert_eq!(re("[\\d.]+", "v1.25!"), vec![(1, 5)]);
        assert_eq!(re("<.+?>", "<a><b>"), vec![(0, 3), (3, 6)]);
        assert_eq!(re("<.+>", "<a><b>"), vec![(0, 6)]);
        assert_eq!(re("(?:x|y)z", "xz yz zz"), vec![(0, 2), (3, 5)]);
        assert_eq!(re("(a|ab)(c|bcd)(d*)", "abcd"), vec![(0, 4)]);
        assert_eq!(re("a{,", "a{,"), vec![(0, 3)]);
        assert_eq!(re("[]a]", "]a"), vec![(0, 1), (1, 2)]);
        assert_eq!(re("x*", "abc"), Vec::<(usize, usize)>::new(), "leere Treffer zählen nicht");
        assert_eq!(re("(a*)*b", "aaab"), vec![(0, 4)]);
    }

    #[test]
    fn regex_fehler_und_schutz() {
        for bad in ["(", "a)", "[abc", "*a", "a**", "a{3,1}", "\\", "[z-a]", "a|*", "+", "a{2}{3}"] {
            assert!(!regex_ok(bad), "{bad}");
        }
        for good in ["", "a|", "()", "a{2}", "[-a]", "[a-]", "\\(", "x{0}", "a*?b"] {
            assert!(regex_ok(good), "{good}");
        }
        // katastrophales Rückverfolgen: bricht ab statt zu hängen
        let t = "a".repeat(40) + "!";
        let start = std::time::Instant::now();
        assert!(re("(a*)*b", &t).is_empty());
        assert!(re("(a|aa)+$", &("a".repeat(60) + "b")).is_empty());
        assert!(start.elapsed().as_secs() < 20);
        // lange Absätze: kein Stapelüberlauf
        let long = "x".repeat(50_000);
        assert_eq!(re(".*", &long), vec![(0, 50_000)]);
        assert_eq!(re("(x)+", &long).len(), 0, "Tiefe überschritten → kein Treffer, aber keine Panik");
    }

    #[test]
    fn suchen_einfach() {
        let mut d = doc_of(&["Haus und Maus", "HAUS haus"]);
        let c = table_at(&mut d, BODY, 1, 1, 1);
        crate::ownwrite::edit::insert_text(&mut d, Pos::new(c[0], 0, 0), "Hausboot ", &Attr::default());
        let o = FindOpts::default();
        let h = find_all(&d, "haus", &o);
        assert_eq!(h, vec![(Pos::body(0, 0), Pos::body(0, 4)), (Pos::new(c[0], 0, 0), Pos::new(c[0], 0, 4)), (Pos::body(2, 0), Pos::body(2, 4)), (Pos::body(2, 5), Pos::body(2, 9))]);
        let h = find_all(&d, "haus", &FindOpts { case: true, ..Default::default() });
        assert_eq!(h, vec![(Pos::body(2, 5), Pos::body(2, 9))]);
        let h = find_all(&d, "haus", &FindOpts { whole_word: true, ..Default::default() });
        assert_eq!(h.len(), 3);
        assert_eq!(find_all(&d, "", &o), vec![]);
        assert_eq!(find_all(&d, "aus", &FindOpts { range: Some((Pos::body(0, 2), Pos::body(0, 13))), ..Default::default() }), vec![(Pos::body(0, 10), Pos::body(0, 13))]);
        // ganze Absätze einer Vorlage
        d.story_mut(BODY).para_mut(2).unwrap().style = "Zitat".into();
        let h = find_all(&d, "", &FindOpts { para_style: Some("Zitat".into()), ..Default::default() });
        assert_eq!(h, vec![(Pos::body(2, 0), Pos::body(2, 9))]);
        let h = find_all(&d, "maus", &FindOpts { para_style: Some("Zitat".into()), ..Default::default() });
        assert!(h.is_empty());
        // nur Haupttext: Rahmen ausgelassen
        let fs = frame_at(&mut d, Pos::body(0, 0), "Haus im Rahmen");
        assert_eq!(find_all(&d, "haus", &o).len(), 5);
        let h = find_all(&d, "haus", &FindOpts { all_stories: false, ..Default::default() });
        assert_eq!(h.len(), 4);
        assert!(h.iter().all(|x| x.0.s != fs));
        assert!(find_all(&d, "(", &FindOpts { regex: true, ..Default::default() }).is_empty());
    }

    #[test]
    fn ersetzen() {
        let mut d = doc_of(&["Max Muster, Erika Beispiel"]);
        crate::ownwrite::edit::set_char(&mut d, Pos::body(0, 0), Pos::body(0, 3), &crate::ownwrite::CharProps { bold: Some(true), ..Default::default() });
        let o = FindOpts { regex: true, case: true, ..Default::default() };
        let q = "(\\w+) (\\w+)";
        let n = replace_all(&mut d, q, "$2 $1", &o, 0);
        assert_eq!(n, 2);
        assert_eq!(d.body().para(0).unwrap().text(), "Muster Max, Beispiel Erika");
        assert_eq!(crate::ownwrite::edit::attr_at(&d, Pos::body(0, 1)).p.bold, Some(true), "Format des ersten ersetzten Zeichens");
        let h = find_all(&d, "Max", &FindOpts::default())[0];
        let p = replace(&mut d, h, "[&]", "Max", &FindOpts::default(), 0);
        assert_eq!(d.body().para(0).unwrap().text(), "Muster [&], Beispiel Erika");
        assert_eq!(p, Pos::body(0, 10));
        let h = find_all(&d, "e", &o);
        let p = replace(&mut d, h[0], "<&>\\n$9", "e", &o, 0);
        assert_eq!(d.body().blocks.len(), 2);
        assert_eq!(d.body().para(0).unwrap().text(), "Must<e>");
        assert_eq!(p, Pos::body(1, 0));
        // Ersetzen mit leerem Text = Löschen
        let n = replace_all(&mut d, "a", "", &FindOpts::default(), 0);
        assert_eq!(n, 1);
        assert_eq!(d.body().para(1).unwrap().text(), "r [&], Beispiel Erik");
        check(&d);
    }

    #[test]
    fn ersetzen_nachverfolgt() {
        let mut d = doc_of(&["alt und alt"]);
        let rev = track::new_rev(&mut d, "Anna", "2026-01-01T10:00");
        let n = replace_all(&mut d, "alt", "neu", &FindOpts::default(), rev);
        assert_eq!(n, 2);
        let p = d.body().para(0).unwrap();
        assert_eq!(p.text(), "altneu und altneu");
        assert_eq!(track::changes(&d).len(), 4);
        track::accept(&mut d, track::Which::All);
        assert_eq!(d.body().para(0).unwrap().text(), "neu und neu");
        check(&d);
    }
}
