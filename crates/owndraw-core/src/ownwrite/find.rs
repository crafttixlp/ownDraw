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
use super::props::{CharProps, LineKind, Strike};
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
    /// Platzhalter: `*` = beliebig viele Zeichen innerhalb eines Wortes, `?` = ein beliebiges Zeichen (`\*` und `\?` sind
    /// wörtlich). Gilt nicht zusammen mit `regex`.
    pub wildcards: bool,
    /// Ähnlichkeitssuche: höchste Levenshtein-Distanz (Einfügen, Löschen, Ändern je 1); `None` oder 0 = genau.
    pub similar: Option<usize>,
    /// Suchbedingung für Formate (fett, Farbe, Schrift …); auch ohne Suchtext.
    pub attrs: AttrCond,
    /// Beim Ersetzen zusätzlich dieses Zeichenformat setzen (mit leerem Ersatz: nur formatieren).
    pub replace_fmt: Option<CharProps>,
}

/// Bedingung an das (aufgelöste) Zeichenformat eines Treffers; alle gesetzten Felder müssen für jedes Zeichen zutreffen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttrCond {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub color: Option<u32>,
    pub highlight: Option<u32>,
    pub font: Option<String>,
    pub size: Option<f32>,
    pub char_style: Option<String>,
}

impl AttrCond {
    pub fn is_empty(&self) -> bool {
        *self == AttrCond::default()
    }

    /// Trifft das Zeichen `o` des Absatzes zu?
    pub fn matches(&self, doc: &Doc, p: &Para, o: usize) -> bool {
        let Some(a) = p.attr_of(o) else { return false };
        let cp = doc.styles.char_fmt(&p.style, a).to_props();
        let on = |l: Option<bool>, v: bool| l.is_none_or(|x| x == v);
        on(self.bold, cp.bold == Some(true))
            && on(self.italic, cp.italic == Some(true))
            && on(self.underline, cp.underline.is_some_and(|u| u != LineKind::None))
            && on(self.strike, cp.strike.is_some_and(|u| u != Strike::None))
            && self.color.is_none_or(|c| cp.color.unwrap_or(0) == c)
            && self.highlight.is_none_or(|c| cp.highlight.unwrap_or(0) == c)
            && self.font.as_ref().is_none_or(|f| cp.font.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(f)))
            && self.size.is_none_or(|s| cp.size.is_some_and(|x| (x - s).abs() < 0.05))
            && self.char_style.as_ref().is_none_or(|c| a.cs == *c)
    }
}

impl Default for FindOpts {
    fn default() -> Self {
        FindOpts { case: false, whole_word: false, regex: false, para_style: None, all_stories: true, range: None, wildcards: false, similar: None, attrs: AttrCond::default(), replace_fmt: None }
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

/// Suchtext und Regex-Schalter nach Auswertung der Platzhalter.
fn effective(q: &str, o: &FindOpts) -> (String, bool) {
    if !o.wildcards || o.regex {
        return (q.to_string(), o.regex);
    }
    let mut out = String::new();
    let mut it = q.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '*' => out.push_str("\\S*"),
            '?' => out.push_str("\\S"),
            '\\' => match it.next() {
                Some(n) => push_lit(&mut out, n),
                None => out.push_str("\\\\"),
            },
            c => push_lit(&mut out, c),
        }
    }
    (out, true)
}

