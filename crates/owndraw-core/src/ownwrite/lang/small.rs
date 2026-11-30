//! Französisch, Spanisch, Italienisch, Niederländisch, Portugiesisch: Grundwortliste, Plausibilitätsprüfung und
//! regelbasierte Silbentrennung.
//!
//! Daten: `assets/lang/grund-*.txt` – von OwnDraw selbst geschriebene Wortlisten (je einige hundert häufige
//! Wortformen), Lizenz wie der Programmcode (Apache-2.0). Es gibt für diese Sprachen kein vollständiges Wörterbuch:
//! [`known`] akzeptiert Wörter der Liste und alles, was in der Sprache lautlich möglich ist, und lehnt nur
//! Unmögliches ab (fremde Buchstaben, drei gleiche Buchstaben, zu lange Konsonantenfolgen, „q“ ohne „u“, Wörter ohne
//! Vokal). So entstehen keine roten Wellenlinien unter jedem richtigen Wort.

use super::{Dict, Lang};
use std::collections::HashSet;
use std::sync::OnceLock;

const FR: &str = include_str!("../../../assets/lang/grund-fr.txt");
const ES: &str = include_str!("../../../assets/lang/grund-es.txt");
const IT: &str = include_str!("../../../assets/lang/grund-it.txt");
const NL: &str = include_str!("../../../assets/lang/grund-nl.txt");
const PT: &str = include_str!("../../../assets/lang/grund-pt.txt");

fn raw(l: Lang) -> &'static str {
    match l {
        Lang::Fr => FR,
        Lang::Es => ES,
        Lang::It => IT,
        Lang::Nl => NL,
        _ => PT,
    }
}

/// Grundwortliste einer der fünf Sprachen als Wörterbuch (für Vorschläge und Prüfung).
pub(super) fn dict(l: Lang) -> &'static Dict {
    static D: [OnceLock<Dict>; 5] = [const { OnceLock::new() }; 5];
    let i = match l {
        Lang::Fr => 0,
        Lang::Es => 1,
        Lang::It => 2,
        Lang::Nl => 3,
        _ => 4,
    };
    D[i].get_or_init(|| {
        let mut seen = HashSet::new();
        let mut text = String::new();
        for w in raw(l).split_whitespace() {
            let w = w.to_lowercase().replace('\u{2019}', "'");
            if w.chars().count() > 1 && seen.insert(w.clone()) {
                text.push_str(&w);
                text.push('\n');
            }
        }
        Dict::from_text(Box::leak(text.into_boxed_str()), &HashSet::new())
    })
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'è' | 'é' | 'ê' | 'ë' | 'ì' | 'í' | 'î' | 'ï' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ù' | 'ú' | 'û' | 'ü' | 'ÿ' | 'œ' | 'æ')
}

/// Buchstaben, die in der Sprache (außer ASCII) vorkommen dürfen.
fn extra_letters(l: Lang) -> &'static str {
    match l {
        Lang::Fr => "àâäçéèêëîïôöùûüÿœæ",
        Lang::Es => "áéíóúüñ",
        Lang::It => "àèéìíîòóùú",
        Lang::Nl => "áàäâçéèëêïíîóöôúüû",
        _ => "áàâãçéêíóôõúü",
    }
}

/// Ist das (kleingeschriebene) Wort in der Sprache lautlich möglich?
fn plausible(lc: &str, l: Lang) -> bool {
    let c: Vec<char> = lc.chars().collect();
    let extra = extra_letters(l);
    if c.iter().any(|&ch| !ch.is_ascii_alphabetic() && !extra.contains(ch) && ch != '-' && ch != '\'') {
        return false;
    }
    let letters: Vec<char> = c.iter().copied().filter(|ch| ch.is_alphabetic()).collect();
    if letters.len() >= 3 && !letters.iter().any(|&ch| is_vowel(ch)) {
        return false;
    }
    // drei gleiche Buchstaben hintereinander
    if letters.windows(3).any(|w| w[0] == w[1] && w[1] == w[2]) {
        return false;
    }
    // „q“ steht vor „u“ (oder am Wortende wie in „Irak/Iraq“)
    for (i, &ch) in letters.iter().enumerate() {
        if ch == 'q' && i + 1 < letters.len() && letters[i + 1] != 'u' {
            return false;
        }
    }
    let max = if l == Lang::Nl { 6 } else { 4 };
    let mut run = 0;
    for &ch in &letters {
        if is_vowel(ch) {
            run = 0;
        } else {
            run += 1;
            if run > max {
                return false;
            }
        }
    }
    true
}

