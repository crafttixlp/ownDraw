//! Live-Zusammenarbeit im Textdokument: Operationen auf dem Modell, Diff zweier Stände, Anwenden, Transformieren
//! (einfaches OT mit Server-Reihenfolge) und der Abgleich eines Clients ([`Client`]) bzw. des Servers ([`Server`]).
//! Protokoll: `docs/web-api.md`, Abschnitt „Kollaboration im Textdokument“.
//!
//! Operationen ([`TOp`]):
//! - `text`: Text eines Absatzes (Story, Blockindex) als Folge Behalten/Löschen/Einfügen ([`Seg`]) über die Zeichen.
//!   Formatänderungen eines Bereichs sind „löschen + mit neuem Format einfügen“ desselben Texts.
//! - `head`: Absatzeigenschaften ohne Text (Vorlage, direkte Formatierung, Liste, Bereich …) – zuletzt gewinnt.
//! - `blocks`: Blöcke einer Story einfügen/löschen (Absatz teilen/verbinden, Tabelle einfügen …).
//! - `block`: einen Block ganz ersetzen (Tabellen-Aufbau, Rückfall, wenn sich ein Absatz nicht als `text` ausdrücken lässt).
//! - `story`: eine ganze Story anlegen, ersetzen oder entfernen (neue Zellen, Rahmen, Noten).
//! - `part`: übrige Teile des Dokuments als JSON (Vorlagen, Einstellungen, je Rahmen/Note ein Eintrag …) – zuletzt gewinnt.
//!
//! Ablauf: Der Server vergibt Folgenummern und transformiert eine eingehende Operation gegen alle, die nach dem
//! Stand des Absenders (`base`) angewendet wurden. Ein Client hat höchstens eine Gruppe unterwegs (`inflight`) und
//! sammelt weitere (`buffer`); eingehende fremde Operationen transformiert er gegen beide. Bei gleicher Stelle steht
//! die früher (beim Server) eingeordnete Einfügung links. So haben nach allen Bestätigungen alle denselben Stand.

use super::model::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Arc;

/// Ein Abschnitt einer Folgen-Operation: Behalten, Löschen (Anzahl Elemente) oder Einfügen.
/// Nach dem letzten Abschnitt bleibt der Rest unverändert.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Seg<T> {
    R(usize),
    D(usize),
    I(Vec<T>),
}

/// Element einer Folge mit Länge (Run: Zeichenzahl, Block: 1).
pub trait Item: Clone {
    fn n(&self) -> usize;
}

impl Item for Run {
    fn n(&self) -> usize {
        self.len()
    }
}

impl Item for Block {
    fn n(&self) -> usize {
        1
    }
}

fn ins_len<T: Item>(v: &[T]) -> usize {
    v.iter().map(Item::n).sum()
}

/// Operation auf einem Textdokument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "o", rename_all = "lowercase")]
pub enum TOp {
    Text { s: u32, b: usize, t: Vec<Seg<Run>> },
    Head { s: u32, b: usize, p: Para },
    Blocks { s: u32, t: Vec<Seg<Block>> },
    Block { s: u32, b: usize, v: Block },
    Story { s: u32, v: Option<Story> },
    Part { k: String, v: Value },
}

impl TOp {
    fn story(&self) -> Option<u32> {
        match self {
            TOp::Text { s, .. } | TOp::Head { s, .. } | TOp::Blocks { s, .. } | TOp::Block { s, .. } | TOp::Story { s, .. } => Some(*s),
            TOp::Part { .. } => None,
        }
    }
    /// Blockindex der Operationen auf einem einzelnen Block.
    fn block(&self) -> Option<usize> {
        match self {
            TOp::Text { b, .. } | TOp::Head { b, .. } | TOp::Block { b, .. } => Some(*b),
            _ => None,
        }
    }
    fn with_block(&self, nb: usize) -> TOp {
        let mut o = self.clone();
        if let TOp::Text { b, .. } | TOp::Head { b, .. } | TOp::Block { b, .. } = &mut o {
            *b = nb;
        }
        o
    }
}

/// Operationen als JSON (Liste).
pub fn ops_to_json(ops: &[TOp]) -> Value {
    serde_json::to_value(ops).unwrap_or(Value::Array(Vec::new()))
}

/// Operationen aus JSON; `None` bei ungültigem Inhalt.
pub fn ops_from_json(v: &Value) -> Option<Vec<TOp>> {
    serde_json::from_value(v.clone()).ok()
}

// ---------------------------------------------------------------- Folgen

fn push<T: Item>(out: &mut Vec<Seg<T>>, s: Seg<T>) {
    let s = match (out.last_mut(), s) {
        (_, Seg::R(0) | Seg::D(0)) => return,
        (_, Seg::I(v)) if v.is_empty() => return,
        (Some(Seg::R(a)), Seg::R(b)) => {
            *a += b;
            return;
        }
        (Some(Seg::D(a)), Seg::D(b)) => {
            *a += b;
            return;
        }
        (Some(Seg::I(a)), Seg::I(b)) => {
            a.extend(b);
            return;
        }
        (_, s) => s,
    };
    out.push(s);
}

/// Fasst gleiche Nachbarn zusammen und lässt das abschließende Behalten weg.
fn norm<T: Item>(v: Vec<Seg<T>>) -> Vec<Seg<T>> {
    let mut out = Vec::with_capacity(v.len());
    for s in v {
        push(&mut out, s);
    }
    while matches!(out.last(), Some(Seg::R(_))) {
        out.pop();
    }
    out
}

fn seg_len<T: Item>(s: &Seg<T>) -> usize {
    match s {
        Seg::R(n) | Seg::D(n) => *n,
        Seg::I(v) => ins_len(v),
    }
}

/// Wendet eine Folgen-Operation auf Elemente an (Längen werden begrenzt, nie Panik).
fn apply_seq<T: Clone>(old: &[T], t: &[Seg<T>]) -> Vec<T> {
    let mut out = Vec::with_capacity(old.len());
    let mut pos = 0usize;
    for s in t {
        match s {
            Seg::R(n) => {
                let e = pos.saturating_add(*n).min(old.len());
                out.extend_from_slice(&old[pos.min(e)..e]);
                pos = e;
            }
            Seg::D(n) => pos = pos.saturating_add(*n).min(old.len()),
            Seg::I(v) => out.extend(v.iter().cloned()),
        }
    }
    out.extend_from_slice(&old[pos.min(old.len())..]);
    out
}