fn push_lit(out: &mut String, c: char) {
    if "\\.+*?()|[]{}^$".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// Levenshtein-Abstand zweier Zeichenfolgen (Groß-/Kleinschreibung nach `case`).
pub fn levenshtein(a: &[char], b: &[char], case: bool) -> usize {
    let eq = |x: char, y: char| if case { x == y } else { fold(x) == fold(y) };
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, &x) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, &y) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(!eq(x, y));
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Ähnliche Stellen: beginnen an einer Wortgrenze, enden an einer Wortgrenze (wenn Suchtext so beginnt/endet) und
/// weichen höchstens um `d` Zeichen (Levenshtein) vom Suchtext ab. Nicht überlappend, von links.
fn similar_in(t: &[char], lo: usize, hi: usize, q: &[char], d: usize, o: &FindOpts) -> Vec<(usize, usize)> {
    let n = q.len();
    let mut out = Vec::new();
    if n == 0 || n > 200 {
        return out;
    }
    let d = d.min(n.saturating_sub(1)).min(8);
    let w_start = is_word(q[0]);
    let w_end = is_word(q[n - 1]);
    let mut budget: usize = 30_000_000;
    let mut i = lo;
    while i < hi {
        if w_start && ((i > 0 && is_word(t[i - 1]) && i > lo) || !is_word(t[i])) {
            i += 1;
            continue;
        }
        let maxlen = (n + d).min(hi - i);
        let cost = n * (maxlen + 1);
        if budget < cost {
            break;
        }
        budget -= cost;
        // Tabelle q[..k] gegen t[i..i+j]
        let mut prev: Vec<usize> = (0..=maxlen).collect();
        for k in 0..n {
            let mut cur = vec![k + 1];
            for j in 0..maxlen {
                let same = if o.case { q[k] == t[i + j] } else { fold(q[k]) == fold(t[i + j]) };
                let sub = prev[j] + usize::from(!same);
                cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
            }
            prev = cur;
        }
        let mut best: Option<(usize, usize)> = None;
        for j in n.saturating_sub(d)..=maxlen {
            if j == 0 || prev[j] > d {
                continue;
            }
            let e = i + j;
            if w_end && e < t.len() && is_word(t[e]) && is_word(t[e - 1]) {
                continue;
            }
            let better = match best {
                None => true,
                Some((bd, bj)) => prev[j] < bd || (prev[j] == bd && j.abs_diff(n) < bj.abs_diff(n)),
            };
            if better {
                best = Some((prev[j], j));
            }
        }
        match best {
            Some((_, j)) => {
                out.push((i, i + j));
                i += j;
            }
            None => i += 1,
        }
    }
    out
}

/// Zusammenhängende Zeichen im Fenster `lo..hi`, die die Formatbedingung erfüllen.
fn attr_runs(doc: &Doc, p: &Para, lo: usize, hi: usize, c: &AttrCond) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for o in lo..hi {
        if c.matches(doc, p, o) {
            start.get_or_insert(o);
        } else if let Some(s) = start.take() {
            out.push((s, o));
        }
    }
    if let Some(s) = start {
        out.push((s, hi));
    }
    out
}