/// Elisionspräfixe vor einem Apostroph („l'homme“, „dell'arte“).
fn strip_elision(lc: &str) -> &str {
    match lc.split_once('\'') {
        Some((pre, rest)) if !rest.is_empty() && pre.chars().count() <= 5 => rest,
        _ => lc,
    }
}

/// Akzeptiert die Prüfung das (kleingeschriebene) Wort?
pub(super) fn known(lc: &str, l: Lang) -> bool {
    let d = dict(l);
    if d.contains(lc) {
        return true;
    }
    let rest = strip_elision(lc);
    rest != lc && (d.contains(rest) || plausible(rest, l)) || plausible(lc, l)
}

// ---------------------------------------------------------------- Silbentrennung

/// Gültige Silbenanfänge aus mehreren Konsonanten (oder untrennbare Buchstabenpaare).
fn onsets(l: Lang) -> &'static [&'static str] {
    match l {
        Lang::Fr => &["bl", "br", "cl", "cr", "dr", "fl", "fr", "gl", "gr", "pl", "pr", "tr", "vr", "ch", "ph", "th", "gn"],
        Lang::Es => &["bl", "br", "cl", "cr", "dr", "fl", "fr", "gl", "gr", "pl", "pr", "tr", "ch", "ll", "rr"],
        Lang::It => &[
            "bl", "br", "cl", "cr", "dr", "fl", "fr", "gl", "gr", "pl", "pr", "tr", "vr", "gn", "sc", "sp", "st", "sb", "sd", "sf", "sg", "sl", "sm", "sn", "sr", "sv", "str", "spr", "scr", "spl", "sbr", "sfr", "sgr", "ch", "ph", "th",
        ],
        Lang::Nl => &["bl", "br", "cl", "cr", "dr", "fl", "fr", "gl", "gr", "kl", "kn", "kr", "pl", "pr", "tr", "wr", "st", "sp", "sk", "sl", "sm", "sn", "sw", "sch", "schr", "str", "spr", "spl", "ch", "ph", "th", "qu"],
        _ => &["bl", "br", "cl", "cr", "dr", "fl", "fr", "gl", "gr", "pl", "pr", "tr", "vr", "ch", "lh", "nh", "ph", "th"],
    }
}

/// Buchstabenpaare, zwischen denen nie getrennt wird.
fn inseparable(l: Lang) -> &'static [&'static str] {
    match l {
        Lang::Fr => &["ch", "ph", "th", "gn"],
        Lang::Es => &["ch", "ll", "rr"],
        Lang::It => &["gn", "ch", "ph", "th"],
        Lang::Nl => &["ch", "ck", "ph", "th", "qu", "sch"],
        _ => &["ch", "lh", "nh", "ph", "th"],
    }
}

fn is_strong(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'o' | 'á' | 'é' | 'ó' | 'à' | 'è' | 'ò' | 'â' | 'ê' | 'ô')
}

/// Mindestzeichen links und rechts einer Trennstelle.
fn margins(l: Lang) -> (usize, usize) {
    match l {
        Lang::Fr | Lang::Nl => (2, 3),
        _ => (2, 2),
    }
}

