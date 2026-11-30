//! Rechts-nach-links-Text: vereinfachter Unicode-Bidi-Algorithmus (UAX #9) und einfache arabische Formenwahl.
//!
//! * [`class`] ordnet jedem Zeichen seine Bidi-Klasse zu (Tabelle selbst aus den Unicode-Bereichen erstellt; nicht
//!   aufgeführte Buchstaben gelten als links nach rechts, Satzzeichen und Symbole als neutral).
//! * [`levels`] bestimmt die Einbettungsebenen eines Absatzes: Stark-/Schwach-Typen (W1–W7), explizite Einbettungen
//!   und Überschreibungen (LRE, RLE, LRO, RLO, PDF), Isolate (LRI, RLI, FSI, PDI), Klammerpaare (N0), Neutrale
//!   (N1/N2) und implizite Ebenen (I1/I2).
//! * [`line_levels`] setzt Leerraum am Zeilenende und Trenner auf die Absatzebene zurück (L1), [`visual`] liefert die
//!   Anzeigereihenfolge (L2), [`mirror`] die gespiegelten Klammern (L4).
//! * [`shape_arabic`] wählt für arabische Buchstaben Anfangs-, Mittel-, End- oder Einzelform (Präsentationsformen
//!   U+FB50–U+FEFF), samt Lam-Alif-Ligaturen.
//!
//! Alles arbeitet mit beliebigen Eingaben (auch kaputten Steuerzeichenfolgen) und stürzt nicht ab.

/// Bidi-Klasse eines Zeichens (UAX #9, Tabelle 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    NSM,
    BN,
    B,
    S,
    WS,
    ON,
    LRE,
    LRO,
    RLE,
    RLO,
    PDF,
    LRI,
    RLI,
    FSI,
    PDI,
}

use Class::*;

/// Höchste Einbettungsebene (UAX #9: 125).
const MAX_DEPTH: u8 = 125;

/// Bidi-Klasse eines Zeichens.
pub fn class(c: char) -> Class {
    let u = c as u32;
    match u {
        // Steuerzeichen und Leerraum
        0x09 | 0x0B | 0x1F => S,
        0x0A | 0x0D | 0x1C..=0x1E | 0x85 | 0x2029 => B,
        0x0C | 0x20 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x205F | 0x3000 => WS,
        0x00..=0x08 | 0x0E..=0x1B | 0x7F..=0x84 | 0x86..=0x9F | 0xAD | 0x180E | 0x200B..=0x200D | 0x2060..=0x2064 | 0x206A..=0x206F | 0xFEFF => BN,
        // Richtungsmarken und Einbettungen
        0x200E => L,
        0x200F => R,
        0x061C => AL,
        0x202A => LRE,
        0x202B => RLE,
        0x202C => PDF,
        0x202D => LRO,
        0x202E => RLO,
        0x2066 => LRI,
        0x2067 => RLI,
        0x2068 => FSI,
        0x2069 => PDI,
        // Ziffern
        0x30..=0x39 | 0xB2 | 0xB3 | 0xB9 | 0x06F0..=0x06F9 | 0x2070 | 0x2074..=0x2079 | 0x2080..=0x2089 | 0x2488..=0x249B | 0xFF10..=0xFF19 => EN,
        0x0600..=0x0605 | 0x0660..=0x0669 | 0x066B | 0x066C | 0x06DD | 0x08E2 | 0x10E60..=0x10E7E => AN,
        // Trenner und Endungen von Zahlen
        0x2B | 0x2D | 0x207A | 0x207B | 0x208A | 0x208B | 0x2212 | 0xFB29 | 0xFE62 | 0xFE63 | 0xFF0B | 0xFF0D => ES,
        0x23..=0x25 | 0xA2..=0xA5 | 0xB0 | 0xB1 | 0x0609 | 0x060A | 0x066A | 0x09F2 | 0x09F3 | 0x0E3F | 0x2030..=0x2034 | 0x20A0..=0x20CF | 0x212E | 0x2213 | 0xFE5F | 0xFE69 | 0xFE6A | 0xFF03..=0xFF05 | 0xFFE0 | 0xFFE1 | 0xFFE5 | 0xFFE6 => ET,
        0x2C | 0x2E | 0x2F | 0x3A | 0xA0 | 0x060C | 0x202F | 0x2044 | 0xFE50 | 0xFE52 | 0xFE55 | 0xFF0C | 0xFF0E | 0xFF0F | 0xFF1A => CS,
        // Kombinierende Zeichen
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1 | 0x05C2 | 0x05C4 | 0x05C5 | 0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED | 0x0711 | 0x0730..=0x074A | 0x07A6..=0x07B0 | 0x07EB..=0x07F3 | 0x0816..=0x0819 | 0x081B..=0x0823 | 0x0825..=0x0827 | 0x0829..=0x082D | 0x0859..=0x085B | 0x08D3..=0x08E1 | 0x08E3..=0x0902 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20F0 | 0xFB1E | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F => NSM,
        // Rechts-nach-links-Schriften
        0x0590..=0x05FF | 0x07C0..=0x085F | 0xFB1D..=0xFB4F | 0x10800..=0x10CFF | 0x10D40..=0x10EBF | 0x10F00..=0x10F2F | 0x1E800..=0x1EC6F => R,
        0x0606..=0x06FF | 0x0700..=0x07BF | 0x0860..=0x08FF | 0xFB50..=0xFD3D | 0xFD40..=0xFDFF | 0xFE70..=0xFEFE | 0x10D00..=0x10D3F | 0x10F30..=0x10F6F | 0x1EC70..=0x1EEFF => AL,
        _ => {
            if c.is_alphabetic() || c.is_numeric() {
                L
            } else if c.is_whitespace() {
                WS
            } else if c.is_control() {
                BN
            } else {
                ON
            }
        }
    }
}

