//! Änderungen nachverfolgen: aufzeichnen, annehmen, ablehnen, Dokumente vergleichen; Versionen.
//!
//! Eine Änderung ([`Rev`]) nennt Autor und Zeit; die betroffenen Zeichen tragen ihre ID in [`Attr::ins`],
//! [`Attr::del`] bzw. [`Attr::fmt`]. Absatzgrenzen selbst werden nicht nachverfolgt: beim Annehmen/Ablehnen werden
//! Absätze verschmolzen, wenn die Änderung über die Grenze reichte, und Absätze entfernt, die dadurch leer werden.
//! Formatänderungen lassen sich nur annehmen (Ablehnen entfernt die Marke, das alte Format ist nicht gespeichert).

use super::edit::{self, deep_paras, merge_paras};
use super::model::*;
use super::nav;
use std::collections::{BTreeMap, BTreeSet};

/// Höchstzahl gespeicherter Versionen.
pub const MAX_VERSIONS: usize = 30;

/// Neue Änderung für Autor und Zeit; die letzte Änderung desselben Autors mit gleicher Zeit wird wiederverwendet.
pub fn new_rev(doc: &mut Doc, author: &str, time: &str) -> u32 {
    if let Some(r) = doc.revs.iter().rev().find(|r| r.author == author && r.time == time) {
        return r.id;
    }
    let id = doc.id();
    doc.revs.push(Rev { id, author: author.into(), time: time.into(), comment: String::new() });
    id
}

/// Fügt Text als nachverfolgte Einfügung ein; liefert die Position dahinter.
pub fn insert(doc: &mut Doc, pos: Pos, s: &str, a: &Attr, rev: u32) -> Pos {
    let a = Attr { ins: rev, del: 0, ..a.for_typing() };
    edit::insert_text(doc, pos, s, &a)
}

/// Löscht nachverfolgt und liefert die Position hinter dem Bereich (wie Entf).
pub fn delete(doc: &mut Doc, a: Pos, b: Pos, rev: u32) -> Pos {
    delete_dir(doc, a, b, rev, false)
}

/// Löscht nachverfolgt: markiert den Text als gelöscht; Text aus einer offenen Einfügung wird wirklich entfernt.
/// Absatzgrenzen bleiben. Liefert die Cursorposition: hinter dem Bereich bzw. bei `backwards` (Rücktaste) davor.
pub fn delete_dir(doc: &mut Doc, a: Pos, b: Pos, rev: u32, backwards: bool) -> Pos {
    let Some((a, b)) = edit::span(doc, a, b) else { return a };
    if a == b || rev == 0 {
        return nav::fix_pos(doc, a);
    }
    let mut removed_b = 0;
    let mut any = false;
    for (s, k, lo, hi) in deep_paras(doc, a, b) {
        if lo >= hi {
            continue;
        }
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        let keep = p.attr_at(lo);
        let i = p.split_run(lo);
        let j = p.split_run(hi.min(p.len()));
        let mut runs = Vec::with_capacity(p.runs.len());
        let mut removed = 0;
        for (idx, mut r) in std::mem::take(&mut p.runs).into_iter().enumerate() {
            if idx >= i && idx < j {
                if r.a.ins != 0 {
                    removed += r.len();
                    any = true;
                    continue;
                }
                if r.a.del == 0 {
                    r.a.del = rev;
                }
            }
            runs.push(r);
        }
        if runs.is_empty() {
            runs.push(Run { t: String::new(), a: Attr { ins: 0, del: 0, ..keep } });
        }
        p.runs = runs;
        p.normalize();
        if s == b.s && k == b.b {
            removed_b = removed;
        }
    }
    if any {
        doc.gc();
    }
    if backwards {
        return nav::fix_pos(doc, a);
    }
    if doc.story(b.s).blocks.get(b.b).is_some_and(Block::is_table) {
        return nav::fix_pos(doc, Pos::new(b.s, b.b, 1));
    }
    nav::fix_pos(doc, Pos::new(b.s, b.b, b.o.saturating_sub(removed_b)))
}

/// Art einer Änderung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Ins,
    Del,
    Fmt,
}

/// Eine Änderung in der Liste (Dialog „Änderungen verwalten“).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub rev: u32,
    pub kind: ChangeKind,
    pub a: Pos,
    pub b: Pos,
    /// Betroffener Text (gekürzt auf etwa 80 Zeichen).
    pub text: String,
}

const TEXT_MAX: usize = 80;