/// Trennstellen (Index = Trennung vor diesem Zeichen) eines reinen Buchstabenwortes nach Silbenregeln.
pub(super) fn hyphenate(word: &[char], l: Lang) -> Vec<usize> {
    let n = word.len();
    let (left, right) = margins(l);
    if n < left + right || n > 80 {
        return Vec::new();
    }
    let w: Vec<char> = word.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    // Vokal? „qu“/„gu“ vor e/i: das u gehört zum Konsonanten; niederländisch „ij“: j zählt zum Vokal
    let vowel: Vec<bool> = (0..n)
        .map(|i| {
            let c = w[i];
            if c == 'u' && i > 0 && matches!(w[i - 1], 'q' | 'g') && w.get(i + 1).is_some_and(|x| matches!(x, 'e' | 'i' | 'é' | 'è' | 'í' | 'ê')) && l != Lang::Nl {
                return false;
            }
            if l == Lang::Nl && c == 'j' && i > 0 && w[i - 1] == 'i' {
                return true;
            }
            is_vowel(c)
        })
        .collect();
    let mut breaks: Vec<usize> = Vec::new();
    let mut i = 0;
    // Anfangskonsonanten überspringen
    while i < n && !vowel[i] {
        i += 1;
    }
    while i < n {
        // Ende der Vokalgruppe
        let mut e = i;
        while e < n && vowel[e] {
            e += 1;
        }
        // Hiatus innerhalb der Gruppe (nicht Französisch/Niederländisch)
        if !matches!(l, Lang::Fr | Lang::Nl) {
            for k in i..e.saturating_sub(1) {
                let (a, b) = (w[k], w[k + 1]);
                let weak_accent = |c: char| matches!(c, 'í' | 'ú');
                if (is_strong(a) && is_strong(b)) || (l == Lang::Es || l == Lang::Pt) && (weak_accent(a) || weak_accent(b)) {
                    breaks.push(k + 1);
                }
            }
        }
        // Konsonantengruppe bis zum nächsten Vokal
        let mut f = e;
        while f < n && !vowel[f] {
            f += 1;
        }
        if f >= n {
            break;
        }
        let cl = &w[e..f];
        let k = cl.len();
        if k >= 1 {
            let mut p = 0;
            while p < k {
                let suffix: String = cl[p..].iter().collect();
                let valid = suffix.chars().count() == 1 || onsets(l).contains(&suffix.as_str());
                let sep_ok = p == 0 || {
                    let pair: String = [cl[p - 1], cl[p]].iter().collect();
                    let tri: String = if p >= 2 { [cl[p - 2], cl[p - 1], cl[p]].iter().collect() } else { String::new() };
                    !inseparable(l).contains(&pair.as_str()) && !inseparable(l).contains(&tri.as_str())
                };
                if valid && sep_ok {
                    break;
                }
                p += 1;
            }
            // kein gültiger Anfang gefunden: letzten Konsonanten abtrennen
            let p = if p >= k { k - 1 } else { p };
            breaks.push(e + p);
        }
        i = f;
    }
    breaks.sort_unstable();
    breaks.dedup();
    breaks.into_iter().filter(|&b| b >= left && n - b >= right).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trenne(w: &str, l: Lang) -> String {
        let c: Vec<char> = w.chars().collect();
        let b = hyphenate(&c, l);
        let mut s = String::new();
        for (i, ch) in c.iter().enumerate() {
            if b.contains(&i) {
                s.push('-');
            }
            s.push(*ch);
        }
        s
    }

    #[test]
    fn silbentrennung_regeln() {
        assert_eq!(trenne("construcción", Lang::Es), "cons-truc-ción");
        assert_eq!(trenne("instrumento", Lang::Es), "ins-tru-men-to");
        assert_eq!(trenne("carro", Lang::Es), "ca-rro");
        assert_eq!(trenne("calle", Lang::Es), "ca-lle");
        assert_eq!(trenne("poeta", Lang::Es), "po-e-ta");
        assert_eq!(trenne("montagna", Lang::It), "mon-ta-gna");
        assert_eq!(trenne("pasta", Lang::It), "pa-sta");
        assert_eq!(trenne("bellezza", Lang::It), "bel-lez-za");
        assert_eq!(trenne("exemple", Lang::Fr), "exem-ple");
        assert_eq!(trenne("maintenant", Lang::Fr), "main-te-nant");
        assert_eq!(trenne("obstruction", Lang::Fr), "obs-truc-tion");
        assert_eq!(trenne("boeken", Lang::Nl), "boe-ken");
        assert_eq!(trenne("monster", Lang::Nl), "mon-ster");
        assert_eq!(trenne("filho", Lang::Pt), "fi-lho");
        assert_eq!(trenne("carro", Lang::Pt), "car-ro");
        assert_eq!(trenne("informação", Lang::Pt), "in-for-ma-ção");
    }

    #[test]
    fn trennung_kurze_und_seltsame_woerter() {
        for l in [Lang::Fr, Lang::Es, Lang::It, Lang::Nl, Lang::Pt] {
            for w in ["", "a", "ab", "xyz", "aeiou", "bcdfg", "ñ", "qqqqqqqq", "ääää"] {
                let c: Vec<char> = w.chars().collect();
                for b in hyphenate(&c, l) {
                    assert!(b > 0 && b < c.len());
                }
            }
        }
    }

    #[test]
    fn pruefung_nur_unmoegliches() {
        assert!(known("bonjour", Lang::Fr));
        assert!(known("l'homme", Lang::Fr));
        assert!(known("espectáculo", Lang::Es));
        assert!(known("dell'arte", Lang::It));
        assert!(known("huisdier", Lang::Nl));
        assert!(!known("xqzvbn", Lang::Fr));
        assert!(!known("straße", Lang::Es));
        assert!(!known("asdfghj", Lang::It));
        assert!(!known("niñoo", Lang::Fr));
        assert!(!known("aaaa", Lang::Pt));
    }

    #[test]
    fn grundlisten_geladen() {
        for l in [Lang::Fr, Lang::Es, Lang::It, Lang::Nl, Lang::Pt] {
            assert!(dict(l).spans.len() > 300, "{l:?}");
        }
    }
}
