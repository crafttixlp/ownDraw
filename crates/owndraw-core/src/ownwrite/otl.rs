//! OpenType-Merkmale (Tabelle GSUB): Einzelersetzung (Lookup-Typ 1), Alternativen (3), Ligaturen (4) und
//! kontextabhängige Ersetzungen (5, 6) mit verschachtelten Lookups. Die Tabellen liest `ttf_parser` (schon
//! Abhängigkeit des Kerns); die Auswertung – welche Lookups zu den gewählten Merkmalen gehören, in welcher Reihenfolge
//! sie laufen und wie Ligaturen Zeichen verschlucken – steht hier.
//!
//! Ersatz-Glyphen ohne eigenes Unicode-Zeichen (Kapitälchen, Mediävalziffern, Ligaturen …) stehen im Satz als Zeichen
//! im Privatbereich `U+F0000 + Glyphennummer` ([`glyph_char`]). Die mitgelieferten Schriften bilden diesen Bereich in
//! ihrer cmap auf die Glyphen ab (siehe `tools/schriften/teilmenge.py`), deshalb zeichnen Bildschirm, Druck und
//! PDF-Ausgabe sie ohne Sonderweg; [`super::fonts`] löst den Bereich auch für Schriften ohne diese Zuordnung auf.
//!
//! Schreibweise der Merkmale (wie im Schriftnamen „OwnDraw Office:smcp&liga=0“): Kennungen mit `&` (oder `,`/`;`)
//! getrennt; `tag` oder `+tag` = an, `-tag` oder `tag=0` = aus, `tag=n` = n-te Alternative (`salt`, `aalt`).

use super::fonts::{self, FontKey};
use ttf_parser::gsub::SubstitutionSubtable;
use ttf_parser::opentype_layout::{ChainedContextLookup, ContextLookup, LayoutTable, SequenceLookupRecord};
use ttf_parser::{GlyphId, LazyArray16, Tag};

/// Beginn des Privatbereichs für Glyphen ohne eigenes Zeichen.
pub const GLYPH_BASE: u32 = 0xF0000;

/// Zeichen für Glyphe `g` (1 ..= 0xFFFD).
pub fn glyph_char(g: u16) -> Option<char> {
    if g == 0 || g > 0xFFFD {
        None
    } else {
        char::from_u32(GLYPH_BASE + g as u32)
    }
}

/// Glyphennummer eines Zeichens aus [`glyph_char`].
pub fn char_glyph(c: char) -> Option<u16> {
    let u = c as u32;
    if (GLYPH_BASE + 1..=GLYPH_BASE + 0xFFFD).contains(&u) {
        Some((u - GLYPH_BASE) as u16)
    } else {
        None
    }
}

/// Ein Merkmal: Kennung und Wert (0 = aus, 1 = an, n = n-te Alternative).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Feat {
    pub tag: [u8; 4],
    pub val: u16,
}

impl Feat {
    pub fn new(tag: &str, val: u16) -> Option<Feat> {
        tag_of(tag).map(|tag| Feat { tag, val })
    }
    /// Kennung als Text (ohne angehängte Leerzeichen).
    pub fn name(&self) -> String {
        tag_name(self.tag)
    }
    pub fn is(&self, t: &str) -> bool {
        tag_of(t) == Some(self.tag)
    }
}

/// Kennung als Text.
pub fn tag_name(t: [u8; 4]) -> String {
    String::from_utf8_lossy(&t).trim_end().to_string()
}

/// Text → Kennung (1–4 ASCII-Buchstaben/Ziffern, rechts mit Leerzeichen aufgefüllt).
pub fn tag_of(s: &str) -> Option<[u8; 4]> {
    let s = s.trim();
    if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let mut t = [b' '; 4];
    t[..s.len()].copy_from_slice(s.as_bytes());
    Some(t)
}