/// `a` so umformen, dass es nach `b` (gleicher Ausgangsstand) angewendet werden kann. `a_first`: `a` ist beim Server
/// früher eingeordnet (seine Einfügung steht bei gleicher Stelle links).
pub fn transform_seq<T: Item>(a: &[Seg<T>], b: &[Seg<T>], a_first: bool) -> Vec<Seg<T>> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    let (mut ar, mut br): (Option<usize>, Option<usize>) = (None, None);
    loop {
        let (ac, bc) = (a.get(i), b.get(j));
        if let Some(Seg::I(v)) = ac {
            if a_first || !matches!(bc, Some(Seg::I(_))) {
                push(&mut out, Seg::I(v.clone()));
                i += 1;
                continue;
            }
        }
        if let Some(Seg::I(v)) = bc {
            push(&mut out, Seg::R(ins_len(v)));
            j += 1;
            continue;
        }
        let Some(ac) = ac else { break };
        let Some(bc) = bc else {
            // b ist zu Ende (Rest bleibt): Rest von a übernehmen
            let first = match (ac, ar) {
                (Seg::R(_), Some(k)) => Seg::R(k),
                (Seg::D(_), Some(k)) => Seg::D(k),
                (s, _) => s.clone(),
            };
            push(&mut out, first);
            for s in &a[i + 1..] {
                push(&mut out, s.clone());
            }
            break;
        };
        let an = ar.unwrap_or_else(|| seg_len(ac));
        let bn = br.unwrap_or_else(|| seg_len(bc));
        let n = an.min(bn);
        match (ac, bc) {
            (Seg::R(_), Seg::R(_)) => push(&mut out, Seg::R(n)),
            (Seg::D(_), Seg::R(_)) => push(&mut out, Seg::D(n)),
            _ => {}
        }
        if an == n {
            i += 1;
            ar = None;
        } else {
            ar = Some(an - n);
        }
        if bn == n {
            j += 1;
            br = None;
        } else {
            br = Some(bn - n);
        }
    }
    norm(out)
}

/// Neuer Index eines Elements (`None`, wenn es gelöscht wurde).
pub fn map_item<T: Item>(t: &[Seg<T>], x: usize) -> Option<usize> {
    let (mut old, mut new) = (0usize, 0usize);
    for s in t {
        match s {
            Seg::R(n) => {
                if x < old + n {
                    return Some(new + (x - old));
                }
                old += n;
                new += n;
            }
            Seg::D(n) => {
                if x < old + n {
                    return None;
                }
                old += n;
            }
            Seg::I(v) => new += ins_len(v),
        }
    }
    Some(new + x.saturating_sub(old))
}

/// Neue Lage einer Lücke (Schreibmarke zwischen Zeichen bzw. Blöcken). `right`: bei einer Einfügung genau hier
/// hinter das Eingefügte rücken.
pub fn map_gap<T: Item>(t: &[Seg<T>], x: usize, right: bool) -> usize {
    let (mut old, mut new) = (0usize, 0usize);
    for s in t {
        match s {
            Seg::R(n) => {
                if x < old + n {
                    return new + (x - old);
                }
                old += n;
                new += n;
            }
            Seg::D(n) => {
                if x < old + n {
                    return new;
                }
                old += n;
            }
            Seg::I(v) => {
                if x == old && !right {
                    return new;
                }
                new += ins_len(v);
            }
        }
    }
    new + x.saturating_sub(old)
}

// ---------------------------------------------------------------- Absätze

/// Läuft über die Zeichen der Runs eines Absatzes.
struct RunCur<'a> {
    runs: &'a [Run],
    i: usize,
    c: usize,
}

impl<'a> RunCur<'a> {
    fn new(runs: &'a [Run]) -> Self {
        RunCur { runs, i: 0, c: 0 }
    }
    /// `n` Zeichen übernehmen (`out = None`: überspringen).
    fn take(&mut self, mut n: usize, mut out: Option<&mut Vec<Run>>) {
        while n > 0 && self.i < self.runs.len() {
            let r = &self.runs[self.i];
            let len = r.len();
            if self.c >= len {
                self.i += 1;
                self.c = 0;
                continue;
            }
            let k = n.min(len - self.c);
            if let Some(o) = out.as_deref_mut() {
                let t: String = if self.c == 0 && k == len { r.t.clone() } else { r.t.chars().skip(self.c).take(k).collect() };
                o.push(Run { t, a: r.a.clone() });
            }
            self.c += k;
            n -= k;
            if self.c >= len {
                self.i += 1;
                self.c = 0;
            }
        }
    }
}

/// Runs des Ausschnitts `a..b` (Zeichen).
fn slice_runs(p: &Para, a: usize, b: usize) -> Vec<Run> {
    let mut c = RunCur::new(&p.runs);
    c.take(a, None);
    let mut out = Vec::new();
    c.take(b.saturating_sub(a), Some(&mut out));
    out
}

/// Text-Operation auf einen Absatz anwenden.
pub fn apply_text(p: &mut Para, t: &[Seg<Run>]) {
    let old = std::mem::take(&mut p.runs);
    let mut out: Vec<Run> = Vec::with_capacity(old.len() + 1);
    let mut c = RunCur::new(&old);
    for s in t {
        match s {
            Seg::R(n) => c.take(*n, Some(&mut out)),
            Seg::D(n) => c.take(*n, None),
            Seg::I(v) => out.extend(v.iter().filter(|r| !r.t.is_empty()).cloned()),
        }
    }
    c.take(usize::MAX, Some(&mut out));
    // eingebettete Elemente bestehen aus genau einem Zeichen
    out.retain(|r| r.a.inl.is_none() || r.t == OBJ.to_string());
    if out.is_empty() {
        // leerer Absatz: festes Format, damit jede Reihenfolge dasselbe ergibt (sonst nimmt der Diff `block`)
        out.push(Run::default());
    }
    p.runs = out;
    p.normalize();
}

