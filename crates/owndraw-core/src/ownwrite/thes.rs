//! Thesaurus (Synonyme) für Deutsch und Englisch.
//!
//! Daten: `assets/lang/thes-de.txt` und `thes-en.txt` – von OwnDraw selbst geschriebene Synonymlisten der häufigen
//! Wörter (Lizenz wie der Programmcode, Apache-2.0). Fremde Thesauri (z. B. OpenThesaurus, LGPL) sind bewusst
//! nicht eingebettet. Eine Zeile ist eine Bedeutungsgruppe: `Bedeutung | Wort, Wort, …`; der Teil der Bedeutung vor
//! einer Klammer ist selbst ein Wort der Gruppe. Ein Wort kann in mehreren Gruppen stehen (mehrere Bedeutungen).

use super::lang::{apply_case, Lang};
use std::collections::HashMap;
use std::sync::OnceLock;

const DE: &str = include_str!("../../assets/lang/thes-de.txt");
const EN: &str = include_str!("../../assets/lang/thes-en.txt");

/// Eine Bedeutungsgruppe der Antwort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Bedeutungshinweis, z. B. „gehen (abreisen)“.
    pub meaning: String,
    /// Synonyme (ohne das nachgeschlagene Wort).
    pub words: Vec<String>,
}

/// Antwort des Thesaurus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Gefundene Grundform (bei gebeugten Wörtern vom Eingabewort verschieden).
    pub lemma: String,
    pub groups: Vec<Group>,
}

struct Thes {
    groups: Vec<(String, Vec<String>)>,
    index: HashMap<String, Vec<usize>>,
}

fn load(text: &str) -> Thes {
    let mut groups = Vec::new();
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((label, rest)) = line.split_once('|') else { continue };
        let label = label.trim();
        let head = label.split(" (").next().unwrap_or(label).trim();
        let mut words: Vec<String> = vec![head.to_string()];
        for w in rest.split(',') {
            let w = w.trim();
            if !w.is_empty() && !words.iter().any(|x| x == w) {
                words.push(w.to_string());
            }
        }
        let gi = groups.len();
        for w in &words {
            let e = index.entry(w.to_lowercase()).or_default();
            if !e.contains(&gi) {
                e.push(gi);
            }
        }
        groups.push((label.to_string(), words));
    }
    Thes { groups, index }
}

fn thes(l: Lang) -> Option<&'static Thes> {
    static D: OnceLock<Thes> = OnceLock::new();
    static E: OnceLock<Thes> = OnceLock::new();
    match l {
        Lang::De => Some(D.get_or_init(|| load(DE))),
        Lang::En => Some(E.get_or_init(|| load(EN))),
        _ => None,
    }
}

/// Gibt es für die Sprache einen Thesaurus?
pub fn available(l: Lang) -> bool {
    matches!(l, Lang::De | Lang::En)
}

/// Mögliche Grundformen eines gebeugten Wortes (kleingeschrieben), das Wort selbst zuerst.
fn candidates(lc: &str, l: Lang) -> Vec<String> {
    let mut v = vec![lc.to_string()];
    let ends: &[&str] = match l {
        Lang::De => &["en", "er", "es", "em", "e", "n", "s", "st", "t", "te", "ten", "et", "ung"],
        _ => &["ing", "ed", "es", "s", "ly", "er", "est", "d"],
    };
    for e in ends {
        if let Some(st) = lc.strip_suffix(e) {
            if st.chars().count() >= if l == Lang::De { 3 } else { 2 } {
                v.push(st.to_string());
                match l {
                    Lang::De => {
                        v.push(format!("{st}en"));
                        v.push(format!("{st}n"));
                        v.push(format!("{st}e"));
                    }
                    _ => {
                        v.push(format!("{st}e"));
                        // verdoppelter Endkonsonant: „running“ -> „run“
                        let c: Vec<char> = st.chars().collect();
                        if c.len() >= 2 && c[c.len() - 1] == c[c.len() - 2] {
                            v.push(c[..c.len() - 1].iter().collect());
                        }
                        if let Some(y) = st.strip_suffix('i') {
                            v.push(format!("{y}y"));
                        }
                    }
                }
            }
        }
    }
    // Umlaute der Mehrzahl: „Häuser“ -> „Hauser“ ist nicht abbildbar; einfache Rückformung
    if l == Lang::De && lc.chars().any(|c| matches!(c, 'ä' | 'ö' | 'ü')) {
        let back: String = lc.chars().map(|c| match c { 'ä' => 'a', 'ö' => 'o', 'ü' => 'u', x => x }).collect();
        v.push(back);
    }
    v
}