/// Klammerpaar eines Zeichens (BD14/BD15): positive Kennung = öffnend, negative = schließend, 0 = keine Klammer.
pub fn bracket(c: char) -> i32 {
    const PAIRS: [(char, char); 13] = [('(', ')'), ('[', ']'), ('{', '}'), ('\u{F3A}', '\u{F3B}'), ('\u{F3C}', '\u{F3D}'), ('\u{169B}', '\u{169C}'), ('\u{2045}', '\u{2046}'), ('\u{207D}', '\u{207E}'), ('\u{208D}', '\u{208E}'), ('\u{2329}', '\u{232A}'), ('\u{3008}', '\u{3009}'), ('\u{300A}', '\u{300B}'), ('\u{FF08}', '\u{FF09}')];
    for (i, (a, b)) in PAIRS.iter().enumerate() {
        if c == *a {
            return i as i32 + 1;
        }
        if c == *b {
            return -(i as i32 + 1);
        }
    }
    0
}

/// Gespiegeltes Zeichen für die Anzeige in Rechts-nach-links-Läufen (L4), sonst das Zeichen selbst.
pub fn mirror(c: char) -> char {
    const PAIRS: [(char, char); 24] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('<', '>'),
        ('«', '»'),
        ('‹', '›'),
        ('\u{2045}', '\u{2046}'),
        ('\u{207D}', '\u{207E}'),
        ('\u{208D}', '\u{208E}'),
        ('\u{2264}', '\u{2265}'),
        ('\u{2266}', '\u{2267}'),
        ('\u{226A}', '\u{226B}'),
        ('\u{2282}', '\u{2283}'),
        ('\u{2286}', '\u{2287}'),
        ('\u{2329}', '\u{232A}'),
        ('\u{27E6}', '\u{27E7}'),
        ('\u{27E8}', '\u{27E9}'),
        ('\u{2983}', '\u{2984}'),
        ('\u{3008}', '\u{3009}'),
        ('\u{300A}', '\u{300B}'),
        ('\u{300C}', '\u{300D}'),
        ('\u{3010}', '\u{3011}'),
        ('\u{FF08}', '\u{FF09}'),
        ('\u{FF3B}', '\u{FF3D}'),
    ];
    for (a, b) in PAIRS {
        if c == a {
            return b;
        }
        if c == b {
            return a;
        }
    }
    c
}

/// Enthält der Text Zeichen, die eine Umordnung nötig machen (rechts nach links, arabische Ziffern, Einbettungen)?
pub fn needs_bidi(cls: &[Class]) -> bool {
    cls.iter().any(|c| matches!(c, R | AL | AN | RLE | RLO | RLI | FSI))
}

/// Grundrichtung nach P2/P3: erstes starkes Zeichen (Isolate übersprungen); `None`, wenn es keines gibt.
pub fn first_strong(cls: &[Class]) -> Option<bool> {
    let pdi = match_isolates(cls);
    first_strong_in(cls, 0, cls.len(), &pdi)
}

