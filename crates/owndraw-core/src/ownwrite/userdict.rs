//! Eigene Wörterbücher der Benutzer: Hunspell-Format (`.aff`/`.dic`) und Thesaurus im Textformat (`.dat`, wie ihn
//! viele Thesaurus-Pakete mitbringen). OwnWrite bettet keine fremden Daten ein; die Benutzer laden ihre eigenen
//! Dateien (Extras ▸ Sprache ▸ Wörterbücher verwalten). Das Wörterbuch wird beim Laden vollständig aufgefächert
//! (Grundwort plus alle Formen aus den Affixregeln) und liegt dann als Wortliste vor.
//!
//! Unterstützt werden `FLAG` (Zeichen, `long`, `num`), `PFX`/`SFX` mit Streichung, Anhang, Bedingung (`.`, `[abc]`,
//! `[^abc]`, Buchstaben) und Kreuzprodukt, `FORBIDDENWORD`. Alles andere (Komposita, Ersetzungstabellen …) wird
//! überlesen.

use std::collections::HashSet;
use std::io::{Read, Write};

/// Obergrenze der aufgefächerten Wortformen (Schutz vor Regelwerken, die den Speicher füllen).
pub const MAX_FORMS: usize = 4_000_000;
/// Obergrenze der Dateigröße je Wörterbuch (Byte, entpackt).
pub const MAX_BYTES: usize = 24 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlagMode {
    Char,
    Long,
    Num,
}

/// Ein Bedingungsbaustein einer Affixregel.
#[derive(Clone, Debug, PartialEq)]
enum Atom {
    Any,
    One(char),
    Set(Vec<char>, bool),
}

impl Atom {
    fn ok(&self, c: char) -> bool {
        match self {
            Atom::Any => true,
            Atom::One(x) => *x == c,
            Atom::Set(v, neg) => v.contains(&c) != *neg,
        }
    }
}

fn parse_cond(s: &str) -> Vec<Atom> {
    let mut out = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '.' => out.push(Atom::Any),
            '[' => {
                let mut j = i + 1;
                let neg = c.get(j) == Some(&'^');
                if neg {
                    j += 1;
                }
                let mut set = Vec::new();
                while j < c.len() && c[j] != ']' {
                    set.push(c[j]);
                    j += 1;
                }
                out.push(Atom::Set(set, neg));
                i = j;
            }
            x => out.push(Atom::One(x)),
        }
        i += 1;
    }
    out
}

struct Rule {
    flag: String,
    prefix: bool,
    cross: bool,
    strip: String,
    add: String,
    cond: Vec<Atom>,
}

impl Rule {
    /// Wendet die Regel auf das Wort an (`None`, wenn Bedingung oder Streichung nicht passen).
    fn apply(&self, w: &str) -> Option<String> {
        let c: Vec<char> = w.chars().collect();
        let n = self.cond.len();
        if c.len() < n {
            return None;
        }
        let part = if self.prefix { &c[..n] } else { &c[c.len() - n..] };
        if !self.cond.iter().zip(part).all(|(a, ch)| a.ok(*ch)) {
            return None;
        }
        if self.prefix {
            let rest = w.strip_prefix(self.strip.as_str())?;
            Some(format!("{}{}", self.add, rest))
        } else {
            let rest = w.strip_suffix(self.strip.as_str())?;
            Some(format!("{}{}", rest, self.add))
        }
    }
}

/// Zerlegt eine Flag-Folge in einzelne Flags.
fn split_flags(s: &str, mode: FlagMode) -> Vec<String> {
    match mode {
        FlagMode::Char => s.chars().map(|c| c.to_string()).collect(),
        FlagMode::Long => s.chars().collect::<Vec<_>>().chunks(2).map(|c| c.iter().collect()).collect(),
        FlagMode::Num => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
    }
}

/// Aufgefächertes Wörterbuch.
#[derive(Debug, Default)]
pub struct Expanded {
    /// Kleingeschriebene Wortformen, ohne Doppelte, in Reihenfolge der Datei.
    pub words: Vec<String>,
    /// Wurde bei `MAX_FORMS` abgeschnitten?
    pub truncated: bool,
}