/// Text-Operation von `o` nach `n` (gemeinsamer Anfang und Schluss bleiben, dazwischen ersetzen).
fn diff_text(o: &Para, n: &Para) -> Vec<Seg<Run>> {
    let oc = o.chars();
    let nc = n.chars();
    let eq = |i: usize, j: usize| oc[i].0 == nc[j].0 && o.runs[oc[i].1].a == n.runs[nc[j].1].a;
    let mut pre = 0;
    while pre < oc.len() && pre < nc.len() && eq(pre, pre) {
        pre += 1;
    }
    let mut suf = 0;
    while suf < oc.len() - pre && suf < nc.len() - pre && eq(oc.len() - 1 - suf, nc.len() - 1 - suf) {
        suf += 1;
    }
    norm(vec![Seg::R(pre), Seg::D(oc.len() - pre - suf), Seg::I(slice_runs(n, pre, nc.len() - suf))])
}

/// Absatz ohne Text (für `head`).
fn head(p: &Para) -> Para {
    Para { runs: Vec::new(), ..p.clone() }
}

fn set_head(p: &mut Para, h: &Para) {
    let runs = std::mem::take(&mut p.runs);
    *p = h.clone();
    p.runs = runs;
    if p.runs.is_empty() {
        p.runs.push(Run::default());
    }
}

fn diff_para(s: u32, b: usize, o: &Para, n: &Para, out: &mut Vec<TOp>) {
    let hd = head(o) != head(n);
    if o.runs != n.runs {
        let t = diff_text(o, n);
        let mut c = o.clone();
        apply_text(&mut c, &t);
        if c.runs != n.runs {
            // nicht als Text-Operation darstellbar (z. B. Format eines leeren Absatzes): ganzer Absatz
            out.push(TOp::Block { s, b, v: Block::para(n.clone()) });
            return;
        }
        if hd {
            out.push(TOp::Head { s, b, p: head(n) });
        }
        out.push(TOp::Text { s, b, t });
    } else if hd {
        out.push(TOp::Head { s, b, p: head(n) });
    }
}

fn same_block(a: &Block, b: &Block) -> bool {
    match (a, b) {
        (Block::Para(x), Block::Para(y)) => Arc::ptr_eq(x, y) || x == y,
        (Block::Table(x), Block::Table(y)) => Arc::ptr_eq(x, y) || x == y,
        _ => false,
    }
}

fn diff_story(s: u32, o: &Story, n: &Story, out: &mut Vec<TOp>) {
    let (ob, nb) = (&o.blocks, &n.blocks);
    let mut pre = 0;
    while pre < ob.len() && pre < nb.len() && same_block(&ob[pre], &nb[pre]) {
        pre += 1;
    }
    let mut suf = 0;
    while suf < ob.len() - pre && suf < nb.len() - pre && same_block(&ob[ob.len() - 1 - suf], &nb[nb.len() - 1 - suf]) {
        suf += 1;
    }
    let om = &ob[pre..ob.len() - suf];
    let nm = &nb[pre..nb.len() - suf];
    // Anker: unveränderte Blöcke (gleicher Speicher) in gleicher Reihenfolge; dazwischen paarweise vergleichen
    let addr = |b: &Block| match b {
        Block::Para(p) => Arc::as_ptr(p) as *const u8 as usize,
        Block::Table(t) => Arc::as_ptr(t) as *const u8 as usize,
    };
    let at: std::collections::HashMap<usize, usize> = nm.iter().enumerate().map(|(j, b)| (addr(b), j)).collect();
    let mut anchors: Vec<(usize, usize)> = Vec::new();
    for (i, b) in om.iter().enumerate() {
        if let Some(&j) = at.get(&addr(b)) {
            if anchors.last().is_none_or(|&(_, lj)| j > lj) {
                anchors.push((i, j));
            }
        }
    }
    anchors.push((om.len(), nm.len()));
    let mut t = vec![Seg::R(pre)];
    let (mut oi, mut nj) = (0usize, 0usize);
    for (ai, aj) in anchors {
        let (og, ng) = (&om[oi..ai], &nm[nj..aj]);
        let mut k = 0;
        while k < og.len() && k < ng.len() {
            let b = pre + oi + k;
            match (&og[k], &ng[k]) {
                (Block::Para(x), Block::Para(y)) => diff_para(s, b, x, y, out),
                (Block::Table(x), Block::Table(y)) => {
                    if !(Arc::ptr_eq(x, y) || x == y) {
                        out.push(TOp::Block { s, b, v: ng[k].clone() });
                    }
                }
                _ => break,
            }
            k += 1;
        }
        t.push(Seg::R(k));
        t.push(Seg::D(og.len() - k));
        t.push(Seg::I(ng[k..].to_vec()));
        if ai < om.len() {
            t.push(Seg::R(1));
        }
        (oi, nj) = (ai + 1, aj + 1);
    }
    let t = norm(t);
    if !t.is_empty() {
        out.push(TOp::Blocks { s, t });
    }
}

// ---------------------------------------------------------------- Teile des Dokuments

/// Teile, die als Ganzes abgeglichen werden (Name im Protokoll → Feld von [`Doc`]).
macro_rules! parts {
    ($($k:literal => $f:ident),* $(,)?) => {
        /// Namen der ganz abgeglichenen Teile.
        pub const PARTS: &[&str] = &[$($k),*];
        fn diff_parts(o: &Doc, n: &Doc, out: &mut Vec<TOp>) {
            $(
                if o.$f != n.$f {
                    out.push(TOp::Part { k: $k.into(), v: serde_json::to_value(&n.$f).unwrap_or(Value::Null) });
                }
            )*
        }
        fn set_whole(d: &mut Doc, k: &str, v: &Value) -> bool {
            match k {
                $($k => {
                    if let Ok(x) = serde_json::from_value(v.clone()) {
                        d.$f = x;
                    }
                    true
                })*
                _ => false,
            }
        }
    };
}

parts! {
    "styles" => styles,
    "sections" => sections,
    "comments" => comments,
    "revs" => revs,
    "sources" => sources,
    "versions" => versions,
    "merge" => merge,
    "data_sources" => data_sources,
    "meta" => meta,
    "set" => set,
    "user_fields" => user_fields,
    "bookmark_props" => bookmark_props,
}