/// Passende PDI zu jedem Isolat-Anfang (BD9).
fn match_isolates(cls: &[Class]) -> Vec<Option<usize>> {
    let mut out = vec![None; cls.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (i, c) in cls.iter().enumerate() {
        match c {
            LRI | RLI | FSI => stack.push(i),
            PDI => {
                if let Some(j) = stack.pop() {
                    out[j] = Some(i);
                }
            }
            B => stack.clear(),
            _ => {}
        }
    }
    out
}

fn first_strong_in(cls: &[Class], from: usize, to: usize, pdi: &[Option<usize>]) -> Option<bool> {
    let mut i = from;
    let to = to.min(cls.len());
    while i < to {
        match cls[i] {
            L => return Some(false),
            R | AL => return Some(true),
            LRI | RLI | FSI => match pdi.get(i).copied().flatten() {
                Some(p) => {
                    i = p + 1;
                    continue;
                }
                None => return None,
            },
            B => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Eintrag des Richtungsstapels (X1–X8).
#[derive(Clone, Copy)]
struct Entry {
    level: u8,
    over: Option<Class>,
    isolate: bool,
}

fn next_odd(l: u8) -> u8 {
    if l % 2 == 0 {
        l + 1
    } else {
        l + 2
    }
}

fn next_even(l: u8) -> u8 {
    if l % 2 == 0 {
        l + 2
    } else {
        l + 1
    }
}

fn dir_of(level: u8) -> Class {
    if level % 2 == 0 {
        L
    } else {
        R
    }
}

/// Neutral oder Isolat-Steuerzeichen (für N1/N2).
fn is_ni(c: Class) -> bool {
    matches!(c, B | S | WS | ON | LRI | RLI | FSI | PDI)
}

/// Starke Richtung für N0–N2: EN und AN zählen als R.
fn strong(c: Class) -> Option<Class> {
    match c {
        L => Some(L),
        R | AL | EN | AN => Some(R),
        _ => None,
    }
}

/// Einbettungsebenen eines Absatzes mit Grundebene `base` (0 = links nach rechts, 1 = rechts nach links).
/// `brackets` gibt je Zeichen die Klammerkennung ([`bracket`]); darf leer sein (dann ohne Klammerpaare).
pub fn levels(cls: &[Class], brackets: &[i32], base: u8) -> Vec<u8> {
    let n = cls.len();
    let base = base.min(1);
    let mut lv = vec![base; n];
    if n == 0 {
        return lv;
    }
    let mut t = cls.to_vec();
    let pdi = match_isolates(cls);
    let mut pdi_matched = vec![false; n];
    for p in pdi.iter().flatten() {
        pdi_matched[*p] = true;
    }
    // X1–X8: explizite Ebenen
    let mut stack: Vec<Entry> = vec![Entry { level: base, over: None, isolate: false }];
    let (mut over_iso, mut over_emb, mut valid_iso) = (0usize, 0usize, 0usize);
    for i in 0..n {
        let top = *stack.last().unwrap_or(&Entry { level: base, over: None, isolate: false });
        match cls[i] {
            RLE | LRE | RLO | LRO => {
                lv[i] = top.level;
                let nl = if matches!(cls[i], RLE | RLO) { next_odd(top.level) } else { next_even(top.level) };
                if nl <= MAX_DEPTH && over_iso == 0 && over_emb == 0 {
                    let over = match cls[i] {
                        RLO => Some(R),
                        LRO => Some(L),
                        _ => None,
                    };
                    stack.push(Entry { level: nl, over, isolate: false });
                } else if over_iso == 0 {
                    over_emb += 1;
                }
            }
            RLI | LRI | FSI => {
                lv[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
                let rtl = match cls[i] {
                    RLI => true,
                    LRI => false,
                    _ => first_strong_in(cls, i + 1, pdi[i].unwrap_or(n), &pdi).unwrap_or(false),
                };
                let nl = if rtl { next_odd(top.level) } else { next_even(top.level) };
                if nl <= MAX_DEPTH && over_iso == 0 && over_emb == 0 {
                    valid_iso += 1;
                    stack.push(Entry { level: nl, over: None, isolate: true });
                } else {
                    over_iso += 1;
                }
            }
            PDI => {
                if over_iso > 0 {
                    over_iso -= 1;
                } else if valid_iso > 0 {
                    over_emb = 0;
                    while stack.len() > 1 {
                        let e = stack.pop();
                        if e.is_some_and(|e| e.isolate) {
                            break;
                        }
                    }
                    valid_iso -= 1;
                }
                let top = *stack.last().unwrap_or(&Entry { level: base, over: None, isolate: false });
                lv[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
            }
            PDF => {
                lv[i] = top.level;
                if over_iso > 0 {
                } else if over_emb > 0 {
                    over_emb -= 1;
                } else if !top.isolate && stack.len() >= 2 {
                    stack.pop();
                }
            }
            B => {
                lv[i] = base;
                stack.truncate(1);
                (over_iso, over_emb, valid_iso) = (0, 0, 0);
            }
            BN => lv[i] = top.level,
            _ => {
                lv[i] = top.level;
                if let Some(o) = top.over {
                    t[i] = o;
                }
            }
        }
    }
    // X9: Einbettungs-Steuerzeichen und BN fallen weg
    let removed: Vec<bool> = cls.iter().map(|c| matches!(c, RLE | LRE | RLO | LRO | PDF | BN)).collect();
    let idx: Vec<usize> = (0..n).filter(|&i| !removed[i]).collect();
    // X10: Ebenenläufe → isolierende Laufsequenzen
    let mut runs: Vec<(usize, usize)> = Vec::new(); // Bereiche in `idx`
    let mut k = 0;
    while k < idx.len() {
        let l0 = lv[idx[k]];
        let mut e = k + 1;
        while e < idx.len() && lv[idx[e]] == l0 {
            e += 1;
        }
        runs.push((k, e));
        k = e;
    }
    let run_of_start: std::collections::HashMap<usize, usize> = runs.iter().enumerate().map(|(ri, r)| (idx[r.0], ri)).collect();
    let mut used = vec![false; runs.len()];
    for ri in 0..runs.len() {
        if used[ri] {
            continue;
        }
        let first = idx[runs[ri].0];
        if cls[first] == PDI && pdi_matched[first] {
            // Fortsetzung einer Sequenz; wird dort mitbehandelt (falls deren Anfang fehlt: allein)
            let starts_seq = !pdi.iter().enumerate().any(|(j, p)| *p == Some(first) && !removed[j]);
            if !starts_seq {
                continue;
            }
        }
        let mut seq: Vec<usize> = Vec::new();
        let mut cur = ri;
        let mut guard = 0;
        loop {
            guard += 1;
            used[cur] = true;
            seq.extend(idx[runs[cur].0..runs[cur].1].iter().copied());
            let last = *seq.last().unwrap_or(&0);
            if guard > runs.len() + 1 || !matches!(cls[last], LRI | RLI | FSI) {
                break;
            }
            match pdi[last].and_then(|p| run_of_start.get(&p).copied()) {
                Some(nr) if !used[nr] => cur = nr,
                _ => break,
            }
        }
        resolve_seq(&seq, cls, &mut t, &lv, brackets, base, &removed, &pdi);
    }
    // I1/I2
    for &i in &idx {
        let l = lv[i];
        let add = if l % 2 == 0 {
            match t[i] {
                R => 1,
                AN | EN => 2,
                _ => 0,
            }
        } else {
            match t[i] {
                L | EN | AN => 1,
                _ => 0,
            }
        };
        lv[i] = l.saturating_add(add).min(MAX_DEPTH + 1);
    }
    // weggefallene Zeichen: Ebene des vorigen Zeichens
    let mut prev = base;
    for i in 0..n {
        if removed[i] {
            lv[i] = prev;
        } else {
            prev = lv[i];
        }
    }
    lv
}

/// W1–W7, N0–N2 auf einer isolierenden Laufsequenz.
#[allow(clippy::too_many_arguments)]
fn resolve_seq(seq: &[usize], cls: &[Class], t: &mut [Class], lv: &[u8], brackets: &[i32], base: u8, removed: &[bool], pdi: &[Option<usize>]) {
    if seq.is_empty() {
        return;
    }
    let n = cls.len();
    let level = lv[seq[0]];
    // sos/eos: höhere der angrenzenden Ebenen
    let first = seq[0];
    let before = (0..first).rev().find(|&j| !removed[j]).map(|j| lv[j]).unwrap_or(base);
    let last = *seq.last().unwrap_or(&first);
    let after = if matches!(cls[last], LRI | RLI | FSI) && pdi.get(last).copied().flatten().is_none() { base } else if matches!(cls[last], LRI | RLI | FSI) { base } else { (last + 1..n).find(|&j| !removed[j]).map(|j| lv[j]).unwrap_or(base) };
    let sos = dir_of(level.max(before));
    let eos = dir_of(level.max(after));
    let m = seq.len();
    // W1: NSM übernimmt den Typ des Vorgängers
    for k in 0..m {
        if t[seq[k]] == NSM {
            t[seq[k]] = if k == 0 {
                sos
            } else {
                match t[seq[k - 1]] {
                    LRI | RLI | FSI | PDI => ON,
                    x => x,
                }
            };
        }
    }
    // W2: EN nach AL → AN
    let mut last_strong = sos;
    for k in 0..m {
        match t[seq[k]] {
            L | R | AL => last_strong = t[seq[k]],
            EN if last_strong == AL => t[seq[k]] = AN,
            _ => {}
        }
    }
    // W3
    for &i in seq {
        if t[i] == AL {
            t[i] = R;
        }
    }
    // W4: einzelnes ES/CS zwischen Zahlen
    for k in 1..m.saturating_sub(1) {
        let (a, c, b) = (t[seq[k - 1]], t[seq[k]], t[seq[k + 1]]);
        if c == ES && a == EN && b == EN {
            t[seq[k]] = EN;
        } else if c == CS && a == EN && b == EN {
            t[seq[k]] = EN;
        } else if c == CS && a == AN && b == AN {
            t[seq[k]] = AN;
        }
    }
    // W5: ET neben EN → EN
    let mut k = 0;
    while k < m {
        if t[seq[k]] == ET {
            let s0 = k;
            while k < m && t[seq[k]] == ET {
                k += 1;
            }
            let near = (s0 > 0 && t[seq[s0 - 1]] == EN) || (k < m && t[seq[k]] == EN);
            if near {
                for j in s0..k {
                    t[seq[j]] = EN;
                }
            }
        } else {
            k += 1;
        }
    }
    // W6
    for &i in seq {
        if matches!(t[i], ES | ET | CS) {
            t[i] = ON;
        }
    }
    // W7: EN nach L → L
    let mut last_strong = sos;
    for &i in seq {
        match t[i] {
            L | R => last_strong = t[i],
            EN if last_strong == L => t[i] = L,
            _ => {}
        }
    }
    let e = dir_of(level);
    // N0: Klammerpaare
    if !brackets.is_empty() {
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        let mut st: Vec<(i32, usize)> = Vec::new();
        for k in 0..m {
            let i = seq[k];
            let bk = brackets.get(i).copied().unwrap_or(0);
            if bk == 0 || t[i] != ON {
                continue;
            }
            if bk > 0 {
                if st.len() >= 63 {
                    break;
                }
                st.push((bk, k));
            } else if let Some(p) = st.iter().rposition(|(id, _)| *id == -bk) {
                pairs.push((st[p].1, k));
                st.truncate(p);
            }
        }
        pairs.sort();
        for (a, b) in pairs {
            let mut found_e = false;
            let mut found_o = false;
            for k in a + 1..b {
                match strong(t[seq[k]]) {
                    Some(d) if d == e => found_e = true,
                    Some(_) => found_o = true,
                    None => {}
                }
            }
            let set = if found_e {
                Some(e)
            } else if found_o {
                let ctx = (0..a).rev().find_map(|k| strong(t[seq[k]])).unwrap_or(sos);
                Some(if ctx != e { ctx } else { e })
            } else {
                None
            };
            if let Some(d) = set {
                t[seq[a]] = d;
                t[seq[b]] = d;
                // folgende ursprüngliche NSM übernehmen die Richtung der Klammer
                for x in [a, b] {
                    let mut k = x + 1;
                    while k < m && cls[seq[k]] == NSM {
                        t[seq[k]] = d;
                        k += 1;
                    }
                }
            }
        }
    }
    // N1/N2: Neutrale
    let mut k = 0;
    while k < m {
        if is_ni(t[seq[k]]) {
            let s0 = k;
            while k < m && is_ni(t[seq[k]]) {
                k += 1;
            }
            let prev = if s0 == 0 { sos } else { strong(t[seq[s0 - 1]]).unwrap_or(e) };
            let next = if k >= m { eos } else { strong(t[seq[k]]).unwrap_or(e) };
            let d = if prev == next { prev } else { e };
            for j in s0..k {
                t[seq[j]] = d;
            }
        } else {
            k += 1;
        }
    }
}

/// Ebenen einer Zeile `start..end` (L1): Trenner (Tabulator) und Leerraum davor sowie Leerraum am Zeilenende
/// bekommen die Absatzebene.
pub fn line_levels(cls: &[Class], levels: &[u8], start: usize, end: usize, base: u8) -> Vec<u8> {
    let end = end.min(cls.len()).min(levels.len());
    let start = start.min(end);
    let mut v: Vec<u8> = levels[start..end].to_vec();
    let ws = |c: Class| matches!(c, WS | FSI | LRI | RLI | PDI | BN | LRE | RLE | LRO | RLO | PDF);
    let mut trailing = true;
    for k in (0..v.len()).rev() {
        let c = cls[start + k];
        if matches!(c, S | B) {
            v[k] = base;
            trailing = true;
        } else if ws(c) && trailing {
            v[k] = base;
        } else {
            trailing = false;
        }
    }
    v
}

/// Anzeigereihenfolge (L2): Indizes von links nach rechts.
pub fn visual(levels: &[u8]) -> Vec<usize> {
    let mut ord: Vec<usize> = (0..levels.len()).collect();
    let hi = levels.iter().copied().max().unwrap_or(0);
    let lo_odd = levels.iter().copied().filter(|l| l % 2 == 1).min();
    let Some(lo) = lo_odd else { return ord };
    let mut l = hi;
    while l >= lo {
        let mut i = 0;
        while i < ord.len() {
            if levels[ord[i]] >= l {
                let s0 = i;
                while i < ord.len() && levels[ord[i]] >= l {
                    i += 1;
                }
                ord[s0..i].reverse();
            } else {
                i += 1;
            }
        }
        if l == 0 {
            break;
        }
        l -= 1;
    }
    ord
}

/// Ebenen und Anzeigereihenfolge eines Textes in einem Schritt (für Tests und einfache Aufrufer).
pub fn reorder(text: &str, rtl: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let cls: Vec<Class> = chars.iter().map(|c| class(*c)).collect();
    let br: Vec<i32> = chars.iter().map(|c| bracket(*c)).collect();
    let base = u8::from(rtl);
    let lv = levels(&cls, &br, base);
    let lv = line_levels(&cls, &lv, 0, chars.len(), base);
    visual(&lv).into_iter().filter(|&i| !matches!(cls[i], RLE | LRE | RLO | LRO | PDF | LRI | RLI | FSI | PDI | BN)).map(|i| if lv[i] % 2 == 1 { mirror(chars[i]) } else { chars[i] }).collect()
}

// ------------------------------------------------------------------------------------------------ Arabische Formen

/// Verbindungsart eines arabischen Zeichens.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Join {
    /// Verbindet nicht.
    None,
    /// Nur nach rechts (zum vorigen Buchstaben).
    Right,
    /// Nach beiden Seiten.
    Dual,
    /// Verbindet beide Nachbarn, ändert sich selbst nicht (Tatweel, ZWJ).
    Causing,
    /// Durchsichtig (Vokalzeichen).
    Transparent,
}

/// Präsentationsformen: (Zeichen, Einzel-, End-, Anfangs-, Mittelform); 0 = gibt es nicht.
const FORMS: [(u32, u32, u32, u32, u32); 43] = [
    (0x0621, 0xFE80, 0, 0, 0),
    (0x0622, 0xFE81, 0xFE82, 0, 0),
    (0x0623, 0xFE83, 0xFE84, 0, 0),
    (0x0624, 0xFE85, 0xFE86, 0, 0),
    (0x0625, 0xFE87, 0xFE88, 0, 0),
    (0x0626, 0xFE89, 0xFE8A, 0xFE8B, 0xFE8C),
    (0x0627, 0xFE8D, 0xFE8E, 0, 0),
    (0x0628, 0xFE8F, 0xFE90, 0xFE91, 0xFE92),
    (0x0629, 0xFE93, 0xFE94, 0, 0),
    (0x062A, 0xFE95, 0xFE96, 0xFE97, 0xFE98),
    (0x062B, 0xFE99, 0xFE9A, 0xFE9B, 0xFE9C),
    (0x062C, 0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0),
    (0x062D, 0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4),
    (0x062E, 0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8),
    (0x062F, 0xFEA9, 0xFEAA, 0, 0),
    (0x0630, 0xFEAB, 0xFEAC, 0, 0),
    (0x0631, 0xFEAD, 0xFEAE, 0, 0),
    (0x0632, 0xFEAF, 0xFEB0, 0, 0),
    (0x0633, 0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4),
    (0x0634, 0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8),
    (0x0635, 0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC),
    (0x0636, 0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0),
    (0x0637, 0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4),
    (0x0638, 0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8),
    (0x0639, 0xFEC9, 0xFECA, 0xFECB, 0xFECC),
    (0x063A, 0xFECD, 0xFECE, 0xFECF, 0xFED0),
    (0x0641, 0xFED1, 0xFED2, 0xFED3, 0xFED4),
    (0x0642, 0xFED5, 0xFED6, 0xFED7, 0xFED8),
    (0x0643, 0xFED9, 0xFEDA, 0xFEDB, 0xFEDC),
    (0x0644, 0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0),
    (0x0645, 0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4),
    (0x0646, 0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8),
    (0x0647, 0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC),
    (0x0648, 0xFEED, 0xFEEE, 0, 0),
    (0x0649, 0xFEEF, 0xFEF0, 0, 0),
    (0x064A, 0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4),
    // Persische Buchstaben
    (0x067E, 0xFB56, 0xFB57, 0xFB58, 0xFB59),
    (0x0686, 0xFB7A, 0xFB7B, 0xFB7C, 0xFB7D),
    (0x0698, 0xFB8A, 0xFB8B, 0, 0),
    (0x06A9, 0xFB8E, 0xFB8F, 0xFB90, 0xFB91),
    (0x06AF, 0xFB92, 0xFB93, 0xFB94, 0xFB95),
    (0x06CC, 0xFBFC, 0xFBFD, 0xFBFE, 0xFBFF),
    (0x0640, 0x0640, 0x0640, 0x0640, 0x0640),
];

fn forms(c: char) -> Option<(u32, u32, u32, u32, u32)> {
    let u = c as u32;
    FORMS.iter().find(|f| f.0 == u).copied()
}

fn join_of(c: char) -> Join {
    let u = c as u32;
    if u == 0x0640 || u == 0x200D {
        return Join::Causing;
    }
    if matches!(u, 0x064B..=0x065F | 0x0670 | 0x0610..=0x061A | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED) {
        return Join::Transparent;
    }
    match forms(c) {
        Some((_, _, _, 0, _)) if u != 0x0621 => Join::Right,
        Some((0x0621, ..)) => Join::None,
        Some(_) => Join::Dual,
        None => Join::None,
    }
}

/// Lam-Alif-Ligatur (Einzel-, Endform) für das Alif nach einem Lam.
fn lam_alef(alef: char) -> Option<(u32, u32)> {
    match alef as u32 {
        0x0622 => Some((0xFEF5, 0xFEF6)),
        0x0623 => Some((0xFEF7, 0xFEF8)),
        0x0625 => Some((0xFEF9, 0xFEFA)),
        0x0627 => Some((0xFEFB, 0xFEFC)),
        _ => None,
    }
}

/// Wählt die Präsentationsformen arabischer Buchstaben. Ergebnis je Eingabezeichen: das darzustellende Zeichen und
/// ob es in einer Ligatur mit dem vorigen aufgeht (dann leer darstellen). Andere Zeichen bleiben unverändert.
pub fn shape_arabic(chars: &[char]) -> Vec<(char, bool)> {
    let n = chars.len();
    let mut out: Vec<(char, bool)> = chars.iter().map(|c| (*c, false)).collect();
    let joins: Vec<Join> = chars.iter().map(|c| join_of(*c)).collect();
    // Nachbarn ohne durchsichtige Zeichen
    let prev_of = |i: usize| (0..i).rev().find(|&j| joins[j] != Join::Transparent);
    let next_of = |i: usize| (i + 1..n).find(|&j| joins[j] != Join::Transparent);
    let mut i = 0;
    while i < n {
        let jt = joins[i];
        if !matches!(jt, Join::Right | Join::Dual) {
            i += 1;
            continue;
        }
        let Some(f) = forms(chars[i]) else {
            i += 1;
            continue;
        };
        let to_prev = prev_of(i).is_some_and(|p| matches!(joins[p], Join::Dual | Join::Causing));
        let nx = next_of(i);
        let to_next = jt == Join::Dual && nx.is_some_and(|q| matches!(joins[q], Join::Right | Join::Dual | Join::Causing));
        // Lam + Alif → Ligatur
        if chars[i] as u32 == 0x0644 {
            if let Some(q) = nx {
                if let Some((iso, fin)) = lam_alef(chars[q]) {
                    let code = if to_prev { fin } else { iso };
                    if let Some(c) = char::from_u32(code) {
                        out[i] = (c, false);
                        out[q] = (chars[q], true);
                        i = q + 1;
                        continue;
                    }
                }
            }
        }
        let code = match (to_prev, to_next) {
            (false, false) => f.1,
            (true, false) => f.2,
            (false, true) => f.3,
            (true, true) => f.4,
        };
        if code != 0 {
            if let Some(c) = char::from_u32(code) {
                out[i] = (c, false);
            }
        }
        i += 1;
    }
    out
}

/// Ist das Zeichen ein arabischer Buchstabe mit Präsentationsformen?
pub fn is_arabic_letter(c: char) -> bool {
    forms(c).is_some() && c as u32 != 0x0640
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALEF: char = '\u{05D0}';
    const BET: char = '\u{05D1}';
    const GIMEL: char = '\u{05D2}';

    fn lv(s: &str, base: u8) -> Vec<u8> {
        let ch: Vec<char> = s.chars().collect();
        let c: Vec<Class> = ch.iter().map(|x| class(*x)).collect();
        let b: Vec<i32> = ch.iter().map(|x| bracket(*x)).collect();
        levels(&c, &b, base)
    }

    #[test]
    fn klassen_der_zeichen() {
        assert_eq!(class('a'), L);
        assert_eq!(class('ä'), L);
        assert_eq!(class(ALEF), R);
        assert_eq!(class('\u{0628}'), AL);
        assert_eq!(class('5'), EN);
        assert_eq!(class('\u{0663}'), AN);
        assert_eq!(class(' '), WS);
        assert_eq!(class(','), CS);
        assert_eq!(class('%'), ET);
        assert_eq!(class('+'), ES);
        assert_eq!(class('!'), ON);
        assert_eq!(class('\u{064E}'), NSM);
        assert_eq!(class('\u{200F}'), R);
        assert_eq!(class('\u{2067}'), RLI);
        assert_eq!(class('\t'), S);
        assert_eq!(class('\u{AD}'), BN);
    }

    #[test]
    fn reiner_text_bleibt_oder_wird_umgedreht() {
        assert_eq!(reorder("abc def", false), "abc def");
        let heb: String = [ALEF, BET, GIMEL].iter().collect();
        let rev: String = [GIMEL, BET, ALEF].iter().collect();
        assert_eq!(reorder(&heb, true), rev);
        assert_eq!(reorder(&heb, false), rev);
        assert_eq!(lv(&heb, 0), vec![1, 1, 1]);
        assert!(!needs_bidi(&"abc".chars().map(class).collect::<Vec<_>>()));
    }

    #[test]
    fn gemischter_text_und_zahlen() {
        // „abc ABC def“ mit hebräischem Mittelteil in einem LTR-Absatz
        let s = format!("ab {ALEF}{BET} cd");
        assert_eq!(reorder(&s, false), format!("ab {BET}{ALEF} cd"));
        // Zahlen im RTL-Text behalten ihre Reihenfolge
        let s = format!("{ALEF} 123 {BET}");
        assert_eq!(reorder(&s, true), format!("{BET} 123 {ALEF}"));
        assert_eq!(lv(&s, 1), vec![1, 1, 2, 2, 2, 1, 1]);
        // Zahl mit Trennzeichen: 1,5 bleibt eine Zahl
        let s = format!("{ALEF}1,5");
        assert_eq!(reorder(&s, true), format!("1,5{ALEF}"));
        // Lateinisches Wort im RTL-Absatz
        let s = format!("{ALEF} abc {BET}");
        assert_eq!(reorder(&s, true), format!("{BET} abc {ALEF}"));
    }

    #[test]
    fn klammern_werden_gespiegelt_und_gepaart() {
        assert_eq!(mirror('('), ')');
        assert_eq!(mirror('»'), '«');
        assert_eq!(mirror('a'), 'a');
        // (אב) im RTL-Absatz: visuell „(בא)“ mit gespiegelten Klammern an den richtigen Enden
        let s = format!("({ALEF}{BET})");
        assert_eq!(reorder(&s, true), format!("({BET}{ALEF})"));
        // Klammer um lateinischen Text im RTL-Absatz: N0 gibt beiden Klammern dieselbe Richtung
        let s = format!("{ALEF} (ab) {BET}");
        let l = lv(&s, 1);
        assert_eq!(l[2], l[5], "{l:?}");
    }

    #[test]
    fn explizite_einbettung_und_isolate() {
        // RLE … PDF macht lateinischen Text zur Einbettung in RTL
        let s = "a\u{202B}bc\u{202C}d";
        let l = lv(s, 0);
        assert_eq!(l[2], 2);
        assert_eq!(l[0], 0);
        // RLO überschreibt: lateinische Buchstaben werden umgedreht angezeigt
        assert_eq!(reorder("x\u{202E}abc\u{202C}y", false), "xcbay");
        // Isolat RLI … PDI
        let s = format!("a\u{2067}{ALEF}{BET}\u{2069}b");
        assert_eq!(reorder(&s, false), format!("a{BET}{ALEF}b"));
        // FSI richtet sich nach dem ersten starken Zeichen
        let s = format!("a\u{2068}{ALEF}x\u{2069}");
        let l = lv(&s, 0);
        assert_eq!(l[2] % 2, 1);
        // LRM/RLM
        assert_eq!(class('\u{200E}'), L);
        assert_eq!(first_strong(&[ON, R, L]), Some(true));
        assert_eq!(first_strong(&[LRI, R, PDI, L]), Some(false));
        assert_eq!(first_strong(&[ON, WS]), None);
    }

    #[test]
    fn leerraum_am_zeilenende_auf_absatzebene() {
        let s = format!("{ALEF} ab ");
        let ch: Vec<char> = s.chars().collect();
        let c: Vec<Class> = ch.iter().map(|x| class(*x)).collect();
        let l = levels(&c, &[], 1);
        let ll = line_levels(&c, &l, 0, ch.len(), 1);
        assert_eq!(*ll.last().unwrap(), 1);
        assert_eq!(ll[2], 2);
        // Tabulator setzt zurück
        let c2 = [L, S, L];
        assert_eq!(line_levels(&c2, &[2, 2, 2], 0, 3, 1), vec![2, 1, 2]);
    }

    #[test]
    fn anzeigereihenfolge() {
        assert_eq!(visual(&[0, 0, 0]), vec![0, 1, 2]);
        assert_eq!(visual(&[1, 1, 1]), vec![2, 1, 0]);
        assert_eq!(visual(&[0, 1, 1, 0]), vec![0, 2, 1, 3]);
        assert_eq!(visual(&[1, 2, 2, 1]), vec![3, 1, 2, 0]);
        assert!(visual(&[]).is_empty());
    }

    #[test]
    fn beliebige_eingaben_ohne_absturz() {
        let samples = ["\u{202C}\u{202C}\u{2069}", "\u{202B}\u{202B}\u{202B}", "\u{2067}\u{2067}(((", ")))]]]", "\u{064E}\u{064E}", "\n\u{2029}\r", ""];
        for s in samples {
            let _ = reorder(s, true);
            let _ = reorder(s, false);
        }
        // sehr tiefe Einbettung
        let deep: String = std::iter::repeat_n('\u{202B}', 300).chain("abc".chars()).chain(std::iter::repeat_n('\u{202C}', 300)).collect();
        let l = lv(&deep, 0);
        assert!(l.iter().all(|v| *v <= MAX_DEPTH + 1));
        let mut x: u32 = 7;
        for _ in 0..200 {
            let s: String = (0..30)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let pool = ['a', ALEF, '\u{0628}', '1', '\u{0661}', ' ', '(', ')', '\u{202A}', '\u{202B}', '\u{202C}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{064E}', ',', '%', '\t', '\u{AD}'];
                    pool[(x >> 16) as usize % pool.len()]
                })
                .collect();
            let r = reorder(&s, x % 2 == 0);
            assert!(r.chars().count() <= s.chars().count());
        }
    }

    #[test]
    fn arabische_formen() {
        // بيت: Beh (Anfang), Yeh (Mitte), Teh (Ende)
        let w: Vec<char> = "\u{0628}\u{064A}\u{062A}".chars().collect();
        let f: Vec<u32> = shape_arabic(&w).iter().map(|(c, _)| *c as u32).collect();
        assert_eq!(f, vec![0xFE91, 0xFEF4, 0xFE96]);
        // Einzelform
        assert_eq!(shape_arabic(&['\u{0628}'])[0].0 as u32, 0xFE8F);
        // Dal verbindet nicht nach links: دب → Dal einzeln, Beh einzeln
        let f: Vec<u32> = shape_arabic(&['\u{062F}', '\u{0628}']).iter().map(|(c, _)| *c as u32).collect();
        assert_eq!(f, vec![0xFEA9, 0xFE8F]);
        // Vokalzeichen sind durchsichtig
        let f: Vec<u32> = shape_arabic(&['\u{0628}', '\u{064E}', '\u{062A}']).iter().map(|(c, _)| *c as u32).collect();
        assert_eq!(f, vec![0xFE91, 0x064E, 0xFE96]);
        // Lam-Alif-Ligatur
        let r = shape_arabic(&['\u{0644}', '\u{0627}']);
        assert_eq!(r[0].0 as u32, 0xFEFB);
        assert!(r[1].1);
        // Fremde Zeichen bleiben
        assert_eq!(shape_arabic(&['a', ' ']), vec![('a', false), (' ', false)]);
        assert!(is_arabic_letter('\u{0628}') && !is_arabic_letter('a'));
    }
}