/// Liest ein Hunspell-Wörterbuch. `aff` darf leer sein (dann zählen nur die Grundwörter).
pub fn parse_hunspell(aff: &str, dic: &str) -> Result<Expanded, String> {
    if dic.len() > MAX_BYTES || aff.len() > MAX_BYTES {
        return Err("Die Datei ist zu groß.".into());
    }
    let mut mode = FlagMode::Char;
    let mut rules: Vec<Rule> = Vec::new();
    let mut forbidden: Option<String> = None;
    let mut lines = aff.lines().map(|l| l.trim_start_matches('\u{feff}')).peekable();
    while let Some(l) = lines.next() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        match t[0] {
            "FLAG" => {
                mode = match t.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("long") => FlagMode::Long,
                    Some("num") => FlagMode::Num,
                    _ => FlagMode::Char,
                }
            }
            "FORBIDDENWORD" => forbidden = t.get(1).map(|s| s.to_string()),
            "PFX" | "SFX" if t.len() >= 4 && matches!(t[2], "Y" | "N" | "y" | "n") && t.get(3).is_some_and(|c| c.parse::<usize>().is_ok()) => {
                // Kopfzeile: PFX Flag Y|N Anzahl; danach die Regeln
                let (prefix, flag, cross) = (t[0] == "PFX", t[1].to_string(), t[2].eq_ignore_ascii_case("y"));
                let count: usize = t[3].parse().unwrap_or(0);
                for _ in 0..count.min(100_000) {
                    let Some(r) = lines.next() else { break };
                    let r: Vec<&str> = r.split_whitespace().collect();
                    if r.len() < 4 || r[0] != t[0] || r[1] != flag {
                        continue;
                    }
                    let strip = if r[2] == "0" { String::new() } else { r[2].to_string() };
                    // Anhang kann Folgeflags nach „/“ tragen: werden überlesen
                    let add_raw = r[3].split('/').next().unwrap_or("");
                    let add = if add_raw == "0" { String::new() } else { add_raw.to_string() };
                    let cond = r.get(4).filter(|c| **c != ".").map(|c| parse_cond(c)).unwrap_or_default();
                    rules.push(Rule { flag: flag.clone(), prefix, cross, strip, add, cond });
                }
            }
            _ => {}
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Expanded::default();
    let mut bad: HashSet<String> = HashSet::new();
    let mut push = |w: String, out: &mut Expanded| -> bool {
        let lc = w.to_lowercase();
        if lc.is_empty() || lc.chars().count() > 60 {
            return true;
        }
        if out.words.len() >= MAX_FORMS {
            out.truncated = true;
            return false;
        }
        if seen.insert(lc.clone()) {
            out.words.push(lc);
        }
        true
    };
    let mut first = true;
    for l in dic.lines() {
        let l = l.trim_start_matches('\u{feff}');
        if first {
            first = false;
            if l.trim().parse::<usize>().is_ok() {
                continue;
            }
        }
        if l.trim().is_empty() || l.starts_with('#') || l.starts_with('\t') {
            continue;
        }
        // „Wort/Flags<TAB>Morphologie“; „\/“ ist ein Schrägstrich im Wort
        let head = l.split('\t').next().unwrap_or(l);
        let head = head.split(" po:").next().unwrap_or(head).split(" st:").next().unwrap_or(head).trim();
        let head = head.replace("\\/", "\u{1}");
        let (word, flags) = head.split_once('/').unwrap_or((&head, ""));
        let word = word.replace('\u{1}', "/");
        let flags = split_flags(flags.split_whitespace().next().unwrap_or(""), mode);
        if forbidden.as_ref().is_some_and(|f| flags.contains(f)) {
            bad.insert(word.to_lowercase());
            continue;
        }
        if !push(word.clone(), &mut out) {
            break;
        }
        if flags.is_empty() || rules.is_empty() {
            continue;
        }
        let mut forms: Vec<(String, bool)> = Vec::new();
        for r in rules.iter().filter(|r| !r.prefix && flags.contains(&r.flag)) {
            if let Some(f) = r.apply(&word) {
                forms.push((f, r.cross));
            }
        }
        let mut more: Vec<String> = Vec::new();
        for r in rules.iter().filter(|r| r.prefix && flags.contains(&r.flag)) {
            if let Some(f) = r.apply(&word) {
                more.push(f);
            }
            if r.cross {
                for (s, c) in &forms {
                    if *c {
                        if let Some(f) = r.apply(s) {
                            more.push(f);
                        }
                    }
                }
            }
        }
        let mut stop = false;
        for f in forms.into_iter().map(|x| x.0).chain(more) {
            if !push(f, &mut out) {
                stop = true;
                break;
            }
        }
        if stop {
            break;
        }
    }
    if !bad.is_empty() {
        out.words.retain(|w| !bad.contains(w));
    }
    if out.words.is_empty() {
        return Err("Die Datei enthält keine Wörter im Hunspell-Format.".into());
    }
    Ok(out)
}