fn diff_map<T: PartialEq + Serialize>(pre: &str, o: &std::collections::BTreeMap<u32, T>, n: &std::collections::BTreeMap<u32, T>, out: &mut Vec<TOp>) {
    for (id, v) in n {
        if o.get(id) != Some(v) {
            out.push(TOp::Part { k: format!("{pre}{id}"), v: serde_json::to_value(v).unwrap_or(Value::Null) });
        }
    }
    for id in o.keys().filter(|id| !n.contains_key(id)) {
        out.push(TOp::Part { k: format!("{pre}{id}"), v: Value::Null });
    }
}

fn set_map<T: serde::de::DeserializeOwned>(m: &mut std::collections::BTreeMap<u32, T>, id: &str, v: &Value) {
    let Ok(id) = id.parse::<u32>() else { return };
    if v.is_null() {
        m.remove(&id);
    } else if let Ok(x) = serde_json::from_value(v.clone()) {
        m.insert(id, x);
    }
}

fn set_part(d: &mut Doc, k: &str, v: &Value) {
    if set_whole(d, k, v) {
        return;
    }
    if let Some(id) = k.strip_prefix("frame:") {
        set_map(&mut d.frames, id, v);
    } else if let Some(id) = k.strip_prefix("note:") {
        set_map(&mut d.notes, id, v);
    } else if k == "next_id" {
        // Kennungen nur nach oben (vertauschbar)
        if let Some(n) = v.as_u64() {
            d.next_id = d.next_id.max(n.min(u32::MAX as u64) as u32);
        }
    }
}

// ---------------------------------------------------------------- Diff und Anwenden

/// Operationen, die `old` in `new` überführen.
pub fn diff(old: &Doc, new: &Doc) -> Vec<TOp> {
    let mut out = Vec::new();
    for (s, st) in &new.stories {
        match old.stories.get(s) {
            Some(o) if std::ptr::eq(o, st) => {}
            Some(o) => diff_story(*s, o, st, &mut out),
            None => out.push(TOp::Story { s: *s, v: Some(st.clone()) }),
        }
    }
    for s in old.stories.keys().filter(|s| !new.stories.contains_key(s)) {
        out.push(TOp::Story { s: *s, v: None });
    }
    diff_map("frame:", &old.frames, &new.frames, &mut out);
    diff_map("note:", &old.notes, &new.notes, &mut out);
    diff_parts(old, new, &mut out);
    if new.next_id > old.next_id {
        out.push(TOp::Part { k: "next_id".into(), v: Value::from(new.next_id) });
    }
    out
}

/// Eine Operation anwenden (unbekannte Ziele werden übergangen, nie Panik).
pub fn apply_op(d: &mut Doc, op: &TOp) {
    match op {
        TOp::Text { s, b, t } => {
            if let Some(p) = d.stories.get_mut(s).and_then(|st| st.para_mut(*b)) {
                apply_text(p, t);
            }
        }
        TOp::Head { s, b, p } => {
            if let Some(q) = d.stories.get_mut(s).and_then(|st| st.para_mut(*b)) {
                set_head(q, p);
            }
        }
        TOp::Blocks { s, t } => {
            if let Some(st) = d.stories.get_mut(s) {
                st.blocks = apply_seq(&st.blocks, t);
            }
        }
        TOp::Block { s, b, v } => {
            if let Some(x) = d.stories.get_mut(s).and_then(|st| st.blocks.get_mut(*b)) {
                *x = v.clone();
            }
        }
        TOp::Story { s, v } => match v {
            Some(st) => {
                d.stories.insert(*s, st.clone());
            }
            None if *s != BODY => {
                d.stories.remove(s);
            }
            None => {}
        },
        TOp::Part { k, v } => set_part(d, k, v),
    }
}

pub fn apply(d: &mut Doc, ops: &[TOp]) {
    for o in ops {
        apply_op(d, o);
    }
}

/// Stellt nach fremden Operationen die Invarianten der Stories wieder her (leere Story, Tabelle am Ende, leere
/// Absätze ohne Run). Liefert true, wenn etwas geändert wurde – der Client schickt das als eigene Änderung.
pub fn fix(d: &mut Doc) -> bool {
    let mut changed = false;
    for st in d.stories.values_mut() {
        let n = st.blocks.len();
        let ok_shape = n > 0 && !st.blocks.last().is_some_and(Block::is_table) && !st.blocks.windows(2).any(|w| w[0].is_table() && w[1].is_table());
        if !ok_shape {
            st.fix();
            changed = true;
        }
        for b in 0..st.blocks.len() {
            if st.para(b).is_some_and(|p| p.runs.is_empty()) {
                if let Some(p) = st.para_mut(b) {
                    p.runs.push(Run::default());
                    changed = true;
                }
            }
        }
    }
    changed
}

// ---------------------------------------------------------------- Transformieren

fn t1(x: &TOp, y: &TOp, x_first: bool) -> Option<TOp> {
    use TOp::*;
    // Teile: gleicher Schlüssel → zuletzt gewinnt (außer next_id: Maximum, vertauschbar)
    if let (Part { k: a, .. }, Part { k: b, .. }) = (x, y) {
        return if a == b && x_first && a != "next_id" { None } else { Some(x.clone()) };
    }
    let (Some(xs), Some(ys)) = (x.story(), y.story()) else { return Some(x.clone()) };
    if xs != ys {
        return Some(x.clone());
    }
    match (x, y) {
        (Story { .. }, Story { .. }) => (!x_first).then(|| x.clone()),
        (Story { .. }, _) => Some(x.clone()),
        // Story wurde ersetzt/entfernt: Änderungen darin entfallen
        (_, Story { .. }) => None,
        (Blocks { s, t: a }, Blocks { t: b, .. }) => Some(Blocks { s: *s, t: transform_seq(a, b, x_first) }),
        (Blocks { .. }, _) => Some(x.clone()),
        (_, Blocks { t, .. }) => {
            let b = x.block()?;
            map_item(t, b).map(|nb| x.with_block(nb))
        }
        _ => {
            let (xb, yb) = (x.block()?, y.block()?);
            if xb != yb {
                return Some(x.clone());
            }
            match (x, y) {
                (Text { s, b, t: a }, Text { t: c, .. }) => Some(Text { s: *s, b: *b, t: transform_seq(a, c, x_first) }),
                (Block { .. }, Block { .. }) | (Head { .. }, Head { .. }) => (!x_first).then(|| x.clone()),
                (Block { .. }, _) => Some(x.clone()),
                (_, Block { .. }) => None,
                _ => Some(x.clone()),
            }
        }
    }
}