/// Liest eine Merkmalsliste („smcp&liga=0&salt=2“). Spätere Angaben überschreiben frühere; Unlesbares entfällt.
pub fn parse(s: &str) -> Vec<Feat> {
    let mut out: Vec<Feat> = Vec::new();
    for item in s.split(['&', ',', ';', ' ']) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (name, val) = if let Some(r) = item.strip_prefix('-') {
            (r, Some(0))
        } else if let Some((n, v)) = item.split_once('=') {
            let v = v.trim();
            let v = match v {
                "true" | "on" => Some(1),
                "false" | "off" => Some(0),
                _ => v.parse::<u32>().ok().map(|v| v.min(u16::MAX as u32) as u16),
            };
            (n, v)
        } else {
            (item.strip_prefix('+').unwrap_or(item), Some(1))
        };
        let (Some(tag), Some(val)) = (tag_of(name), val) else { continue };
        set(&mut out, Feat { tag, val });
        if out.len() >= 64 {
            break;
        }
    }
    out
}

/// Setzt ein Merkmal in der Liste (ersetzt einen vorhandenen Wert).
pub fn set(v: &mut Vec<Feat>, f: Feat) {
    match v.iter_mut().find(|x| x.tag == f.tag) {
        Some(x) => x.val = f.val,
        None => v.push(f),
    }
}

/// Wert eines Merkmals in der Liste (`None` = nicht angegeben).
pub fn get(v: &[Feat], tag: &str) -> Option<u16> {
    let t = tag_of(tag)?;
    v.iter().find(|f| f.tag == t).map(|f| f.val)
}

/// Schreibt eine Merkmalsliste („smcp&liga=0“).
pub fn format(v: &[Feat]) -> String {
    v.iter().map(|f| if f.val == 1 { f.name() } else { format!("{}={}", f.name(), f.val) }).collect::<Vec<_>>().join("&")
}

/// Trennt einen Schriftnamen mit angehängten Merkmalen („Carlito:smcp&onum“) in Name und Merkmale.
pub fn split_font(name: &str) -> (&str, &str) {
    match name.split_once(':') {
        Some((n, f)) => (n.trim_end(), f),
        None => (name, ""),
    }
}

/// Alle Merkmale eines Zeichenformats: die drei Schalter (Ligaturen, Brüche, Tabellenziffern), dann die Angaben am
/// Schriftnamen, zuletzt das Feld „Merkmale“ (gewinnt).
pub fn of_parts(font: &str, extra: &str, liga: bool, frac: bool, tnum: bool) -> Vec<Feat> {
    let mut v = Vec::new();
    for (on, t) in [(liga, "liga"), (frac, "frac"), (tnum, "tnum")] {
        if on {
            set(&mut v, Feat::new(t, 1).unwrap());
        }
    }
    for f in parse(split_font(font).1).into_iter().chain(parse(extra)) {
        set(&mut v, f);
    }
    v
}

/// Merkmale eines aufgelösten Zeichenformats.
pub fn of_fmt(f: &super::props::CharFmt) -> Vec<Feat> {
    of_parts(&f.font, &f.font_features, f.feat_liga, f.feat_frac, f.feat_tabular)
}

/// Merkmale einer Eigenschaftsmenge (nur die gesetzten Angaben; für den Export).
pub fn of_props(c: &super::props::CharProps) -> Vec<Feat> {
    let mut v = Vec::new();
    for (on, t) in [(c.feat_liga, "liga"), (c.feat_frac, "frac"), (c.feat_tabular, "tnum")] {
        if let Some(on) = on {
            set(&mut v, Feat::new(t, u16::from(on)).unwrap());
        }
    }
    let font = c.font.as_deref().unwrap_or("");
    for f in parse(split_font(font).1).into_iter().chain(parse(c.font_features.as_deref().unwrap_or(""))) {
        set(&mut v, f);
    }
    v
}

/// Legt eine (eingelesene) Merkmalsliste in eine Eigenschaftsmenge: Ligaturen, Brüche und Tabellenziffern in ihre
/// Schalter, alles andere ins Feld „Merkmale“.
pub fn put_props(c: &mut super::props::CharProps, v: &[Feat]) {
    let mut rest = Vec::new();
    for f in v {
        match tag_name(f.tag).as_str() {
            "liga" => c.feat_liga = Some(f.val > 0),
            "frac" => c.feat_frac = Some(f.val > 0),
            "tnum" => c.feat_tabular = Some(f.val > 0),
            _ => rest.push(*f),
        }
    }
    if !rest.is_empty() {
        c.font_features = Some(format(&rest));
    }
}