fn push_text(t: &mut String, s: &str) {
    if t.ends_with('…') {
        return;
    }
    for c in s.chars().filter(|c| *c != OBJ) {
        if t.chars().count() >= TEXT_MAX {
            t.push('…');
            return;
        }
        t.push(c);
    }
}

/// Alle Änderungen in Lesereihenfolge; benachbarte Stücke derselben Änderung (auch über Absatzgrenzen) sind
/// zusammengefasst.
pub fn changes(doc: &Doc) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for (s, k) in doc.reading_order() {
        let Some(p) = doc.story(s).para(k) else { continue };
        let mut o = 0;
        for r in &p.runs {
            let n = r.len();
            if n > 0 {
                for (kind, id) in [(ChangeKind::Ins, r.a.ins), (ChangeKind::Del, r.a.del), (ChangeKind::Fmt, r.a.fmt)] {
                    if id == 0 {
                        continue;
                    }
                    let a = Pos::new(s, k, o);
                    let adj = |c: &Change| {
                        c.rev == id && c.kind == kind && c.b.s == s && (c.b == a || (o == 0 && c.b.b + 1 == k && doc.story(s).blocks.get(c.b.b).is_some_and(|x| !x.is_table() && x.len() == c.b.o)))
                    };
                    let from = out.len().saturating_sub(4);
                    match out[from..].iter().rposition(adj) {
                        Some(i) => {
                            let c = &mut out[from + i];
                            if c.b.b != k {
                                push_text(&mut c.text, "\n");
                            }
                            push_text(&mut c.text, &r.t);
                            c.b = Pos::new(s, k, o + n);
                        }
                        None => {
                            let mut text = String::new();
                            push_text(&mut text, &r.t);
                            out.push(Change { rev: id, kind, a, b: Pos::new(s, k, o + n), text });
                        }
                    }
                }
            }
            o += n;
        }
    }
    out
}

/// Änderung an der Position (Cursor darin oder an ihrem Rand).
pub fn change_at(doc: &Doc, pos: Pos) -> Option<Change> {
    let p = doc.clamp(pos);
    changes(doc).into_iter().find(|c| c.a.s == p.s && (c.a.b, c.a.o) <= (p.b, p.o) && (p.b, p.o) <= (c.b.b, c.b.o))
}

/// Welche Änderungen angenommen/abgelehnt werden.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    All,
    Rev(u32),
    /// Alle Änderungen im Bereich (bei leerem Bereich: die Änderung an der Position).
    Range(Pos, Pos),
}

/// Nimmt Änderungen an; liefert die Anzahl betroffener Änderungen.
pub fn accept(doc: &mut Doc, w: Which) -> usize {
    resolve(doc, w, true)
}

/// Lehnt Änderungen ab; liefert die Anzahl betroffener Änderungen.
pub fn reject(doc: &mut Doc, w: Which) -> usize {
    resolve(doc, w, false)
}

#[derive(Clone, Copy, Default)]
struct Flags {
    first: bool,
    last: bool,
    any: bool,
}