/// `a` und `b` gehen vom selben Stand aus. Liefert `(a', b')`: `a'` gilt nach `b`, `b'` nach `a`.
/// `a_first`: `a` ist beim Server früher eingeordnet.
pub fn transform_pair(a: &[TOp], b: &[TOp], a_first: bool) -> (Vec<TOp>, Vec<TOp>) {
    let mut b = b.to_vec();
    let mut out = Vec::with_capacity(a.len());
    for x in a {
        let mut cur = Some(x.clone());
        let mut nb = Vec::with_capacity(b.len());
        for y in &b {
            match &cur {
                Some(xx) => {
                    let x2 = t1(xx, y, a_first);
                    nb.extend(t1(y, xx, !a_first));
                    cur = x2;
                }
                None => nb.push(y.clone()),
            }
        }
        b = nb;
        out.extend(cur);
    }
    (out, b)
}

/// Nur `a'` (siehe [`transform_pair`]).
pub fn transform(a: &[TOp], b: &[TOp], a_first: bool) -> Vec<TOp> {
    transform_pair(a, b, a_first).0
}

/// Position durch Operationen führen (Schreibmarken). `right`: an einer Einfügestelle dahinter rücken.
pub fn map_pos(ops: &[TOp], p: Pos, right: bool) -> Pos {
    let mut p = p;
    for op in ops {
        match op {
            TOp::Text { s, b, t } if *s == p.s && *b == p.b => p.o = map_gap(t, p.o, right),
            TOp::Blocks { s, t } if *s == p.s => match map_item(t, p.b) {
                Some(nb) => p.b = nb,
                None => {
                    p.b = map_gap(t, p.b, false);
                    p.o = 0;
                }
            },
            TOp::Block { s, b, v } if *s == p.s && *b == p.b => p.o = p.o.min(v.len()),
            TOp::Story { s, v } if *s == p.s => match v {
                Some(st) => {
                    p.b = p.b.min(st.blocks.len().saturating_sub(1));
                    p.o = p.o.min(st.blocks.get(p.b).map(Block::len).unwrap_or(0));
                }
                None => p = Pos::body(0, 0),
            },
            _ => {}
        }
    }
    p
}

/// Position auf das Dokument begrenzen (Story vorhanden, Block und Abstand im Bereich).
pub fn clamp_pos(d: &Doc, p: Pos) -> Pos {
    let s = if d.stories.contains_key(&p.s) { p.s } else { BODY };
    let st = d.story(s);
    let b = p.b.min(st.blocks.len().saturating_sub(1));
    let o = p.o.min(st.blocks.get(b).map(Block::len).unwrap_or(0));
    Pos { s, b, o }
}

/// Einen älteren Stand (Rückgängig-Schritt) so nachführen, dass er die fremden Operationen `r` enthält, die gerade
/// auf `cur` angewendet werden. Rückgängig nimmt dann nur eigene Schritte zurück.
pub fn rebase(snap: &Doc, cur: &Doc, r: &[TOp]) -> Doc {
    let back = diff(cur, snap);
    let r2 = transform(r, &back, true);
    let mut d = snap.clone();
    apply(&mut d, &r2);
    d
}

// ---------------------------------------------------------------- Client

/// Nachricht an den Server: Client-Kennung, Stand (letzte bekannte Folgenummer) und Operationen.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    pub cid: u64,
    pub base: u64,
    pub ops: Vec<TOp>,
}

/// Abgleich eines Clients mit dem Server.
pub struct Client {
    /// Vom Server bestätigter Stand (bis Folgenummer `rev`).
    shadow: Doc,
    /// Sichtbarer Stand beim letzten Abgleich.
    base: Doc,
    inflight: Option<(u64, Vec<TOp>)>,
    buffer: Vec<TOp>,
    /// Zuletzt gesehene Folgenummer.
    pub rev: u64,
    next_cid: u64,
}

impl Client {
    pub fn new(doc: Doc) -> Client {
        Client { shadow: doc.clone(), base: doc, inflight: None, buffer: Vec::new(), rev: 0, next_cid: 1 }
    }

    /// Unbestätigte eigene Änderungen?
    pub fn has_pending(&self) -> bool {
        self.inflight.is_some() || !self.buffer.is_empty()
    }

    /// Kennung der unterwegs befindlichen Gruppe.
    pub fn inflight_cid(&self) -> Option<u64> {
        self.inflight.as_ref().map(|(c, _)| *c)
    }

    fn send_buffer(&mut self) -> Option<Outgoing> {
        if self.inflight.is_some() || self.buffer.is_empty() {
            return None;
        }
        let ops = std::mem::take(&mut self.buffer);
        let cid = self.next_cid;
        self.next_cid += 1;
        self.inflight = Some((cid, ops.clone()));
        Some(Outgoing { cid, base: self.rev, ops })
    }

    /// Lokale Änderungen seit dem letzten Abgleich aufnehmen; liefert ggf. die zu sendende Nachricht.
    pub fn local(&mut self, now: &Doc) -> Option<Outgoing> {
        let ops = diff(&self.base, now);
        if !ops.is_empty() {
            self.base = now.clone();
            self.buffer.extend(ops);
        }
        self.send_buffer()
    }

    /// Lokale Änderungen verwerfen (nur Lesen): Operationen, die den sichtbaren Stand `now` auf den letzten Stand
    /// zurücksetzen.
    pub fn revert_local(&mut self, now: &Doc) -> Vec<TOp> {
        diff(now, &self.base)
    }

    /// Fremde Operationen (Folgenummer `seq`). Vorher [`Client::local`] aufrufen. Liefert die Operationen, die der
    /// Aufrufer auf seinen sichtbaren Stand anwenden muss.
    pub fn remote(&mut self, seq: u64, ops: &[TOp]) -> Vec<TOp> {
        apply(&mut self.shadow, ops);
        self.rev = seq;
        let mut r = ops.to_vec();
        if let Some((cid, inf)) = self.inflight.take() {
            let (inf2, r2) = transform_pair(&inf, &r, false);
            self.inflight = Some((cid, inf2));
            r = r2;
        }
        let (buf2, r2) = transform_pair(&self.buffer, &r, false);
        self.buffer = buf2;
        apply(&mut self.base, &r2);
        r2
    }