/// Merkmale als Word-Elemente (`w14:ligatures`, `w14:numForm`, `w14:numSpacing`, `w14:stylisticSets`,
/// `w14:cntxtAlts`), in Schemareihenfolge.
pub fn docx_rpr(v: &[Feat]) -> String {
    let mut s = String::new();
    let lig = ["liga", "clig", "hlig", "dlig"];
    if lig.iter().any(|t| get(v, t).is_some()) {
        let names = ["standard", "contextual", "historical", "discretional"];
        let on: Vec<&str> = lig.iter().zip(names).filter(|(t, _)| get(v, t).is_some_and(|x| x > 0)).map(|x| x.1).collect();
        let val = match on.len() {
            0 => "none".to_string(),
            4 => "all".to_string(),
            _ => on
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    if i == 0 {
                        n.to_string()
                    } else {
                        let mut c = n.chars();
                        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
                    }
                })
                .collect(),
        };
        s.push_str(&std::format!(r#"<w14:ligatures w14:val="{val}"/>"#));
    }
    if get(v, "onum").is_some_and(|x| x > 0) {
        s.push_str(r#"<w14:numForm w14:val="oldStyle"/>"#);
    } else if get(v, "lnum").is_some_and(|x| x > 0) {
        s.push_str(r#"<w14:numForm w14:val="lining"/>"#);
    }
    if get(v, "tnum").is_some_and(|x| x > 0) {
        s.push_str(r#"<w14:numSpacing w14:val="tabular"/>"#);
    } else if get(v, "pnum").is_some_and(|x| x > 0) {
        s.push_str(r#"<w14:numSpacing w14:val="proportional"/>"#);
    }
    let sets: Vec<u16> = (1..=20u16).filter(|n| get(v, &std::format!("ss{n:02}")).is_some_and(|x| x > 0)).collect();
    if !sets.is_empty() {
        s.push_str("<w14:stylisticSets>");
        for n in sets {
            s.push_str(&std::format!(r#"<w14:styleSet w14:id="{n}"/>"#));
        }
        s.push_str("</w14:stylisticSets>");
    }
    if get(v, "calt").is_some_and(|x| x > 0) {
        s.push_str("<w14:cntxtAlts/>");
    }
    s
}

/// Liest ein Word-Element der Merkmale (`name` = lokaler Name, `val` = `w14:val`, `ids` = `w14:id` der Stilsätze)
/// in die Liste.
pub fn docx_read(v: &mut Vec<Feat>, name: &str, val: Option<&str>, ids: &[u16]) {
    let mut put = |t: &str, on: bool| set(v, Feat::new(t, u16::from(on)).unwrap());
    match name {
        "ligatures" => {
            let x = val.unwrap_or("standard").to_ascii_lowercase();
            let all = x == "all";
            put("liga", all || x.contains("standard"));
            put("clig", all || x.contains("contextual"));
            put("hlig", all || x.contains("historical"));
            put("dlig", all || x.contains("discretional"));
        }
        "numForm" => match val {
            Some("oldStyle") => put("onum", true),
            Some("lining") => put("lnum", true),
            _ => {}
        },
        "numSpacing" => match val {
            Some("tabular") => put("tnum", true),
            Some("proportional") => put("pnum", true),
            _ => {}
        },
        "stylisticSets" => {
            for &n in ids {
                if (1..=20).contains(&n) {
                    put(&std::format!("ss{n:02}"), true);
                }
            }
        }
        "cntxtAlts" => put("calt", !matches!(val, Some("0" | "false" | "off"))),
        _ => {}
    }
}

/// Deutsche Bezeichnung eines Merkmals (für den Dialog).
pub fn describe(tag: &str) -> String {
    let t = tag.trim();
    if let Some(n) = t.strip_prefix("ss").and_then(|n| n.parse::<u8>().ok()) {
        return format!("Stilsatz {n}");
    }
    if let Some(n) = t.strip_prefix("cv").and_then(|n| n.parse::<u8>().ok()) {
        return format!("Zeichenvariante {n}");
    }
    match t {
        "liga" => "Standardligaturen",
        "clig" => "Kontextbezogene Ligaturen",
        "dlig" => "Bedingte Ligaturen",
        "hlig" => "Historische Ligaturen",
        "calt" => "Kontextbezogene Alternativen",
        "smcp" => "Kapitälchen",
        "c2sc" => "Großbuchstaben als Kapitälchen",
        "pcap" => "Kleine Großbuchstaben",
        "onum" => "Mediävalziffern",
        "lnum" => "Versalziffern",
        "tnum" => "Tabellenziffern",
        "pnum" => "Proportionalziffern",
        "frac" => "Brüche",
        "afrc" => "Waagerechte Brüche",
        "numr" => "Zähler",
        "dnom" => "Nenner",
        "sups" => "Hochgestellt",
        "subs" => "Tiefgestellt",
        "sinf" => "Wissenschaftlich tiefgestellt",
        "ordn" => "Ordinalzeichen",
        "salt" => "Stilistische Alternativen",
        "aalt" => "Alle Alternativen",
        "zero" => "Null mit Schrägstrich",
        "case" => "Groß-/kleinschreibungsabhängige Formen",
        "swsh" => "Schwungbuchstaben",
        "titl" => "Titelformen",
        "kern" => "Unterschneidung",
        "locl" => "Sprachabhängige Formen",
        "ccmp" => "Zeichen zusammensetzen",
        _ => return t.to_string(),
    }
    .to_string()
}

/// Merkmale, die der Satz auch ohne Unterstützung der Schrift nachbildet.
pub const SYNTHETIC: [&str; 7] = ["liga", "frac", "tnum", "smcp", "c2sc", "sups", "subs"];

/// Merkmale der GSUB-Tabelle einer Schrift (sortiert, ohne Doppelte).
pub fn available(k: FontKey) -> Vec<String> {
    fonts::with_face(k, |f| {
        let mut v: Vec<String> = Vec::new();
        if let Some(t) = f.and_then(|f| f.tables().gsub) {
            for feat in t.features {
                let n = tag_name(feat.tag.to_bytes());
                if !v.contains(&n) {
                    v.push(n);
                }
            }
        }
        v.sort();
        v
    })
}

/// Ergebnis von [`shape`].
#[derive(Clone, Debug, PartialEq)]
pub struct Shaped {
    /// Je Eingabezeichen das angezeigte Zeichen; `None` = in einer Ligatur aufgegangen.
    pub out: Vec<Option<char>>,
    /// Eingeschaltete Merkmale, die die Schrift nicht hat.
    pub missing: Vec<[u8; 4]>,
}

#[derive(Clone, Copy, Debug)]
struct G {
    g: u16,
    src: usize,
}

/// Wendet die eingeschalteten Merkmale `feats` auf `text` an (eine Schrift, ein Wort oder Wortstück).
pub fn shape(k: FontKey, text: &[char], feats: &[Feat]) -> Shaped {
    let on: Vec<Feat> = feats.iter().copied().filter(|f| f.val > 0 && &f.tag != b"kern").collect();
    let unchanged = |missing: Vec<[u8; 4]>| Shaped { out: text.iter().map(|&c| Some(c)).collect(), missing };
    if on.is_empty() || text.is_empty() {
        return unchanged(Vec::new());
    }
    fonts::with_face(k, |f| {
        let all_missing = || on.iter().map(|f| f.tag).collect::<Vec<_>>();
        let Some(face) = f else { return unchanged(all_missing()) };
        let Some(table) = face.tables().gsub else { return unchanged(all_missing()) };
        // Lookups der gewählten Merkmale (in der Reihenfolge der Lookup-Liste, wie es OpenType vorschreibt)
        let mut lookups: Vec<(u16, u16)> = Vec::new();
        let mut missing = Vec::new();
        for ft in &on {
            let tag = Tag::from_bytes(&ft.tag);
            let mut found = false;
            for feat in table.features {
                if feat.tag == tag {
                    found = true;
                    for li in feat.lookup_indices {
                        match lookups.iter_mut().find(|x| x.0 == li) {
                            Some(x) => x.1 = x.1.max(ft.val),
                            None => lookups.push((li, ft.val)),
                        }
                    }
                }
            }
            if !found {
                missing.push(ft.tag);
            }
        }
        lookups.sort_by_key(|x| x.0);
        let glyph_of = |c: char| fonts::glyph_id(face, c).unwrap_or(0);
        let orig: Vec<u16> = text.iter().map(|&c| glyph_of(c)).collect();
        let mut buf: Vec<G> = orig.iter().enumerate().map(|(src, &g)| G { g, src }).collect();
        let mut budget = 20_000usize;
        for (li, val) in lookups {
            let mut i = 0;
            while i < buf.len() && budget > 0 {
                budget -= 1;
                i += apply_at(&table, li, val, &mut buf, i, 0).unwrap_or(1).max(1);
            }
        }
        let mut out: Vec<Option<char>> = vec![None; text.len()];
        for g in &buf {
            if g.src < text.len() && out[g.src].is_none() {
                out[g.src] = Some(if g.g == orig[g.src] { text[g.src] } else { glyph_char(g.g).unwrap_or(text[g.src]) });
            }
        }
        Shaped { out, missing }
    })
}

/// Wendet Lookup `li` an Stelle `i` an. `Some(n)` = angewendet, weiter bei `i + n`.
fn apply_at(t: &LayoutTable, li: u16, val: u16, buf: &mut Vec<G>, i: usize, depth: u8) -> Option<usize> {
    if depth > 6 || i >= buf.len() {
        return None;
    }
    let lk = t.lookups.get(li)?;
    let gid = GlyphId(buf[i].g);
    for si in 0..lk.subtables.len() {
        let Some(st) = lk.subtables.get::<SubstitutionSubtable>(si) else { continue };
        match st {
            SubstitutionSubtable::Single(s) => {
                use ttf_parser::gsub::SingleSubstitution as S;
                let ng = match s {
                    S::Format1 { coverage, delta } => coverage.get(gid).map(|_| (gid.0 as i32 + delta as i32).rem_euclid(65536) as u16),
                    S::Format2 { coverage, substitutes } => coverage.get(gid).and_then(|ix| substitutes.get(ix)).map(|g| g.0),
                };
                if let Some(ng) = ng {
                    buf[i].g = ng;
                    return Some(1);
                }
            }
            SubstitutionSubtable::Multiple(m) => {
                // nur 1:1 (mehrere Glyphen für ein Zeichen kann der Satz nicht abbilden)
                if let Some(seq) = m.coverage.get(gid).and_then(|ix| m.sequences.get(ix)) {
                    if seq.substitutes.len() == 1 {
                        buf[i].g = seq.substitutes.get(0)?.0;
                        return Some(1);
                    }
                }
            }
            SubstitutionSubtable::Alternate(a) => {
                if let Some(set) = a.coverage.get(gid).and_then(|ix| a.alternate_sets.get(ix)) {
                    let n = set.alternates.len();
                    if n > 0 {
                        let k = val.clamp(1, n) - 1;
                        buf[i].g = set.alternates.get(k)?.0;
                        return Some(1);
                    }
                }
            }
            SubstitutionSubtable::Ligature(l) => {
                if let Some(set) = l.coverage.get(gid).and_then(|ix| l.ligature_sets.get(ix)) {
                    for lig in set {
                        let n = lig.components.len() as usize;
                        if i + n >= buf.len() {
                            continue;
                        }
                        if (0..n).all(|k| lig.components.get(k as u16).map(|c| c.0) == Some(buf[i + 1 + k].g)) {
                            buf[i].g = lig.glyph.0;
                            buf.drain(i + 1..i + 1 + n);
                            return Some(1);
                        }
                    }
                }
            }
            SubstitutionSubtable::Context(c) => {
                if let Some(n) = context(t, &c, buf, i, depth) {
                    return Some(n);
                }
            }
            SubstitutionSubtable::ChainContext(c) => {
                if let Some(n) = chain_context(t, &c, buf, i, depth) {
                    return Some(n);
                }
            }
            SubstitutionSubtable::ReverseChainSingle(_) => {}
        }
    }
    None
}

/// Führt die verschachtelten Lookups eines passenden Kontexts aus; gibt die (neue) Länge der Eingabefolge zurück.
fn nested(t: &LayoutTable, recs: LazyArray16<SequenceLookupRecord>, buf: &mut Vec<G>, i: usize, len: usize, depth: u8) -> usize {
    let mut len = len;
    for r in recs {
        let p = r.sequence_index as usize;
        if p >= len {
            continue;
        }
        let before = buf.len();
        let _ = apply_at(t, r.lookup_list_index, 1, buf, i + p, depth + 1);
        let shrink = before.saturating_sub(buf.len());
        len = len.saturating_sub(shrink).max(1);
    }
    len
}

fn context(t: &LayoutTable, c: &ContextLookup, buf: &mut Vec<G>, i: usize, depth: u8) -> Option<usize> {
    let g0 = GlyphId(buf[i].g);
    let gl = |k: usize| buf.get(k).map(|x| GlyphId(x.g));
    match c {
        ContextLookup::Format1 { coverage, sets } => {
            let set = sets.get(coverage.get(g0)?)?;
            for rule in set {
                let n = rule.input.len() as usize;
                if (0..n).all(|k| gl(i + 1 + k).map(|g| g.0) == rule.input.get(k as u16)) {
                    return Some(nested(t, rule.lookups, buf, i, n + 1, depth));
                }
            }
            None
        }
        ContextLookup::Format2 { coverage, classes, sets } => {
            coverage.get(g0)?;
            let set = sets.get(classes.get(g0))?;
            for rule in set {
                let n = rule.input.len() as usize;
                if (0..n).all(|k| gl(i + 1 + k).map(|g| classes.get(g)) == rule.input.get(k as u16)) {
                    return Some(nested(t, rule.lookups, buf, i, n + 1, depth));
                }
            }
            None
        }
        ContextLookup::Format3 { coverage, coverages, lookups } => {
            coverage.get(g0)?;
            let n = coverages.len() as usize;
            if (0..n).all(|k| gl(i + 1 + k).is_some_and(|g| coverages.get(k as u16).is_some_and(|cv| cv.contains(g)))) {
                return Some(nested(t, *lookups, buf, i, n + 1, depth));
            }
            None
        }
    }
}

fn chain_context(t: &LayoutTable, c: &ChainedContextLookup, buf: &mut Vec<G>, i: usize, depth: u8) -> Option<usize> {
    let g0 = GlyphId(buf[i].g);
    let gl = |k: isize| if k < 0 { None } else { buf.get(k as usize).map(|x| GlyphId(x.g)) };
    let ii = i as isize;
    match c {
        ChainedContextLookup::Format1 { coverage, sets } => {
            let set = sets.get(coverage.get(g0)?)?;
            for rule in set {
                let (nb, ni, nl) = (rule.backtrack.len() as isize, rule.input.len() as isize, rule.lookahead.len() as isize);
                let ok = (0..nb).all(|k| gl(ii - 1 - k).map(|g| g.0) == rule.backtrack.get(k as u16))
                    && (0..ni).all(|k| gl(ii + 1 + k).map(|g| g.0) == rule.input.get(k as u16))
                    && (0..nl).all(|k| gl(ii + 1 + ni + k).map(|g| g.0) == rule.lookahead.get(k as u16));
                if ok {
                    return Some(nested(t, rule.lookups, buf, i, ni as usize + 1, depth));
                }
            }
            None
        }
        ChainedContextLookup::Format2 { coverage, backtrack_classes, input_classes, lookahead_classes, sets } => {
            coverage.get(g0)?;
            let set = sets.get(input_classes.get(g0))?;
            for rule in set {
                let (nb, ni, nl) = (rule.backtrack.len() as isize, rule.input.len() as isize, rule.lookahead.len() as isize);
                let ok = (0..nb).all(|k| gl(ii - 1 - k).map(|g| backtrack_classes.get(g)) == rule.backtrack.get(k as u16))
                    && (0..ni).all(|k| gl(ii + 1 + k).map(|g| input_classes.get(g)) == rule.input.get(k as u16))
                    && (0..nl).all(|k| gl(ii + 1 + ni + k).map(|g| lookahead_classes.get(g)) == rule.lookahead.get(k as u16));
                if ok {
                    return Some(nested(t, rule.lookups, buf, i, ni as usize + 1, depth));
                }
            }
            None
        }
        ChainedContextLookup::Format3 { coverage, backtrack_coverages, input_coverages, lookahead_coverages, lookups } => {
            coverage.get(g0)?;
            let (nb, ni, nl) = (backtrack_coverages.len() as isize, input_coverages.len() as isize, lookahead_coverages.len() as isize);
            let ok = (0..nb).all(|k| gl(ii - 1 - k).is_some_and(|g| backtrack_coverages.get(k as u16).is_some_and(|cv| cv.contains(g))))
                && (0..ni).all(|k| gl(ii + 1 + k).is_some_and(|g| input_coverages.get(k as u16).is_some_and(|cv| cv.contains(g))))
                && (0..nl).all(|k| gl(ii + 1 + ni + k).is_some_and(|g| lookahead_coverages.get(k as u16).is_some_and(|cv| cv.contains(g))));
            if ok {
                return Some(nested(t, *lookups, buf, i, ni as usize + 1, depth));
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::fonts::Family;

    fn office() -> FontKey {
        FontKey { fam: Family::Office, bold: false, italic: false }
    }

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn merkmalsliste_lesen_und_schreiben() {
        let v = parse("smcp&liga=0, salt=2;-dlig +onum kaputt!! zu=lang=x");
        assert_eq!(get(&v, "smcp"), Some(1));
        assert_eq!(get(&v, "liga"), Some(0));
        assert_eq!(get(&v, "salt"), Some(2));
        assert_eq!(get(&v, "dlig"), Some(0));
        assert_eq!(get(&v, "onum"), Some(1));
        assert_eq!(get(&v, "kern"), None);
        assert_eq!(format(&parse(&format(&v))), format(&v));
        assert_eq!(format(&v), "smcp&liga=0&salt=2&dlig=0&onum");
        assert!(parse("").is_empty() && parse("&&,,").is_empty() && parse("fünf=1").is_empty());
        // Schriftname mit Merkmalen
        assert_eq!(split_font("Carlito:smcp&onum"), ("Carlito", "smcp&onum"));
        assert_eq!(split_font("Carlito"), ("Carlito", ""));
        let all = of_parts("OwnDraw Office:onum", "liga=0", true, false, true);
        assert_eq!(format(&all), "liga=0&tnum&onum");
        assert_eq!(glyph_char(5).and_then(char_glyph), Some(5));
        assert_eq!(glyph_char(0), None);
        assert_eq!(char_glyph('a'), None);
        assert_eq!(describe("ss03"), "Stilsatz 3");
        assert_eq!(describe("smcp"), "Kapitälchen");
    }

    #[test]
    fn word_merkmale_hin_und_zurueck() {
        let v = parse("liga&dlig&onum&tnum&ss02&ss11&calt");
        let x = docx_rpr(&v);
        assert!(x.contains(r#"w14:val="standardDiscretional""#) && x.contains("oldStyle") && x.contains("tabular") && x.contains(r#"w14:id="11""#) && x.contains("cntxtAlts"), "{x}");
        let mut back = Vec::new();
        docx_read(&mut back, "ligatures", Some("standardDiscretional"), &[]);
        docx_read(&mut back, "numForm", Some("oldStyle"), &[]);
        docx_read(&mut back, "numSpacing", Some("tabular"), &[]);
        docx_read(&mut back, "stylisticSets", None, &[2, 11, 99]);
        docx_read(&mut back, "cntxtAlts", None, &[]);
        for t in ["liga", "dlig", "onum", "tnum", "ss02", "ss11", "calt"] {
            assert_eq!(get(&back, t), Some(1), "{t}");
        }
        assert_eq!(get(&back, "clig"), Some(0));
        assert_eq!(docx_rpr(&parse("liga=0")), r#"<w14:ligatures w14:val="none"/>"#);
        assert_eq!(docx_rpr(&[]), "");
        let mut c = crate::ownwrite::props::CharProps::default();
        put_props(&mut c, &back);
        assert_eq!((c.feat_liga, c.feat_tabular, c.feat_frac), (Some(true), Some(true), None));
        let all = of_props(&c);
        assert_eq!(get(&all, "ss11"), Some(1));
        assert_eq!(get(&all, "liga"), Some(1));
    }

    #[test]
    fn schrift_hat_echte_merkmale() {
        let av = available(office());
        for t in ["liga", "onum", "lnum", "tnum", "pnum", "frac", "sups", "subs", "c2sc", "salt", "ss01", "case", "dlig"] {
            assert!(av.iter().any(|a| a == t), "{t} fehlt: {av:?}");
        }
        // die Monospace-Schrift hat keine Ligaturen
        let mono = FontKey { fam: Family::Mono, bold: false, italic: false };
        assert!(!available(mono).iter().any(|a| a == "liga"));
    }

    #[test]
    fn ligaturen_aus_der_gsub_tabelle() {
        let t = chars("fish");
        let s = shape(office(), &t, &parse("liga"));
        assert!(s.missing.is_empty());
        assert_eq!(s.out[1], None, "i geht in der Ligatur auf: {:?}", s.out);
        let lig = s.out[0].unwrap();
        assert!(char_glyph(lig).is_some() || lig == '\u{FB01}', "{lig:?}");
        assert_eq!(&s.out[2..], &[Some('s'), Some('h')]);
        // ausgeschaltet: unverändert
        let s = shape(office(), &t, &parse("liga=0"));
        assert_eq!(s.out, t.iter().map(|&c| Some(c)).collect::<Vec<_>>());
        // die Ersatzglyphe hat einen Vorschub und einen Umriss
        assert!(fonts::advance(office(), lig, 12.0) > 1.0);
        let mut pb = tiny_skia::PathBuilder::new();
        fonts::outline(&mut pb, office(), lig, 0.0, 10.0, 12.0);
        assert!(pb.finish().is_some());
    }

    #[test]
    fn einzelersetzung_mediaeval_und_hochgestellt() {
        let t = chars("2024");
        let s = shape(office(), &t, &parse("onum"));
        assert!(s.out.iter().all(|c| c.is_some_and(|c| char_glyph(c).is_some())), "{:?}", s.out);
        let w_lin = fonts::width(office(), "2024", 12.0);
        let w_old: f32 = s.out.iter().map(|c| fonts::advance(office(), c.unwrap(), 12.0)).sum();
        assert!(w_old > 1.0 && w_lin > 1.0);
        // hochgestellte Ziffern sind andere Glyphen
        let s = shape(office(), &chars("2"), &parse("sups"));
        assert_ne!(s.out[0], Some('2'));
        // Merkmal, das die Schrift nicht hat
        let s = shape(office(), &chars("ab"), &parse("smcp&zero"));
        assert!(s.missing.contains(b"smcp") && s.missing.contains(b"zero"));
        assert_eq!(s.out, vec![Some('a'), Some('b')]);
    }

    #[test]
    fn alternativen_und_kontext() {
        // Stilistische Alternativen: irgendeine Glyphe wird ersetzt
        let probe: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();
        let s = shape(office(), &probe, &parse("salt"));
        assert!(s.out.iter().zip(&probe).any(|(o, p)| *o != Some(*p)), "salt ersetzt nichts");
        let s2 = shape(office(), &probe, &parse("salt=99"));
        assert_eq!(s2.out.len(), probe.len());
        // Brüche (Kontext-Lookups): „1/2“ wird zu Zähler, Bruchstrich, Nenner
        let s = shape(office(), &chars("1/2"), &parse("frac"));
        assert!(s.missing.is_empty());
        assert!(s.out.iter().flatten().any(|&c| char_glyph(c).is_some()), "{:?}", s.out);
    }

    #[test]
    fn unsinn_stuerzt_nicht_ab() {
        let t: Vec<char> = "\u{0}\u{10FFFF}\u{F0001}\u{FFFFD}😀 ffi".chars().collect();
        for f in ["liga&dlig&smcp&c2sc&onum&lnum&tnum&pnum&frac&sups&subs&salt=7&ss01&ss02&ss03&ss04&zero&case", "aalt=65535"] {
            for k in FontKey::all() {
                let s = shape(k, &t, &parse(f));
                assert_eq!(s.out.len(), t.len());
            }
        }
        assert!(shape(office(), &[], &parse("liga")).out.is_empty());
    }
}