/// Thesaurus im Textformat (`.dat`): erste Zeile Zeichensatz, dann je Stichwort `Wort|Anzahl` und so viele Zeilen
/// `(Wortart)|Synonym|Synonym (verwandter Begriff)|…`. Liefert Gruppen (Bedeutungshinweis, Wörter mit dem Stichwort
/// zuerst).
pub fn parse_thesaurus(dat: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    if dat.len() > MAX_BYTES {
        return Err("Die Datei ist zu groß.".into());
    }
    let mut lines = dat.lines().map(|l| l.trim_start_matches('\u{feff}').trim_end());
    // erste Zeile = Zeichensatz (steht ohne „|“)
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut pending: Option<(String, usize)> = None;
    let mut first = true;
    let mut rest: Vec<&str> = Vec::new();
    if let Some(l) = lines.next() {
        if l.contains('|') {
            rest.push(l);
        }
    }
    rest.extend(lines);
    for l in rest {
        if l.trim().is_empty() {
            continue;
        }
        if let Some((head, n)) = pending.take().map(|(h, n)| (h, n)) {
            if n > 0 {
                let mut parts = l.split('|');
                let pos = parts.next().unwrap_or("").trim().to_string();
                let mut words: Vec<String> = vec![head.clone()];
                for p in parts {
                    let mut w = p.trim();
                    if w.is_empty() {
                        continue;
                    }
                    if w.ends_with("(antonym)") {
                        continue;
                    }
                    for suf in ["(generic term)", "(similar term)", "(related term)"] {
                        if let Some(x) = w.strip_suffix(suf) {
                            w = x.trim();
                        }
                    }
                    if !w.is_empty() && !words.iter().any(|x| x == w) {
                        words.push(w.to_string());
                    }
                }
                if words.len() > 1 {
                    let label = if pos.is_empty() { head.clone() } else { format!("{head} {pos}") };
                    groups.push((label, words));
                }
                pending = Some((head, n - 1));
                continue;
            }
        }
        if let Some((w, n)) = l.rsplit_once('|') {
            if let Ok(n) = n.trim().parse::<usize>() {
                pending = Some((w.trim().to_string(), n));
                first = false;
                continue;
            }
        }
    }
    let _ = first;
    if groups.is_empty() {
        return Err("Die Datei enthält keinen Thesaurus im Textformat (.dat).".into());
    }
    Ok(groups)
}

/// Packt Text für die Einstellungen: gzip, dann Base64.
pub fn pack(text: &str) -> String {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(text.as_bytes());
    let bytes = e.finish().unwrap_or_default();
    super::io::text::b64_enc(&bytes)
}

/// Gegenstück zu [`pack`]; `None` bei kaputten Daten.
pub fn unpack(s: &str) -> Option<String> {
    let b = super::io::text::b64_dec(s)?;
    let mut out = String::new();
    flate2::read::GzDecoder::new(&b[..]).take(MAX_BYTES as u64).read_to_string(&mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SET UTF-8\nSFX S Y 2\nSFX S 0 s [^s]\nSFX S 0 es s\nPFX U Y 1\nPFX U 0 un .\nFLAG UTF-8\n";

    #[test]
    fn suffixe_praefixe_und_kreuzprodukt() {
        let e = parse_hunspell(AFF, "3\nhaus/S\nbus/SU\nglas\n").unwrap();
        for w in ["haus", "hauss", "bus", "buses", "unbus", "unbuses", "glas"] {
            // „hauss“ entsteht nicht: Bedingung [^s] schließt „haus“ aus
            if w == "hauss" {
                assert!(!e.words.contains(&w.to_string()), "{w}");
            } else {
                assert!(e.words.contains(&w.to_string()), "{w}: {:?}", e.words);
            }
        }
        assert!(e.words.contains(&"hauses".to_string()));
    }

    #[test]
    fn flags_lang_und_num() {
        let aff = "FLAG long\nSFX Aa Y 1\nSFX Aa 0 x .\n";
        let e = parse_hunspell(aff, "1\nfoo/Aa\n").unwrap();
        assert!(e.words.contains(&"foox".to_string()));
        let aff = "FLAG num\nSFX 101 Y 1\nSFX 101 0 y .\n";
        let e = parse_hunspell(aff, "1\nbar/101,7\n").unwrap();
        assert!(e.words.contains(&"bary".to_string()));
    }

    #[test]
    fn streichung_und_verbotene_woerter() {
        let aff = "FORBIDDENWORD !\nSFX V Y 1\nSFX V y ies [^aeiou]y\n";
        let e = parse_hunspell(aff, "3\ncity/V\ntoy/V\nbad/!\n").unwrap();
        assert!(e.words.contains(&"cities".to_string()));
        assert!(!e.words.contains(&"toies".to_string()));
        assert!(!e.words.contains(&"bad".to_string()));
    }

    #[test]
    fn ohne_regeln_und_kaputte_eingaben() {
        let e = parse_hunspell("", "Haus\nBaum/XY\n").unwrap();
        assert_eq!(e.words, vec!["haus".to_string(), "baum".to_string()]);
        assert!(parse_hunspell("", "").is_err());
        let _ = parse_hunspell("SFX", "SFX S Y x\n\u{0}\n");
        // Regelzahl größer als vorhanden
        assert!(parse_hunspell("SFX S Y 5\nSFX S 0 s .\n", "a/S\n").is_ok());
    }

    #[test]
    fn thesaurus_textformat() {
        let dat = "UTF-8\nschnell|2\n(Adj.)|rasch|flink (generic term)|langsam (antonym)\n(Adj.)|zügig\nlangsam|1\n(Adj.)|träge\n";
        let g = parse_thesaurus(dat).unwrap();
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].1, vec!["schnell", "rasch", "flink"]);
        assert!(parse_thesaurus("UTF-8\n").is_err());
    }

    #[test]
    fn packen_und_entpacken() {
        let t = "äöü Wörter\n".repeat(50);
        assert_eq!(unpack(&pack(&t)).as_deref(), Some(t.as_str()));
        assert_eq!(unpack("%%%"), None);
    }
}