    /// Bestätigung der eigenen Gruppe `cid` mit den Operationen, wie der Server sie angewendet hat.
    pub fn ack(&mut self, seq: u64, cid: u64, ops: &[TOp]) -> Option<Outgoing> {
        apply(&mut self.shadow, ops);
        self.rev = seq;
        if self.inflight_cid() == Some(cid) {
            self.inflight = None;
        }
        self.send_buffer()
    }

    /// Server hat die Gruppe abgelehnt (z. B. nur Lesen): alles Unbestätigte verwerfen. Liefert die Operationen, die
    /// den sichtbaren Stand `now` auf den Stand des Servers bringen.
    pub fn reject(&mut self, now: &Doc) -> Vec<TOp> {
        self.inflight = None;
        self.buffer.clear();
        let r = diff(now, &self.shadow);
        self.base = self.shadow.clone();
        r
    }

    /// (Neu) verbunden: `server` ist der Stand des Servers bei Folgenummer `seq`. `applied`: die unterwegs befindliche
    /// Gruppe ist laut Server schon angewendet. Eigene unbestätigte Änderungen werden auf den Serverstand übertragen
    /// (`keep_local = false`: verworfen). Liefert die Operationen für den sichtbaren Stand `now` und ggf. die
    /// zu sendende Nachricht.
    pub fn reset(&mut self, server: Doc, seq: u64, now: &Doc, applied: bool, keep_local: bool) -> (Vec<TOp>, Option<Outgoing>) {
        let mut anc = std::mem::replace(&mut self.shadow, server);
        if applied {
            if let Some((_, inf)) = &self.inflight {
                apply(&mut anc, inf);
            }
        }
        self.inflight = None;
        self.buffer.clear();
        self.rev = seq;
        let (l, r) = if keep_local {
            let l = diff(&anc, now);
            let r = diff(&anc, &self.shadow);
            transform_pair(&l, &r, false)
        } else {
            (Vec::new(), diff(now, &self.shadow))
        };
        let mut b = now.clone();
        apply(&mut b, &r);
        self.base = b;
        self.buffer = l;
        let out = self.send_buffer();
        (r, out)
    }
}

// ---------------------------------------------------------------- Server

/// So viele angewendete Gruppen behält der Server zum Transformieren.
pub const MAX_LOG: usize = 2000;

/// Fehler beim Annehmen einer Gruppe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// Stand des Absenders zu alt oder unbekannt: neu verbinden.
    Resync,
}

/// Stand eines Textdokuments am Server mit den zuletzt angewendeten Gruppen.
pub struct Server {
    pub doc: Doc,
    pub seq: u64,
    log: VecDeque<(u64, Vec<TOp>, String)>,
}

impl Server {
    pub fn new(doc: Doc) -> Server {
        Server { doc, seq: 0, log: VecDeque::new() }
    }

    /// Nimmt eine Gruppe an (Stand `base` des Absenders, Kennung `cid` zum Wiedererkennen nach einer Trennung):
    /// transformiert, wendet an und liefert neue Folgenummer und die angewendeten Operationen.
    pub fn receive(&mut self, base: u64, cid: &str, ops: Vec<TOp>) -> Result<(u64, Vec<TOp>), Reject> {
        if base > self.seq {
            return Err(Reject::Resync);
        }
        let oldest = self.log.front().map(|(s, _, _)| *s).unwrap_or(self.seq + 1);
        if base + 1 < oldest {
            return Err(Reject::Resync);
        }
        let mut a = ops;
        for (s, b, _) in &self.log {
            if *s > base {
                a = transform(&a, b, false);
            }
        }
        apply(&mut self.doc, &a);
        self.seq += 1;
        self.log.push_back((self.seq, a.clone(), cid.to_string()));
        while self.log.len() > MAX_LOG {
            self.log.pop_front();
        }
        Ok((self.seq, a))
    }

    /// Kennungen der zuletzt angewendeten Gruppen (für das Hello: so erkennt ein Client nach einer Trennung, ob
    /// seine letzte Gruppe angekommen ist).
    pub fn recent_cids(&self, n: usize) -> Vec<String> {
        self.log.iter().rev().take(n).map(|(_, _, c)| c.clone()).filter(|c| !c.is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            if n == 0 {
                0
            } else {
                (self.next() % n as u64) as usize
            }
        }
    }