fn resolve(doc: &mut Doc, w: Which, accept: bool) -> usize {
    // Bereich und Änderungsfilter
    let (range, only): (Option<(Pos, Pos)>, Option<u32>) = match w {
        Which::All => (None, None),
        Which::Rev(r) => (None, Some(r)),
        Which::Range(a, b) if a == b => match change_at(doc, a) {
            Some(c) => (Some((c.a, c.b)), Some(c.rev)),
            None => return 0,
        },
        Which::Range(a, b) => match edit::span(doc, a, b) {
            Some(r) => (Some(r), None),
            None => return 0,
        },
    };
    let hit = |id: u32| id != 0 && only.is_none_or(|r| r == id);
    let targets: Vec<(u32, usize, usize, usize)> = match range {
        Some((a, b)) => deep_paras(doc, a, b),
        None => doc.stories.iter().flat_map(|(s, st)| st.blocks.iter().enumerate().filter_map(move |(k, blk)| blk.as_para().map(|p| (*s, k, 0, p.len())))).collect(),
    };
    let deep: BTreeSet<u32> = targets.iter().map(|t| t.0).collect();
    let count = changes(doc)
        .iter()
        .filter(|c| {
            hit(c.rev)
                && match range {
                    None => true,
                    Some((a, b)) => (c.a.s == a.s && (c.a.b, c.a.o) < (b.b, b.o) && (a.b, a.o) < (c.b.b, c.b.o)) || (c.a.s != a.s && deep.contains(&c.a.s)),
                }
        })
        .count();
    let mut flags: BTreeMap<u32, BTreeMap<usize, Flags>> = BTreeMap::new();
    for (s, k, lo, hi) in targets {
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        if p.len() == 0 {
            for r in &mut p.runs {
                for id in [&mut r.a.ins, &mut r.a.del, &mut r.a.fmt] {
                    if hit(*id) {
                        *id = 0;
                    }
                }
            }
            p.normalize();
            continue;
        }
        if lo >= hi {
            continue;
        }
        let i = p.split_run(lo);
        let j = p.split_run(hi.min(p.len()));
        let n = p.runs.len();
        let mut gone = vec![false; n];
        let mut empty_attr = None;
        for (idx, r) in p.runs.iter_mut().enumerate().take(j).skip(i) {
            if if accept { hit(r.a.del) } else { hit(r.a.ins) } {
                gone[idx] = true;
                empty_attr.get_or_insert_with(|| Attr { ins: 0, del: 0, fmt: 0, inl: None, ..r.a.clone() });
                continue;
            }
            for id in [&mut r.a.ins, &mut r.a.del, &mut r.a.fmt] {
                if hit(*id) {
                    *id = 0;
                }
            }
        }
        if gone.iter().any(|g| *g) {
            let f = Flags { first: gone[0], last: gone[n - 1], any: true };
            let runs: Vec<Run> = std::mem::take(&mut p.runs).into_iter().zip(gone).filter(|(_, g)| !g).map(|(r, _)| r).collect();
            p.runs = runs;
            if p.runs.is_empty() {
                p.runs.push(Run { t: String::new(), a: empty_attr.unwrap_or_default() });
            }
            flags.entry(s).or_default().insert(k, f);
        }
        p.normalize();
    }
    // Absätze verschmelzen bzw. leer gewordene entfernen
    for (s, fl) in flags {
        let Some(st) = doc.stories.get_mut(&s) else { continue };
        let mut f: Vec<Option<Flags>> = (0..st.blocks.len()).map(|k| fl.get(&k).copied()).collect();
        for k in (0..st.blocks.len().saturating_sub(1)).rev() {
            let (Some(x), Some(y)) = (f[k], f[k + 1]) else { continue };
            if x.last && y.first {
                if let (Some(p), Some(q)) = (st.para(k), st.para(k + 1)) {
                    let m = merge_paras(p.clone(), q);
                    st.blocks[k] = Block::para(m);
                    st.blocks.remove(k + 1);
                    f[k] = Some(Flags { first: x.first, last: y.last, any: true });
                    f.remove(k + 1);
                }
            }
        }
        for k in (0..st.blocks.len()).rev() {
            if !f[k].is_some_and(|x| x.any) || st.blocks.len() <= 1 || !st.para(k).is_some_and(|p| p.len() == 0) {
                continue;
            }
            let prev_t = k > 0 && st.blocks[k - 1].is_table();
            let next_t = st.blocks.get(k + 1).is_some_and(Block::is_table);
            let last = k + 1 == st.blocks.len();
            if (prev_t && next_t) || (last && prev_t) {
                continue;
            }
            st.blocks.remove(k);
        }
        st.fix();
    }
    doc.gc();
    prune_revs(doc);
    count
}

/// Entfernt Änderungen aus `doc.revs`, auf die kein Zeichen mehr verweist.
fn prune_revs(doc: &mut Doc) {
    let mut used = BTreeSet::new();
    for st in doc.stories.values() {
        for p in st.blocks.iter().filter_map(Block::as_para) {
            for r in &p.runs {
                used.extend([r.a.ins, r.a.del, r.a.fmt]);
            }
        }
    }
    doc.revs.retain(|r| used.contains(&r.id));
}

// ---------------------------------------------------------------- Vergleichen