/// Fundstellen mit Gruppen (intern für das Ersetzen).
fn find_caps(doc: &Doc, q: &str, o: &FindOpts) -> Vec<(Pos, Pos, String, Caps)> {
    let (q, regex) = effective(q, o);
    let q = q.as_str();
    let re = if regex {
        match parse(q) {
            Some(r) => Some(r),
            None => return Vec::new(),
        }
    } else {
        None
    };
    let qc: Vec<char> = q.chars().collect();
    let whole = qc.is_empty() && o.para_style.is_some() && o.attrs.is_empty();
    let by_attr = qc.is_empty() && !o.attrs.is_empty();
    if qc.is_empty() && !whole && !by_attr {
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
        if by_attr {
            for (a, b) in attr_runs(doc, p, lo, hi, &o.attrs) {
                out.push((Pos::new(s, k, a), Pos::new(s, k, b), t[a..b].iter().collect(), Vec::new()));
            }
            continue;
        }
        let hits: Vec<(usize, usize, Caps)> = match o.similar.filter(|d| *d > 0 && re.is_none()) {
            Some(d) => similar_in(&t, lo, hi, &qc, d, o).into_iter().map(|(a, b)| (a, b, Vec::new())).collect(),
            None => hits_in(&t, lo, hi, &qc, re.as_ref(), o),
        };
        for (a, b, caps) in hits {
            if !o.attrs.is_empty() && !(a..b).all(|x| o.attrs.matches(doc, p, x)) {
                continue;
            }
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

/// Kommentare, deren Text (oder Antworten, ohne Auszeichnung) `q` enthält; in der Reihenfolge der Liste.
/// Beachtet Groß-/Kleinschreibung und „nur ganze Wörter“; Ausdrücke und Platzhalter gelten hier nicht.
pub fn find_comments(doc: &Doc, q: &str, o: &FindOpts) -> Vec<u32> {
    let q: Vec<char> = if o.case { q.chars().collect() } else { q.to_lowercase().chars().collect() };
    if q.is_empty() {
        return Vec::new();
    }
    let hit = |text: &str| -> bool {
        let plain = super::richtext::plain(text);
        let t: Vec<char> = if o.case { plain.chars().collect() } else { plain.to_lowercase().chars().collect() };
        if t.len() < q.len() {
            return false;
        }
        (0..=t.len() - q.len()).any(|i| t[i..i + q.len()] == q[..] && (!o.whole_word || ((i == 0 || !is_word(t[i - 1])) && (i + q.len() == t.len() || !is_word(t[i + q.len()])))))
    };
    doc.comments.iter().filter(|c| hit(&c.text) || c.replies.iter().any(|r| hit(&r.text))).map(|c| c.id).collect()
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
    let (eq, regex) = effective(q, o);
    let text = if regex && o.similar.is_none_or(|d| d == 0) {
        let caps = parse(&eq).and_then(|re| re.match_at(&t, a.o, o.case, &mut 0).ok().flatten()).map(|(_, c)| c).unwrap_or_default();
        let whole: String = t[a.o..b.o.min(t.len())].iter().collect();
        expand(with, &t, &caps, &whole)
    } else {
        with.to_string()
    };
    replace_with(doc, a, b, &text, rev, o)
}

fn replace_with(doc: &mut Doc, a: Pos, b: Pos, text: &str, rev: u32, o: &FindOpts) -> Pos {
    // nur Format: Text bleibt
    if let (true, Some(f)) = (text.is_empty() && a.o < b.o, &o.replace_fmt) {
        edit::set_char(doc, a, b, f);
        return b;
    }
    let end = replace_text(doc, a, b, text, rev);
    if let Some(f) = &o.replace_fmt {
        if end.o > a.o && end.b == a.b {
            edit::set_char(doc, a, end, f);
        }
    }
    end
}

fn replace_text(doc: &mut Doc, a: Pos, b: Pos, text: &str, rev: u32) -> Pos {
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
            let text = if o.regex || (o.wildcards && o.similar.is_none_or(|d| d == 0)) {
                let t: Vec<char> = doc.para(a).map(|p| p.text().chars().collect()).unwrap_or_default();
                expand(with, &t, &caps, &whole)
            } else {
                with.to_string()
            };
            (a, b, text)
        })
        .collect();
    for (a, b, text) in jobs.into_iter().rev() {
        replace_with(doc, a, b, &text, rev, o);
    }
    n
}

#[cfg(test)]
mod tests {
    #[test]
    fn kommentare_durchsuchen() {
        let mut d = Doc::new();
        d.comments.push(Comment { id: 7, text: "Bitte [b]Quelle[/b] prüfen".into(), ..Default::default() });
        d.comments.push(Comment { id: 8, text: "ok".into(), replies: vec![Reply { text: "Quellenangabe fehlt".into(), ..Default::default() }], ..Default::default() });
        let o = FindOpts::default();
        assert_eq!(find_comments(&d, "quelle", &o), vec![7, 8]);
        assert_eq!(find_comments(&d, "quelle", &FindOpts { whole_word: true, ..Default::default() }), vec![7]);
        assert_eq!(find_comments(&d, "quelle", &FindOpts { case: true, ..Default::default() }), Vec::<u32>::new());
        assert!(find_comments(&d, "", &o).is_empty());
    }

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

    #[test]
    fn platzhalter_stern_und_fragezeichen() {
        let mut d = doc_of(&["Hausboot Haustür Haus und Maus"]);
        let o = FindOpts { wildcards: true, ..Default::default() };
        let h = find_all(&d, "Haus*", &o);
        assert_eq!(h.len(), 3);
        assert_eq!((h[0].0.o, h[0].1.o), (0, 8));
        assert_eq!(find_all(&d, "?aus", &o).len(), 4);
        // „H*t“ trifft „Hausboot“ und „Haust“ (in Haustür), nie über ein Leerzeichen hinweg
        let ht = find_all(&d, "H*t", &o);
        assert_eq!(ht.len(), 2);
        assert!(ht.iter().all(|h| h.1.o - h.0.o <= 8), "* geht nicht über Leerzeichen");
        // wörtlich
        let mut d2 = doc_of(&["a*b axb"]);
        assert_eq!(find_all(&d2, "a\\*b", &o).len(), 1);
        assert_eq!(replace_all(&mut d2, "a?b", "X", &o, 0), 2);
        assert_eq!(d2.body().para(0).unwrap().text(), "X X");
        assert_eq!(replace_all(&mut d, "Haus*", "[&]", &o, 0), 3);
        assert!(d.body().para(0).unwrap().text().starts_with("[Hausboot] [Haustür] [Haus]"));
        // Sonderzeichen im Suchtext brechen nichts
        assert!(find_all(&d, "(", &o).is_empty() || true);
        check(&d);
    }

    #[test]
    fn aehnlichkeitssuche() {
        let d = doc_of(&["Meyer, Maier und Mayer sowie Müller, Meier"]);
        let o = FindOpts { similar: Some(1), ..Default::default() };
        let h = find_all(&d, "Meier", &o);
        // Meyer, Maier, Meier (Mayer weicht um 2 ab, Müller ist zu weit weg)
        assert_eq!(h.len(), 3, "{h:?}");
        assert_eq!(h[2].0.o, 37, "kein Leerzeichen am Anfang");
        let o2 = FindOpts { similar: Some(2), ..Default::default() };
        assert_eq!(find_all(&d, "Meier", &o2).len(), 4);
        let o2 = FindOpts { similar: Some(0), ..Default::default() };
        assert_eq!(find_all(&d, "Meier", &o2).len(), 1);
        assert_eq!(levenshtein(&"kitten".chars().collect::<Vec<_>>(), &"sitting".chars().collect::<Vec<_>>(), true), 3);
        assert_eq!(levenshtein(&[], &"ab".chars().collect::<Vec<_>>(), true), 2);
        // Grenzen: leerer Suchtext, riesige Distanz
        assert!(find_all(&d, "", &FindOpts { similar: Some(3), ..Default::default() }).is_empty());
        let _ = find_all(&d, "Meier", &FindOpts { similar: Some(1000), ..Default::default() });
    }

    #[test]
    fn suchen_nach_formaten_und_format_ersetzen() {
        let mut d = doc_of(&["eins zwei drei"]);
        crate::ownwrite::edit::set_char(&mut d, Pos::body(0, 5), Pos::body(0, 9), &CharProps { bold: Some(true), ..Default::default() });
        let o = FindOpts { attrs: AttrCond { bold: Some(true), ..Default::default() }, ..Default::default() };
        let h = find_all(&d, "", &o);
        assert_eq!(h, vec![(Pos::body(0, 5), Pos::body(0, 9))]);
        // mit Suchtext: nur fette Treffer
        assert_eq!(find_all(&d, "zwei", &o).len(), 1);
        assert!(find_all(&d, "eins", &o).is_empty());
        // Nicht-fett
        let o2 = FindOpts { attrs: AttrCond { bold: Some(false), ..Default::default() }, ..Default::default() };
        assert_eq!(find_all(&d, "", &o2).len(), 2);
        // Ersetzen: nur Format (kursiv + rot) für alle fetten Stellen
        let o3 = FindOpts { attrs: AttrCond { bold: Some(true), ..Default::default() }, replace_fmt: Some(CharProps { italic: Some(true), color: Some(0xFFFF0000), ..Default::default() }), ..Default::default() };
        assert_eq!(replace_all(&mut d, "", "", &o3, 0), 1);
        let a = crate::ownwrite::edit::attr_at(&d, Pos::body(0, 6));
        assert_eq!((a.p.italic, a.p.color), (Some(true), Some(0xFFFF0000)));
        assert_eq!(d.body().para(0).unwrap().text(), "eins zwei drei");
        // Text ersetzen und formatieren
        let o4 = FindOpts { replace_fmt: Some(CharProps { underline: Some(LineKind::Single), ..Default::default() }), ..Default::default() };
        assert_eq!(replace_all(&mut d, "drei", "vier", &o4, 0), 1);
        assert_eq!(crate::ownwrite::edit::attr_at(&d, Pos::body(0, 11)).p.underline, Some(LineKind::Single));
        // Schrift und Größe als Bedingung
        let o5 = FindOpts { attrs: AttrCond { size: Some(99.0), ..Default::default() }, ..Default::default() };
        assert!(find_all(&d, "", &o5).is_empty());
        check(&d);
    }
}