    fn doc_mit(texte: &[&str]) -> Doc {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(texte.iter().map(|t| Para::with_text("Standard", t)).collect()));
        d
    }

    fn texte(d: &Doc) -> Vec<String> {
        d.body().blocks.iter().map(|b| b.as_para().map(|p| p.text()).unwrap_or_else(|| "<T>".into())).collect()
    }

    fn fett() -> Attr {
        let mut a = Attr::default();
        a.p.bold = Some(true);
        a
    }

    #[test]
    fn diff_und_anwenden_ergeben_neuen_stand() {
        let a = doc_mit(&["Hallo Welt", "Zweiter Absatz", "Dritter"]);
        let mut b = a.clone();
        b.story_mut(BODY).para_mut(0).unwrap().insert(5, " schöne", &Attr::default());
        let tail = b.story_mut(BODY).para_mut(1).unwrap().split_off(7);
        b.story_mut(BODY).blocks.insert(2, Block::para(tail));
        b.story_mut(BODY).para_mut(3).unwrap().restyle(0, 3, &mut |a| a.p.bold = Some(true));
        b.story_mut(BODY).para_mut(3).unwrap().style = "Überschrift 1".into();
        b.styles.para.clear();
        let id = b.new_story("Standard");
        b.frames.insert(7, Frame::default());
        let ops = diff(&a, &b);
        assert!(ops.iter().any(|o| matches!(o, TOp::Text { .. })));
        assert!(ops.iter().any(|o| matches!(o, TOp::Blocks { .. })));
        assert!(ops.iter().any(|o| matches!(o, TOp::Story { s, .. } if *s == id)));
        let mut c = a.clone();
        apply(&mut c, &ops);
        assert_eq!(c.to_json(), b.to_json());
        // als JSON übertragen
        let back = ops_from_json(&ops_to_json(&ops)).unwrap();
        assert_eq!(back, ops);
        assert!(diff(&b, &b.clone()).is_empty());
    }

    #[test]
    fn gleichzeitiges_tippen_im_selben_absatz() {
        let s = doc_mit(&["abcdef"]);
        let mut x = s.clone();
        x.story_mut(BODY).para_mut(0).unwrap().insert(2, "XX", &Attr::default());
        let mut y = s.clone();
        y.story_mut(BODY).para_mut(0).unwrap().delete(1, 4);
        let (a, b) = (diff(&s, &x), diff(&s, &y));
        let (a2, b2) = transform_pair(&a, &b, true);
        let mut l = x.clone();
        apply(&mut l, &b2);
        let mut r = y.clone();
        apply(&mut r, &a2);
        assert_eq!(texte(&l), texte(&r));
        assert_eq!(texte(&l), vec!["aXXef".to_string()]);
    }

    #[test]
    fn einfuegen_an_gleicher_stelle_frueheres_links() {
        let s = doc_mit(&["ab"]);
        let mut x = s.clone();
        x.story_mut(BODY).para_mut(0).unwrap().insert(1, "1", &Attr::default());
        let mut y = s.clone();
        y.story_mut(BODY).para_mut(0).unwrap().insert(1, "2", &Attr::default());
        let (a, b) = (diff(&s, &x), diff(&s, &y));
        let (a2, b2) = transform_pair(&a, &b, true);
        let mut l = x.clone();
        apply(&mut l, &b2);
        let mut r = y.clone();
        apply(&mut r, &a2);
        assert_eq!(texte(&l), vec!["a12b".to_string()]);
        assert_eq!(texte(&r), texte(&l));
    }

    #[test]
    fn schreibmarke_bleibt_beim_fremden_tippen() {
        let s = doc_mit(&["Hallo", "Welt"]);
        let mut y = s.clone();
        y.story_mut(BODY).para_mut(1).unwrap().insert(0, ">> ", &Attr::default());
        y.story_mut(BODY).blocks.insert(0, Block::para(Para::with_text("Standard", "Neu")));
        let ops = diff(&s, &y);
        let p = map_pos(&ops, Pos::body(1, 2), false);
        assert_eq!(p, Pos::body(2, 5));
        // Absatz gelöscht: Schreibmarke an die Löschstelle
        let mut z = s.clone();
        z.story_mut(BODY).blocks.remove(0);
        let ops = diff(&s, &z);
        assert_eq!(map_pos(&ops, Pos::body(0, 3), false), Pos::body(0, 0));
    }

    #[test]
    fn kaputte_operationen_paniken_nicht() {
        let mut d = doc_mit(&["abc"]);
        let ops = vec![
            TOp::Text { s: BODY, b: 9, t: vec![Seg::D(100)] },
            TOp::Text { s: BODY, b: 0, t: vec![Seg::R(100), Seg::D(100), Seg::I(vec![Run::plain("x")])] },
            TOp::Blocks { s: BODY, t: vec![Seg::D(100)] },
            TOp::Blocks { s: 77, t: vec![Seg::I(vec![Block::para(Para::default())])] },
            TOp::Block { s: BODY, b: 50, v: Block::para(Para::default()) },
            TOp::Story { s: BODY, v: None },
            TOp::Part { k: "styles".into(), v: Value::from(3) },
            TOp::Part { k: "frame:x".into(), v: Value::Null },
            TOp::Part { k: "next_id".into(), v: Value::from(u64::MAX) },
            TOp::Part { k: "unbekannt".into(), v: Value::Null },
        ];
        apply(&mut d, &ops);
        assert!(fix(&mut d));
        assert!(!d.body().blocks.is_empty());
        let _ = transform_pair(&ops, &ops, true);
        let _ = map_pos(&ops, Pos::body(5, 5), true);
        assert!(ops_from_json(&serde_json::json!([{"o": "text"}])).is_none());
        assert!(ops_from_json(&serde_json::json!("x")).is_none());
    }

    #[test]
    fn alle_dokumentteile_werden_abgeglichen() {
        // Neues Feld in Doc → hier oder in PARTS aufnehmen, sonst wird es live nicht übertragen
        let v = Doc::default().to_json();
        let known = ["v", "stories", "frames", "notes", "next_id"];
        for k in v.as_object().unwrap().keys() {
            assert!(known.contains(&k.as_str()) || PARTS.contains(&k.as_str()), "Feld {k} fehlt im Abgleich");
        }
    }

    #[test]
    fn rueckgaengig_stand_wird_nachgefuehrt() {
        let s = doc_mit(&["eins", "zwei"]);
        let mut cur = s.clone();
        cur.story_mut(BODY).para_mut(0).unwrap().insert(4, "!", &Attr::default());
        // fremd: Absatz vorne eingefügt
        let mut f = cur.clone();
        f.story_mut(BODY).blocks.insert(0, Block::para(Para::with_text("Standard", "fremd")));
        let r = diff(&cur, &f);
        let snap = rebase(&s, &cur, &r);
        assert_eq!(texte(&snap), vec!["fremd", "eins", "zwei"]);
    }

    /// Zufällige Änderung am Dokument.
    fn zufall(d: &mut Doc, rng: &mut Rng) {
        let n = d.body().blocks.len();
        let b = rng.below(n);
        let is_para = d.body().para(b).is_some();
        match rng.below(10) {
            0..=3 if is_para => {
                let p = d.story_mut(BODY).para_mut(b).unwrap();
                let o = rng.below(p.len() + 1);
                let s = ["a", "bb", "ccc", "ä", "\u{2028}"][rng.below(5)];
                let a = if rng.below(3) == 0 { fett() } else { Attr::default() };
                p.insert(o, s, &a);
            }
            4 | 5 if is_para => {
                let p = d.story_mut(BODY).para_mut(b).unwrap();
                let a = rng.below(p.len() + 1);
                let e = (a + rng.below(4)).min(p.len());
                p.delete(a, e);
            }
            6 if is_para => {
                let p = d.story_mut(BODY).para_mut(b).unwrap();
                let o = rng.below(p.len() + 1);
                let tail = p.split_off(o);
                d.story_mut(BODY).blocks.insert(b + 1, Block::para(tail));
            }
            7 if b + 1 < n && is_para && d.body().para(b + 1).is_some() => {
                let next = d.body().para(b + 1).unwrap().clone();
                d.story_mut(BODY).para_mut(b).unwrap().append(&next);
                d.story_mut(BODY).blocks.remove(b + 1);
            }
            8 if is_para => {
                let p = d.story_mut(BODY).para_mut(b).unwrap();
                let a = rng.below(p.len() + 1);
                let e = (a + 1 + rng.below(3)).min(p.len());
                p.restyle(a, e, &mut |x| x.p.italic = Some(true));
                if rng.below(2) == 0 {
                    p.style = ["Standard", "Überschrift 1", "Textkörper"][rng.below(3)].into();
                }
            }
            9 => {
                if rng.below(5) == 0 {
                    // Tabelle mit eigener Zell-Story und ein Rahmen (Kennungen aus dem eigenen Block)
                    let st = d.new_story("Standard");
                    let mut t = Table::default();
                    t.cols = vec![50.0];
                    t.rows = vec![Row { cells: vec![Cell { story: st, ..Cell::default() }], ..Row::default() }];
                    d.story_mut(BODY).blocks.insert(b, Block::table(t));
                    let id = d.id();
                    d.frames.insert(id, Frame::default());
                } else if rng.below(4) == 0 {
                    d.set.web_doc = !d.set.web_doc;
                } else if n > 1 && rng.below(2) == 0 {
                    d.story_mut(BODY).blocks.remove(b);
                } else {
                    d.story_mut(BODY).blocks.insert(b, Block::para(Para::with_text("Standard", "neu")));
                }
            }
            _ => {}
        }
        d.story_mut(BODY).fix();
    }

    struct Sim {
        server: Server,
        clients: Vec<(Client, Doc, VecDeque<Outgoing>, VecDeque<(u64, usize, u64, Vec<TOp>)>)>,
    }

    impl Sim {
        fn new(start: &Doc, n: usize) -> Sim {
            Sim { server: Server::new(start.clone()), clients: (0..n).map(|_| (Client::new(start.clone()), start.clone(), VecDeque::new(), VecDeque::new())).collect() }
        }
        fn sync_local(&mut self, i: usize) {
            let (c, d, up, _) = &mut self.clients[i];
            if let Some(m) = c.local(d) {
                up.push_back(m);
            }
        }
        fn to_server(&mut self, i: usize) {
            let Some(m) = self.clients[i].2.pop_front() else { return };
            let (seq, ops) = self.server.receive(m.base, &format!("{i}-{}", m.cid), m.ops).unwrap();
            for c in &mut self.clients {
                c.3.push_back((seq, i, m.cid, ops.clone()));
            }
        }
        fn to_client(&mut self, i: usize) {
            self.sync_local(i);
            let Some((seq, from, cid, ops)) = self.clients[i].3.pop_front() else { return };
            let (c, d, up, _) = &mut self.clients[i];
            if from == i {
                if let Some(m) = c.ack(seq, cid, &ops) {
                    up.push_back(m);
                }
            } else {
                let r = c.remote(seq, &ops);
                apply(d, &r);
            }
        }
        fn drain(&mut self) {
            for _ in 0..10_000 {
                let mut busy = false;
                for i in 0..self.clients.len() {
                    self.sync_local(i);
                    if !self.clients[i].2.is_empty() || !self.clients[i].3.is_empty() {
                        busy = true;
                    }
                    self.to_server(i);
                    self.to_client(i);
                }
                if !busy {
                    return;
                }
            }
            panic!("kein Ende");
        }
    }

    #[test]
    fn zufaellige_gleichzeitige_aenderungen_konvergieren() {
        for seed in 1..=60u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let start = doc_mit(&["Erster Absatz", "Zweiter", "", "Vierter Absatz mit Text"]);
            let mut sim = Sim::new(&start, 3);
            for (k, c) in sim.clients.iter_mut().enumerate() {
                c.1.next_id = 1000 * (k as u32 + 1);
            }
            for _ in 0..120 {
                let i = rng.below(3);
                match rng.below(4) {
                    0 | 1 => {
                        zufall(&mut sim.clients[i].1, &mut rng);
                        if rng.below(2) == 0 {
                            sim.sync_local(i);
                        }
                    }
                    2 => sim.to_server(i),
                    _ => sim.to_client(i),
                }
            }
            sim.drain();
            let want = sim.server.doc.to_json();
            for (k, c) in sim.clients.iter().enumerate() {
                assert_eq!(c.1.to_json(), want, "Seed {seed}, Client {k}: {:?} / {:?}", texte(&c.1), texte(&sim.server.doc));
            }
        }
    }

    #[test]
    fn wiederverbinden_uebertraegt_eigene_aenderungen() {
        let start = doc_mit(&["Hallo Welt"]);
        let mut srv = Server::new(start.clone());
        let mut a = Client::new(start.clone());
        let mut da = start.clone();
        // a tippt, Nachricht geht verloren (Trennung)
        da.story_mut(BODY).para_mut(0).unwrap().insert(5, " liebe", &Attr::default());
        let lost = a.local(&da).unwrap();
        // b ändert inzwischen am Server
        let mut db = start.clone();
        db.story_mut(BODY).para_mut(0).unwrap().insert(10, "!", &Attr::default());
        srv.receive(0, "b-1", diff(&start, &db)).unwrap();
        // neu verbunden: Hello mit Serverstand, a's Gruppe ist nicht angekommen
        let applied = srv.recent_cids(50).contains(&format!("a-{}", lost.cid));
        assert!(!applied);
        let (r, out) = a.reset(srv.doc.clone(), srv.seq, &da, applied, true);
        apply(&mut da, &r);
        let out = out.unwrap();
        srv.receive(out.base, "a-2", out.ops).unwrap();
        assert_eq!(texte(&srv.doc), vec!["Hallo liebe Welt!".to_string()]);
        assert_eq!(texte(&da), texte(&srv.doc));
        // zu alter Stand → neu verbinden
        let mut s2 = Server::new(start.clone());
        assert_eq!(s2.receive(5, "", Vec::new()), Err(Reject::Resync));
    }

    #[test]
    fn nur_lesen_verwirft_eigene_aenderungen() {
        let start = doc_mit(&["Text"]);
        let mut c = Client::new(start.clone());
        let mut d = start.clone();
        d.story_mut(BODY).para_mut(0).unwrap().insert(0, "x", &Attr::default());
        c.local(&d);
        let r = c.reject(&d);
        apply(&mut d, &r);
        assert_eq!(texte(&d), vec!["Text".to_string()]);
        assert!(!c.has_pending());
    }
}