fn lcs<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n.saturating_mul(m) > 9_000_000 {
        return Vec::new();
    }
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * (m + 1) + j] = if a[i] == b[j] { dp[(i + 1) * (m + 1) + j + 1] + 1 } else { dp[(i + 1) * (m + 1) + j].max(dp[i * (m + 1) + j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * (m + 1) + j] >= dp[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

static COMPARE_CHARS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Vergleichen zeichenweise (`true`) statt wortweise (Vorgabe) – Einstellung der OwnWrite-Optionen.
pub fn set_compare_chars(chars: bool) {
    COMPARE_CHARS.store(chars, std::sync::atomic::Ordering::Relaxed);
}

/// Zerlegt Zeichen in Wörter (zusammenhängende Wortzeichen) und Einzelzeichen.
fn tokens(cs: &[(char, Attr)]) -> Vec<(usize, usize)> {
    let mut v: Vec<(usize, usize)> = Vec::new();
    let chars = COMPARE_CHARS.load(std::sync::atomic::Ordering::Relaxed);
    for (i, (c, _)) in cs.iter().enumerate() {
        match v.last_mut() {
            Some(l) if !chars && nav::is_word(*c) && nav::is_word(cs[i - 1].0) && l.1 == i => l.1 = i + 1,
            _ => v.push((i, i + 1)),
        }
    }
    v
}

fn char_attrs(p: &Para) -> Vec<(char, Attr)> {
    p.runs.iter().flat_map(|r| r.t.chars().map(move |c| (c, r.a.clone()))).collect()
}

/// Wortweiser Vergleich zweier Absätze: Ergebnis hat das Absatzformat von `newp`.
fn word_diff(oldp: &Para, newp: &Para, rev: u32) -> Para {
    let oc = char_attrs(oldp);
    let nc = char_attrs(newp);
    let ot = tokens(&oc);
    let nt = tokens(&nc);
    let key = |cs: &[(char, Attr)], t: &(usize, usize)| cs[t.0..t.1].iter().map(|x| x.0).collect::<String>();
    let ok: Vec<String> = ot.iter().map(|t| key(&oc, t)).collect();
    let nk: Vec<String> = nt.iter().map(|t| key(&nc, t)).collect();
    let pairs = lcs(&ok, &nk);
    let mut runs: Vec<Run> = Vec::new();
    let mut push = |c: char, a: Attr| runs.push(Run { t: c.to_string(), a });
    let (mut x, mut y) = (0, 0);
    for (pa, pb) in pairs.iter().copied().chain(std::iter::once((ot.len(), nt.len()))) {
        for t in &ot[x..pa] {
            for (c, a) in &oc[t.0..t.1] {
                push(*c, Attr { del: rev, ins: 0, ..a.clone() });
            }
        }
        for t in &nt[y..pb] {
            for (c, a) in &nc[t.0..t.1] {
                push(*c, Attr { ins: rev, del: 0, ..a.clone() });
            }
        }
        if pb < nt.len() {
            for (c, a) in &nc[nt[pb].0..nt[pb].1] {
                push(*c, a.clone());
            }
        }
        x = pa + 1;
        y = pb + 1;
    }
    let mut q = Para { runs, ..newp.clone() };
    if q.runs.is_empty() {
        q.runs.push(newp.runs.first().cloned().unwrap_or_default());
    }
    q.normalize();
    q
}

/// Setzt in einem Block (Tabellen: in allen Zellinhalten) die Marke `ins`/`del`.
fn mark(doc: &mut Doc, blk: &mut Block, del: bool, rev: u32, seen: &mut BTreeSet<u32>) {
    match blk {
        Block::Para(p) => {
            for r in &mut std::sync::Arc::make_mut(p).runs {
                if del {
                    r.a.del = rev;
                } else {
                    r.a.ins = rev;
                }
            }
        }
        Block::Table(t) => {
            let cells: Vec<u32> = t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story)).collect();
            for s in cells {
                if !seen.insert(s) {
                    continue;
                }
                let Some(mut st) = doc.stories.remove(&s) else { continue };
                for b in &mut st.blocks {
                    mark(doc, b, del, rev, seen);
                }
                doc.stories.insert(s, st);
            }
        }
    }
}

fn block_key(doc: &Doc, blk: &Block) -> String {
    match blk {
        Block::Para(p) => format!("P{}", p.text()),
        Block::Table(_) => format!("T{}", edit::fragment_of_blocks(doc, vec![blk.clone()]).to_text()),
    }
}

/// Vergleicht zwei Fassungen: Ergebnis ist `new` mit allen Unterschieden zu `old` als nachverfolgte Änderungen
/// (Absätze per LCS zugeordnet, geänderte Absätze wortweise; nur Haupttext, Tabellen als Ganzes).
pub fn compare(old: &Doc, new: &Doc, author: &str, time: &str) -> Doc {
    let mut out = new.clone();
    let rev = new_rev(&mut out, author, time);
    let ob = old.body().blocks.clone();
    let nb = new.body().blocks.clone();
    let ka: Vec<String> = ob.iter().map(|b| block_key(old, b)).collect();
    let kb: Vec<String> = nb.iter().map(|b| block_key(new, b)).collect();
    let pairs = lcs(&ka, &kb);
    let mut res: Vec<Block> = Vec::new();
    let mut seen = BTreeSet::new();
    let import = |out: &mut Doc, blk: &Block| -> Block {
        let f = edit::fragment_of_blocks(old, vec![blk.clone()]);
        edit::import_fragment(out, &f, true).into_iter().next().unwrap_or_else(|| Block::para(Para::default()))
    };
    let (mut i, mut j) = (0, 0);
    for (pa, pb) in pairs.iter().copied().chain(std::iter::once((ob.len(), nb.len()))) {
        let k = (pa - i).min(pb - j);
        for d in 0..k {
            let (bo, bn) = (&ob[i + d], &nb[j + d]);
            match (bo, bn) {
                (Block::Para(_), Block::Para(pn)) => {
                    let io = import(&mut out, bo);
                    let po = io.as_para().cloned().unwrap_or_default();
                    res.push(Block::para(word_diff(&po, pn, rev)));
                }
                _ => {
                    let mut x = import(&mut out, bo);
                    if x.as_para().is_none_or(|p| p.len() > 0) {
                        mark(&mut out, &mut x, true, rev, &mut seen);
                        res.push(x);
                    }
                    let mut y = bn.clone();
                    mark(&mut out, &mut y, false, rev, &mut seen);
                    res.push(y);
                }
            }
        }
        for bo in &ob[i + k..pa] {
            let mut x = import(&mut out, bo);
            if x.as_para().is_some_and(|p| p.len() == 0) {
                continue;
            }
            mark(&mut out, &mut x, true, rev, &mut seen);
            res.push(x);
        }
        for bn in &nb[j + k..pb] {
            let mut y = bn.clone();
            mark(&mut out, &mut y, false, rev, &mut seen);
            res.push(y);
        }
        if pa < ob.len() && pb < nb.len() {
            res.push(nb[pb].clone());
        }
        i = pa + 1;
        j = pb + 1;
    }
    let body = out.story_mut(BODY);
    body.blocks = res;
    body.fix();
    out.gc();
    if changes(&out).iter().any(|c| c.rev == rev) {
        out.set.track = true;
    } else {
        out.revs.retain(|r| r.id != rev);
    }
    out
}

/// Setzt den Kommentar zu einer Änderung („Warum?“). Liefert, ob es die Änderung gibt.
pub fn set_rev_comment(doc: &mut Doc, rev: u32, text: &str) -> bool {
    match doc.revs.iter_mut().find(|r| r.id == rev) {
        Some(r) => {
            r.comment = text.trim().to_string();
            true
        }
        None => false,
    }
}

/// Kommentar zu einer Änderung ("" = keiner).
pub fn rev_comment(doc: &Doc, rev: u32) -> String {
    doc.revs.iter().find(|r| r.id == rev).map(|r| r.comment.clone()).unwrap_or_default()
}

/// Führt ein anderes Dokument zusammen: Seine Fassung (bei eigenen nachverfolgten Änderungen: mit allen angenommen) wird
/// mit `cur` verglichen; jeder Unterschied wird eine Änderung von `author`. Ergebnis: Text und Formate der anderen
/// Fassung samt den Änderungen, plus die Zahl der Änderungen. Annehmen aller Änderungen ergibt die andere Fassung,
/// Ablehnen aller den heutigen Stand.
pub fn merge_document(cur: &Doc, other: &Doc, author: &str, time: &str) -> (Doc, usize) {
    let mut o = other.clone();
    // Änderungen des anderen Dokuments tragen oft den eigentlichen Autor
    let who = o.revs.first().map(|r| r.author.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| author.to_string());
    if !o.revs.is_empty() {
        accept(&mut o, Which::All);
    }
    let mut base = cur.clone();
    if !base.revs.is_empty() {
        accept(&mut base, Which::All);
    }
    let out = compare(&base, &o, &who, time);
    let n = changes(&out).len();
    (out, n)
}

// ---------------------------------------------------------------- Versionen

/// Speichert den aktuellen Stand als Version (höchstens [`MAX_VERSIONS`], älteste fallen weg).
pub fn save_version(doc: &mut Doc, name: &str, author: &str, time: &str) {
    let mut copy = doc.clone();
    copy.versions.clear();
    doc.versions.push(Version { name: name.into(), time: time.into(), author: author.into(), data: copy.to_json() });
    while doc.versions.len() > MAX_VERSIONS {
        doc.versions.remove(0);
    }
}

/// Inhalt der Version `i` (ohne Versionsliste).
pub fn version_doc(doc: &Doc, i: usize) -> Option<Doc> {
    doc.versions.get(i).map(|v| {
        let mut d = Doc::from_json(&v.data);
        d.versions.clear();
        d
    })
}

/// Stellt Version `i` wieder her; der bisherige Stand wird vorher als Version gesichert, die Versionsliste bleibt.
pub fn restore_version(doc: &mut Doc, i: usize, author: &str, time: &str) -> bool {
    let Some(mut old) = version_doc(doc, i) else { return false };
    save_version(doc, "Vor dem Wiederherstellen", author, time);
    old.versions = std::mem::take(&mut doc.versions);
    old.next_id = old.next_id.max(doc.next_id);
    *doc = old;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit::tests::{check, doc_of, frame_at, table_at};

    fn texts(d: &Doc, s: u32) -> Vec<String> {
        d.story(s).blocks.iter().map(|b| b.as_para().map(Para::text).unwrap_or_else(|| "<T>".into())).collect()
    }

    #[test]
    fn aenderung_wiederverwenden() {
        let mut d = Doc::new();
        let a = new_rev(&mut d, "Anna", "10:00");
        let b = new_rev(&mut d, "Bert", "10:00");
        assert_ne!(a, b);
        assert_eq!(new_rev(&mut d, "Anna", "10:00"), a);
        assert_ne!(new_rev(&mut d, "Anna", "10:01"), a);
        assert_eq!(d.revs.len(), 3);
    }

    #[test]
    fn einfuegen_loeschen_annehmen() {
        let mut d = doc_of(&["Hallo Welt"]);
        let r = new_rev(&mut d, "A", "t");
        let p = insert(&mut d, Pos::body(0, 5), " schöne", &Attr::default(), r);
        assert_eq!(p, Pos::body(0, 12));
        assert_eq!(texts(&d, BODY), vec!["Hallo schöne Welt"]);
        // eigenes Eingefügtes wirklich löschen, anderes markieren
        let p = delete(&mut d, Pos::body(0, 3), Pos::body(0, 9), r);
        assert_eq!(texts(&d, BODY), vec!["Halloöne Welt"]);
        assert_eq!(p, Pos::body(0, 5), "hinter dem Bereich (gelöschter Text bleibt sichtbar)");
        let ch = changes(&d);
        assert_eq!(ch.len(), 2);
        assert_eq!((ch[0].kind, ch[0].text.as_str(), ch[0].a, ch[0].b), (ChangeKind::Del, "lo", Pos::body(0, 3), Pos::body(0, 5)));
        assert_eq!((ch[1].kind, ch[1].text.as_str()), (ChangeKind::Ins, "öne"));
        assert_eq!(change_at(&d, Pos::body(0, 4)).unwrap().kind, ChangeKind::Del);
        assert_eq!(change_at(&d, Pos::body(0, 12)), None);
        let mut e = d.clone();
        assert_eq!(accept(&mut d, Which::All), 2);
        assert_eq!(texts(&d, BODY), vec!["Halöne Welt"]);
        assert!(changes(&d).is_empty() && d.revs.is_empty());
        assert_eq!(reject(&mut e, Which::All), 2);
        assert_eq!(texts(&e, BODY), vec!["Hallo Welt"]);
        check(&d);
        check(&e);
    }

    #[test]
    fn ruecktaste_nachverfolgt() {
        let mut d = doc_of(&["abc"]);
        let r = new_rev(&mut d, "A", "t");
        let p = delete_dir(&mut d, Pos::body(0, 2), Pos::body(0, 3), r, true);
        assert_eq!(p, Pos::body(0, 2));
        let p = delete_dir(&mut d, Pos::body(0, 1), Pos::body(0, 2), r, true);
        assert_eq!(p, Pos::body(0, 1));
        assert_eq!(changes(&d).len(), 1, "zusammengefasst");
        assert_eq!(changes(&d)[0].text, "bc");
        assert_eq!(delete_dir(&mut d, Pos::body(0, 1), Pos::new(4, 0, 0), r, false), Pos::body(0, 1));
        check(&d);
    }

    #[test]
    fn ueber_absaetze_und_tabellen() {
        let mut d = doc_of(&["eins", "zwei", "drei"]);
        let c = table_at(&mut d, BODY, 2, 1, 1);
        let r = new_rev(&mut d, "A", "t");
        // eins [ns | zwei | T | dr] ei
        let p = delete(&mut d, Pos::body(0, 2), Pos::body(3, 2), r);
        assert_eq!(p, Pos::body(3, 2));
        // die Zelle ist eine eigene Story → eigene Änderung
        let ch = changes(&d);
        assert_eq!(ch.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["ns\nzwei", "A1", "dr"]);
        assert_eq!(ch[1].a.s, c[0]);
        check(&d);
        let mut e = d.clone();
        assert_eq!(accept(&mut d, Which::Rev(r)), 3);
        check(&d);
        // „ei“ + „zwei“ leer → entfernt, Tabelle bleibt (Zelle leer)
        assert_eq!(texts(&d, BODY), vec!["ei", "<T>", "ei"]);
        assert_eq!(texts(&d, c[0]), vec![""]);
        assert_eq!(reject(&mut e, Which::All), 3);
        assert_eq!(texts(&e, BODY), vec!["eins", "zwei", "<T>", "drei"]);
        check(&e);
    }

    #[test]
    fn verschmelzen_beim_annehmen() {
        let mut d = doc_of(&["abc", "def"]);
        let r = new_rev(&mut d, "A", "t");
        delete(&mut d, Pos::body(0, 1), Pos::body(1, 2), r);
        accept(&mut d, Which::All);
        assert_eq!(texts(&d, BODY), vec!["af"]);
        // eingefügte Absätze ablehnen
        let mut d = doc_of(&["x"]);
        let r = new_rev(&mut d, "A", "t");
        insert(&mut d, Pos::body(0, 1), "neu\nzeile", &Attr::default(), r);
        assert_eq!(texts(&d, BODY), vec!["xneu", "zeile"]);
        assert_eq!(changes(&d).len(), 1);
        assert_eq!(reject(&mut d, Which::All), 1);
        assert_eq!(texts(&d, BODY), vec!["x"]);
        check(&d);
    }

    #[test]
    fn bereich_und_einzelne() {
        let mut d = doc_of(&["aaa bbb ccc"]);
        let r1 = new_rev(&mut d, "A", "1");
        let r2 = new_rev(&mut d, "B", "2");
        delete(&mut d, Pos::body(0, 0), Pos::body(0, 3), r1);
        delete(&mut d, Pos::body(0, 8), Pos::body(0, 11), r2);
        insert(&mut d, Pos::body(0, 4), "X", &Attr::default(), r2);
        assert_eq!(changes(&d).len(), 3);
        // Cursor in der Änderung
        assert_eq!(accept(&mut d, Which::Range(Pos::body(0, 1), Pos::body(0, 1))), 1);
        assert_eq!(texts(&d, BODY), vec![" Xbbb ccc"]);
        assert_eq!(d.revs.len(), 1);
        assert_eq!(reject(&mut d, Which::Range(Pos::body(0, 0), Pos::body(0, 3))), 1);
        assert_eq!(texts(&d, BODY), vec![" bbb ccc"]);
        assert_eq!(reject(&mut d, Which::Rev(r1)), 0);
        assert_eq!(accept(&mut d, Which::Rev(r2)), 1);
        assert_eq!(texts(&d, BODY), vec![" bbb "]);
        assert_eq!(accept(&mut d, Which::Range(Pos::body(0, 0), Pos::new(9, 0, 0))), 0);
        assert!(d.revs.is_empty());
        check(&d);
    }

    #[test]
    fn eingefuegten_rahmen_ablehnen() {
        let mut d = doc_of(&["ab"]);
        let r = new_rev(&mut d, "A", "t");
        frame_at(&mut d, Pos::body(0, 1), "R");
        d.story_mut(BODY).para_mut(0).unwrap().restyle(1, 2, &mut |a| a.ins = r);
        assert_eq!(reject(&mut d, Which::All), 1);
        assert!(d.frames.is_empty());
        assert_eq!(d.stories.len(), 1);
        check(&d);
    }

    #[test]
    fn format_aenderung() {
        let mut d = doc_of(&["abc"]);
        d.story_mut(BODY).para_mut(0).unwrap().restyle(0, 2, &mut |a| {
            a.fmt = 9;
            a.p.bold = Some(true);
        });
        d.revs.push(Rev { id: 9, ..Default::default() });
        assert_eq!(changes(&d)[0].kind, ChangeKind::Fmt);
        assert_eq!(accept(&mut d, Which::All), 1);
        assert_eq!(d.body().para(0).unwrap().runs[0].a.p.bold, Some(true));
        assert!(d.revs.is_empty());
    }

    #[test]
    fn text_gekuerzt() {
        let mut d = doc_of(&[&"x".repeat(200)]);
        let r = new_rev(&mut d, "A", "t");
        delete(&mut d, Pos::body(0, 0), Pos::body(0, 200), r);
        let c = &changes(&d)[0];
        assert_eq!(c.text.chars().count(), TEXT_MAX + 1);
        assert!(c.text.ends_with('…'));
    }

    #[test]
    fn vergleichen() {
        let old = doc_of(&["Erster Absatz bleibt.", "Hier steht alter Text.", "Weg damit.", "Ende"]);
        let mut new = doc_of(&["Erster Absatz bleibt.", "Hier steht neuer Text.", "Ganz neu.", "Ende"]);
        table_at(&mut new, BODY, 3, 1, 1);
        let out = compare(&old, &new, "Vergleich", "2026-02-02T12:00");
        check(&out);
        assert!(out.set.track);
        let ch = changes(&out);
        let kinds: Vec<(ChangeKind, String)> = ch.iter().map(|c| (c.kind, c.text.clone())).collect();
        assert_eq!(kinds, vec![(ChangeKind::Del, "alter".into()), (ChangeKind::Ins, "neuer".into()), (ChangeKind::Del, "Weg".into()), (ChangeKind::Ins, "Ganz".into()), (ChangeKind::Del, "damit".into()), (ChangeKind::Ins, "neu".into()), (ChangeKind::Ins, "A1".into())]);
        // Ablehnen ergibt den alten Text, Annehmen den neuen
        let mut r = out.clone();
        reject(&mut r, Which::All);
        assert_eq!(r.body().plain(), old.body().plain());
        let mut a = out.clone();
        accept(&mut a, Which::All);
        assert_eq!(a.body().plain(), new.body().plain());
        check(&a);
        check(&r);
        // gleiche Fassungen: keine Änderung, keine verwaiste Rev
        let same = compare(&old, &old, "V", "t");
        assert!(changes(&same).is_empty() && same.revs.is_empty() && !same.set.track);
        // Rahmen im gelöschten Text werden mit neuen IDs übernommen
        let mut o2 = doc_of(&["mit Rahmen", "x"]);
        frame_at(&mut o2, Pos::body(0, 3), "R");
        let n2 = doc_of(&["y"]);
        let out = compare(&o2, &n2, "V", "t");
        check(&out);
        assert_eq!(out.frames.len(), 1);
    }

    #[test]
    fn versionen() {
        let mut d = doc_of(&["eins"]);
        save_version(&mut d, "erste", "A", "t1");
        crate::ownwrite::edit::insert_text(&mut d, Pos::body(0, 4), " zwei", &Attr::default());
        save_version(&mut d, "zweite", "A", "t2");
        assert_eq!(d.versions.len(), 2);
        assert_eq!(d.versions[1].author, "A");
        let v0 = version_doc(&d, 0).unwrap();
        assert_eq!(v0.plain_text(), "eins");
        assert!(v0.versions.is_empty());
        assert!(version_doc(&d, 5).is_none());
        assert!(restore_version(&mut d, 0, "B", "t3"));
        assert_eq!(d.plain_text(), "eins");
        assert_eq!(d.versions.len(), 3);
        assert_eq!(d.versions[2].name, "Vor dem Wiederherstellen");
        assert!(!restore_version(&mut d, 9, "B", "t4"));
        for i in 0..40 {
            save_version(&mut d, &format!("v{i}"), "A", "t");
        }
        assert_eq!(d.versions.len(), MAX_VERSIONS);
        assert_eq!(d.versions.last().unwrap().name, "v39");
        check(&d);
    }

    #[test]
    fn aenderungskommentar_und_zusammenfuehren() {
        let mut d = crate::ownwrite::edit::tests::doc_of(&["Erster Satz.", "Zweiter Satz."]);
        let rev = new_rev(&mut d, "Anna", "2026-01-01T10:00");
        assert!(set_rev_comment(&mut d, rev, "  Weil es besser klingt "));
        assert_eq!(rev_comment(&d, rev), "Weil es besser klingt");
        assert!(!set_rev_comment(&mut d, 99999, "x"));
        assert_eq!(rev_comment(&d, 99999), "");
        // Zusammenführen: andere Fassung mit geändertem zweiten Absatz
        let base = crate::ownwrite::edit::tests::doc_of(&["Erster Satz.", "Zweiter Satz."]);
        let other = crate::ownwrite::edit::tests::doc_of(&["Erster Satz.", "Zweiter geänderter Satz."]);
        let (m, n) = merge_document(&base, &other, "Berta", "2026-01-02T10:00");
        assert!(n > 0);
        assert!(m.revs.iter().any(|r| r.author == "Berta"));
        let mut acc = m.clone();
        accept(&mut acc, Which::All);
        assert_eq!(acc.body().para(1).unwrap().text(), "Zweiter geänderter Satz.");
        let mut rej = m.clone();
        reject(&mut rej, Which::All);
        assert_eq!(rej.body().para(1).unwrap().text(), "Zweiter Satz.");
        // gleiches Dokument: keine Änderungen
        let (_, n0) = merge_document(&base, &base, "X", "t");
        assert_eq!(n0, 0);
    }
}