/// Schlägt `word` nach. Gebeugte Formen werden auf eine bekannte Grundform zurückgeführt. `None`, wenn nichts
/// gefunden wurde oder die Sprache keinen Thesaurus hat.
pub fn lookup(word: &str, l: Lang) -> Option<Entry> {
    let t = thes(l)?;
    let lc = word.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    if lc.is_empty() || lc.chars().count() > 60 {
        return None;
    }
    for cand in candidates(&lc, l) {
        let Some(ids) = t.index.get(&cand) else { continue };
        let mut groups = Vec::new();
        let mut lemma = cand.clone();
        for &gi in ids {
            let (label, words) = &t.groups[gi];
            if let Some(w) = words.iter().find(|w| w.to_lowercase() == cand) {
                lemma = w.clone();
            }
            let rest: Vec<String> = words.iter().filter(|w| w.to_lowercase() != cand).cloned().collect();
            if !rest.is_empty() {
                groups.push(Group { meaning: label.clone(), words: rest });
            }
        }
        if !groups.is_empty() {
            return Some(Entry { lemma, groups });
        }
    }
    None
}

/// Passt die Schreibweise eines Synonyms an das ersetzte Wort an: ein großgeschriebenes Synonym (Nomen) bleibt so,
/// sonst übernimmt es Großschreibung oder Großbuchstaben des Originals.
pub fn fit_case(orig: &str, synonym: &str) -> String {
    if synonym.chars().next().is_some_and(|c| c.is_uppercase()) {
        synonym.to_string()
    } else {
        apply_case(orig, synonym)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deutsche_synonyme() {
        let e = lookup("schnell", Lang::De).expect("schnell");
        assert!(e.groups.len() >= 2, "{e:?}");
        assert!(e.groups[0].words.contains(&"rasch".to_string()));
        assert!(!e.groups[0].words.contains(&"schnell".to_string()));
        // Großschreibung des Eingabeworts egal
        assert_eq!(lookup("Schnell", Lang::De), Some(e));
    }

    #[test]
    fn gebeugte_formen() {
        let e = lookup("schnelle", Lang::De).expect("schnelle");
        assert_eq!(e.lemma, "schnell");
        let e = lookup("gehst", Lang::De).expect("gehst");
        assert_eq!(e.lemma, "gehen");
        assert!(lookup("goes", Lang::En).is_some_and(|e| e.lemma == "go"));
        assert!(lookup("running", Lang::En).is_some_and(|e| e.lemma == "run"));
        assert!(lookup("happier", Lang::En).is_some_and(|e| e.lemma == "happy"));
    }

    #[test]
    fn mehrere_bedeutungen_und_fehlende_woerter() {
        let e = lookup("gehen", Lang::De).unwrap();
        assert!(e.groups.len() >= 2);
        assert!(lookup("Xyzzyqwert", Lang::De).is_none());
        assert!(lookup("", Lang::En).is_none());
        assert!(lookup("schnell", Lang::Fr).is_none());
        assert!(!available(Lang::Es) && available(Lang::En));
        assert!(lookup(&"x".repeat(500), Lang::De).is_none());
    }

    #[test]
    fn schreibweise_anpassen() {
        assert_eq!(fit_case("Schnell", "rasch"), "Rasch");
        assert_eq!(fit_case("schnell", "rasch"), "rasch");
        assert_eq!(fit_case("Haus", "Gebäude"), "Gebäude");
        assert_eq!(fit_case("BIG", "large"), "LARGE");
    }

    #[test]
    fn daten_sind_gross_genug() {
        for l in [Lang::De, Lang::En] {
            let t = thes(l).unwrap();
            assert!(t.groups.len() > 250 && t.index.len() > 1200, "{l:?}: {} {}", t.groups.len(), t.index.len());
        }
    }
}
