//! Regelbasierte Grammatik- und Stilprüfung für Deutsch und Englisch.
//!
//! Jede Regel hat eine Kennung ([`RULES`]), einen Namen, eine Erklärung und kann ein-/ausgeschaltet werden
//! ([`set_rule_enabled`]). [`check`] liefert Fundstellen mit Zeichenbereich, Meldung und (meist) einem Korrekturvorschlag.
//! Die Regeln sind Faustregeln: sie sollen auffällige Fehler finden, nicht jeden Satz verstehen.

use super::lang::{apply_case, bump_generation, is_abbrev, satzanfang, Lang};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// Für welche Sprache eine Regel gilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    De,
    En,
    Both,
}

/// Eine Prüfregel.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub id: &'static str,
    /// Kurzer Name für Listen.
    pub name: &'static str,
    pub lang: For,
    /// Erklärung für den Anwender.
    pub explain: &'static str,
    /// Nach Auslieferung eingeschaltet?
    pub default_on: bool,
}

const fn r(id: &'static str, name: &'static str, lang: For, explain: &'static str, default_on: bool) -> Rule {
    Rule { id, name, lang, explain, default_on }
}

/// Alle Regeln.
pub const RULES: &[Rule] = &[
    r("doppeltes-wort", "Doppeltes Wort", For::Both, "Dasselbe Wort steht zweimal hintereinander. Meist ist das ein Tippfehler; das zweite Wort kann gelöscht werden.", true),
    r("doppeltes-leerzeichen", "Doppeltes Leerzeichen", For::Both, "Zwischen zwei Wörtern genügt ein Leerzeichen. Für Abstände verwende Tabulatoren oder Absatzformate.", true),
    r("leerzeichen-vor-satzzeichen", "Leerzeichen vor Satzzeichen", For::Both, "Vor Komma, Punkt, Semikolon, Doppelpunkt, Frage- und Ausrufezeichen steht kein Leerzeichen.", true),
    r("leerzeichen-nach-satzzeichen", "Leerzeichen nach Satzzeichen fehlt", For::Both, "Nach Komma, Semikolon, Doppelpunkt, Frage- und Ausrufezeichen und nach dem Satzpunkt folgt ein Leerzeichen.", true),
    r("satzanfang-klein", "Kleiner Satzanfang", For::Both, "Ein neuer Satz beginnt mit einem Großbuchstaben.", true),
    r("komma-dass", "Komma vor „dass“", For::De, "Vor „dass“ steht ein Komma, weil es einen Nebensatz einleitet.", true),
    r("komma-weil", "Komma vor „weil“", For::De, "Vor „weil“ steht ein Komma, weil es einen Nebensatz einleitet.", true),
    r("komma-obwohl", "Komma vor „obwohl“", For::De, "Vor „obwohl“ steht ein Komma, weil es einen Nebensatz einleitet.", true),
    r("komma-aber", "Komma vor „aber“", For::De, "Vor „aber“ steht ein Komma, wenn es zwei Hauptsätze verbindet.", true),
    r("das-statt-dass", "„das“ statt „dass“", For::De, "Nach Verben des Denkens und Sagens leitet „dass“ (mit Doppel-s) den Nebensatz ein. „das“ ersetzt sich nicht durch „dies“ oder „welches“ – im Zweifel diese Ersatzprobe machen.", true),
    r("dass-statt-das", "„dass“ statt „das“", For::De, "„das“ ist hier Artikel oder Pronomen (Ersatzprobe: „dieses“ oder „welches“). Die Konjunktion „dass“ passt nicht.", true),
    r("seit-statt-seid", "„seit“ statt „seid“", For::De, "„seid“ ist die Form von „sein“ (ihr seid). Die Präposition „seit“ gibt einen Zeitpunkt oder eine Zeitdauer an.", true),
    r("seid-statt-seit", "„seid“ statt „seit“", For::De, "„seit“ gibt einen Zeitpunkt oder eine Zeitdauer an („seit gestern“). „seid“ ist die Form von „sein“.", true),
    r("wieder-statt-wider", "„wieder“ statt „wider“", For::De, "„wider“ bedeutet „gegen“ (Widerstand, widersprechen, wider besseres Wissen). „wieder“ bedeutet „noch einmal“.", true),
    r("wider-statt-wieder", "„wider“ statt „wieder“", For::De, "„wieder“ bedeutet „noch einmal“ (wiederholen, wiedersehen, wiederum). „wider“ bedeutet „gegen“.", true),
    r("anf-gerade", "Gerade Anführungszeichen", For::Both, "Gerade Anführungszeichen (\") gehören in Schreibmaschinentext. Im Textdokument stehen typografische Anführungszeichen.", true),
    r("anf-de", "Anführungszeichen (deutsch)", For::De, "Deutsche Anführungszeichen öffnen unten („) und schließen oben (“).", true),
    r("anf-en", "Anführungszeichen (englisch)", For::En, "Englische Anführungszeichen öffnen oben (“) und schließen oben (”).", true),
    r("a-statt-an", "„a“ statt „an“", For::En, "Vor einem Vokallaut steht „an“ (an apple, an hour), vor einem Konsonantenlaut „a“.", true),
    r("an-statt-a", "„an“ statt „a“", For::En, "Vor einem Konsonantenlaut steht „a“ (a university, a book), vor einem Vokallaut „an“.", true),
    r("its-zu-it-s", "„its“ statt „it's“", For::En, "„it's“ ist die Kurzform von „it is“ oder „it has“. „its“ ist das besitzanzeigende Wort (its color).", true),
    r("it-s-zu-its", "„it's“ statt „its“", For::En, "„its“ ohne Apostroph zeigt Besitz an (its color). „it's“ bedeutet „it is“ oder „it has“.", true),
    r("doppelpunkt-gross", "Kleinschreibung nach Doppelpunkt", For::De, "Nach einem Doppelpunkt schreibt man groß weiter, wenn ein vollständiger Satz folgt.", true),
    r("zahl-einheit", "Zahl und Einheit ohne Abstand", For::Both, "Zwischen Zahl und Maßeinheit steht ein (geschütztes) Leerzeichen: 5 kg, 20 °C, 100 %.", true),
    r("wort-folgesatz", "Wortwiederholung in Folgesätzen", For::Both, "Zwei aufeinanderfolgende Sätze beginnen mit demselben Wort, oder ein langes Wort kommt in beiden Sätzen vor. Das ist ein Stilhinweis.", false),
    r("mehrfach-satzzeichen", "Mehrfache Satzzeichen", For::Both, "Zeichen wie „,,“, „!!“, „??“ oder „..“ sind meist Tippfehler. Ein Auslassungszeichen besteht aus drei Punkten.", true),
    r("gedankenstrich", "Bindestrich als Gedankenstrich", For::Both, "Ein Gedankenstrich ist länger als ein Bindestrich (–). Der kurze Strich mit Leerzeichen drumherum ist falsch.", true),
    r("leerzeichen-klammer", "Leerzeichen an Klammern", For::Both, "Nach der öffnenden und vor der schließenden Klammer steht kein Leerzeichen.", true),
    r("i-gross", "„i“ klein geschrieben", For::En, "Das englische Pronomen „I“ wird immer großgeschrieben.", true),
];

/// Regel zu einer Kennung.
pub fn rule(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == id)
}

/// Gilt die Regel für die Sprache?
pub fn applies(r: &Rule, l: Lang) -> bool {
    matches!((r.lang, l), (For::Both, Lang::De | Lang::En) | (For::De, Lang::De) | (For::En, Lang::En))
}

// ---------------------------------------------------------------- Einstellungen

fn off_cell() -> &'static Mutex<Option<HashSet<String>>> {
    static C: OnceLock<Mutex<Option<HashSet<String>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn enabled_flag() -> &'static Mutex<bool> {
    static C: OnceLock<Mutex<bool>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(true))
}

/// Ausgeschaltete Regeln (Vorgabe: die mit `default_on == false`).
pub fn disabled_rules() -> HashSet<String> {
    let g = off_cell().lock().unwrap_or_else(|e| e.into_inner());
    match &*g {
        Some(s) => s.clone(),
        None => RULES.iter().filter(|r| !r.default_on).map(|r| r.id.to_string()).collect(),
    }
}

/// Ausgeschaltete Regeln setzen (z. B. beim Laden der Einstellungen).
pub fn set_disabled_rules(v: impl IntoIterator<Item = String>) {
    *off_cell().lock().unwrap_or_else(|e| e.into_inner()) = Some(v.into_iter().collect());
    bump_generation();
}

/// Regel ein- oder ausschalten.
pub fn set_rule_enabled(id: &str, on: bool) {
    let mut s = disabled_rules();
    if on {
        s.remove(id);
    } else {
        s.insert(id.to_string());
    }
    *off_cell().lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    bump_generation();
}

/// Ist die Regel eingeschaltet?
pub fn rule_enabled(id: &str) -> bool {
    !disabled_rules().contains(id)
}

/// Grammatikprüfung insgesamt ein-/ausschalten.
pub fn set_enabled(on: bool) {
    *enabled_flag().lock().unwrap_or_else(|e| e.into_inner()) = on;
    bump_generation();
}

/// Ist die Grammatikprüfung insgesamt eingeschaltet?
pub fn enabled() -> bool {
    *enabled_flag().lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- Ergebnis

/// Korrektur: Zeichen `start..end` durch `text` ersetzen (`start == end` fügt ein).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// Eine Fundstelle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Zu unterstreichender Bereich (Zeichen, Ende ausgeschlossen).
    pub start: usize,
    pub end: usize,
    pub rule: &'static str,
    pub msg: String,
    pub fix: Option<Fix>,
}

impl Issue {
    /// Kurzer Vorschlagstext für Menüs („Zu ‚dass‘ ändern“).
    pub fn suggestion(&self, text: &str) -> Option<String> {
        let f = self.fix.as_ref()?;
        let c: Vec<char> = text.chars().collect();
        let (a, b) = (f.start.min(c.len()), f.end.min(c.len()));
        if f.text.is_empty() {
            let gone: String = c[a..b].iter().collect();
            return Some(format!("„{}“ löschen", gone.trim()));
        }
        if a == b {
            return Some(format!("„{}“ einfügen", f.text.replace('\u{a0}', " ")));
        }
        Some(format!("Zu „{}“ ändern", f.text))
    }
}

/// Wendet eine Korrektur auf einen Text an.
pub fn apply_fix(text: &str, f: &Fix) -> String {
    let c: Vec<char> = text.chars().collect();
    let (a, b) = (f.start.min(c.len()), f.end.min(c.len()).max(f.start.min(c.len())));
    let mut s: String = c[..a].iter().collect();
    s.push_str(&f.text);
    s.extend(c[b..].iter());
    s
}

// ---------------------------------------------------------------- Prüfung

struct Tok {
    s: usize,
    e: usize,
    /// Wort, wie geschrieben (mit Apostroph „’“ als „'“).
    w: String,
    lc: String,
}

fn tokens(c: &[char]) -> Vec<Tok> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_alphanumeric() {
            i += 1;
            continue;
        }
        let mut k = i;
        while k < c.len() {
            let join = matches!(c[k], '\'' | '\u{2019}' | '-') && k > i && k + 1 < c.len() && c[k - 1].is_alphanumeric() && c[k + 1].is_alphanumeric();
            if c[k].is_alphanumeric() || join {
                k += 1;
            } else {
                break;
            }
        }
        let w: String = c[i..k].iter().map(|&ch| if ch == '\u{2019}' { '\'' } else { ch }).collect();
        let lc = w.to_lowercase();
        v.push(Tok { s: i, e: k, w, lc });
        i = k;
    }
    v
}

struct Cx<'a> {
    c: &'a [char],
    t: Vec<Tok>,
    lang: Lang,
    /// Bereiche (URLs, E-Mail-Adressen), die nicht geprüft werden.
    skip: Vec<(usize, usize)>,
    out: Vec<Issue>,
    off: &'a HashSet<String>,
}

impl Cx<'_> {
    fn skipped(&self, i: usize) -> bool {
        self.skip.iter().any(|&(a, b)| i >= a && i < b)
    }

    fn on(&self, id: &str) -> bool {
        !self.off.contains(id) && rule(id).is_some_and(|r| applies(r, self.lang))
    }

    fn add(&mut self, id: &'static str, start: usize, end: usize, msg: impl Into<String>, fix: Option<Fix>) {
        if self.on(id) && !self.skipped(start) {
            self.out.push(Issue { start, end, rule: id, msg: msg.into(), fix });
        }
    }

    fn ch(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }

    /// Index des letzten Nicht-Leerzeichens vor `i`.
    fn prev_nonspace(&self, i: usize) -> Option<usize> {
        (0..i.min(self.c.len())).rev().find(|&k| !self.c[k].is_whitespace())
    }

    /// Das Wort, das unmittelbar (nur durch Leerraum getrennt) vor Wort `k` steht.
    fn prev_tok(&self, k: usize) -> Option<&Tok> {
        let p = k.checked_sub(1)?;
        let (a, b) = (&self.t[p], &self.t[k]);
        self.c[a.e..b.s].iter().all(|c| c.is_whitespace()).then_some(a)
    }

    fn next_tok(&self, k: usize) -> Option<&Tok> {
        let b = self.t.get(k + 1)?;
        self.c[self.t[k].e..b.s].iter().all(|c| c.is_whitespace()).then_some(b)
    }
}

/// Prüft einen Absatz. `off` = ausgeschaltete Regeln. Andere Sprachen als Deutsch/Englisch liefern nichts.
pub fn check_with(text: &str, lang: Lang, off: &HashSet<String>) -> Vec<Issue> {
    if !matches!(lang, Lang::De | Lang::En) || text.chars().count() > 20_000 {
        return Vec::new();
    }
    let c: Vec<char> = text.chars().collect();
    // URLs und E-Mail-Adressen auslassen
    let mut skip = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut e = i;
        while e < c.len() && !c[e].is_whitespace() {
            e += 1;
        }
        let chunk: String = c[i..e].iter().collect();
        if chunk.contains('@') || chunk.contains("://") || chunk.starts_with("www.") {
            skip.push((i, e));
        }
        i = e;
    }
    let mut cx = Cx { t: tokens(&c), c: &c, lang, skip, out: Vec::new(), off };
    spaces_and_punct(&mut cx);
    words(&mut cx);
    if lang == Lang::De {
        german(&mut cx);
    } else {
        english(&mut cx);
    }
    quotes(&mut cx);
    units(&mut cx);
    repeats(&mut cx);
    let mut out = cx.out;
    out.sort_by_key(|x| (x.start, x.end));
    out
}

/// Prüft einen Absatz mit den aktuellen Einstellungen ([`enabled`], [`disabled_rules`]).
pub fn check(text: &str, lang: Lang) -> Vec<Issue> {
    if !enabled() {
        return Vec::new();
    }
    check_with(text, lang, &disabled_rules())
}

fn del(a: usize, b: usize) -> Option<Fix> {
    Some(Fix { start: a, end: b, text: String::new() })
}

fn repl(a: usize, b: usize, t: &str) -> Option<Fix> {
    Some(Fix { start: a, end: b, text: t.to_string() })
}

/// Leerzeichen und Satzzeichen.
fn spaces_and_punct(cx: &mut Cx) {
    let c = cx.c;
    let n = c.len();
    let mut i = 0;
    while i < n {
        // doppelte Leerzeichen
        if c[i] == ' ' {
            let mut e = i;
            while e < n && c[e] == ' ' {
                e += 1;
            }
            if e - i >= 2 && i > 0 && !c[i - 1].is_whitespace() && e < n && !c[e].is_whitespace() {
                cx.add("doppeltes-leerzeichen", i + 1, e, "Mehrere Leerzeichen hintereinander", del(i + 1, e));
            }
            i = e;
            continue;
        }
        let ch = c[i];
        // Leerzeichen vor Satzzeichen
        if matches!(ch, ',' | ';' | ':' | '!' | '?' | '.') && i >= 2 && c[i - 1] == ' ' && !c[i - 2].is_whitespace() && !matches!(c[i - 2], '(' | '[' | '„' | '“' | '"') {
            let dots = ch == '.' && (c.get(i + 1) == Some(&'.') || c[i - 2] == '.');
            let emoticon = ch == ':' && c.get(i + 1).is_some_and(|x| matches!(x, ')' | '(' | 'D' | 'P' | '-' | '/'));
            if !dots && !emoticon {
                cx.add("leerzeichen-vor-satzzeichen", i - 1, i + 1, format!("Leerzeichen vor „{ch}“"), del(i - 1, i));
            }
        }
        // fehlendes Leerzeichen nach Satzzeichen
        if i > 0 && c[i - 1].is_alphabetic() {
            if let Some(&nx) = c.get(i + 1) {
                let chunk_has = |p: &dyn Fn(char) -> bool| {
                    let mut a = i;
                    while a > 0 && !c[a - 1].is_whitespace() {
                        a -= 1;
                    }
                    let mut b = i + 1;
                    while b < n && !c[b].is_whitespace() {
                        b += 1;
                    }
                    c[a..b].iter().any(|&x| p(x))
                };
                if matches!(ch, ',' | ';' | '!' | '?') && nx.is_alphabetic() && !chunk_has(&|x| matches!(x, '@' | '/' | '=' | '&' | '_' | '\\')) {
                    cx.add("leerzeichen-nach-satzzeichen", i, i + 1, format!("Nach „{ch}“ fehlt ein Leerzeichen"), repl(i + 1, i + 1, " "));
                } else if ch == ':' && nx.is_alphabetic() && i >= 3 && !chunk_has(&|x| matches!(x, '@' | '/' | '=' | '&' | '_' | '\\' | '.' | ':')) && c[i - 1].is_lowercase() {
                    cx.add("leerzeichen-nach-satzzeichen", i, i + 1, "Nach „:“ fehlt ein Leerzeichen", repl(i + 1, i + 1, " "));
                } else if ch == '.' && nx.is_uppercase() && i >= 3 && !chunk_has(&|x| matches!(x, '@' | '/' | '=' | '&' | '_' | '\\')) {
                    // Satzpunkt ohne Leerzeichen („Ende.Neuer“): nur bei Wort mit >= 3 Buchstaben, keine Abkürzung
                    let mut a = i;
                    while a > 0 && c[a - 1].is_alphabetic() {
                        a -= 1;
                    }
                    let word: String = c[a..i].iter().collect::<String>().to_lowercase();
                    let dots = c[a..i].iter().all(|x| x.is_alphabetic()) && (a == 0 || c[a - 1] != '.');
                    if word.chars().count() >= 3 && !is_abbrev(&word) && dots && !c[i + 1..].iter().take_while(|x| !x.is_whitespace()).any(|&x| x == '.') {
                        cx.add("leerzeichen-nach-satzzeichen", i, i + 1, "Nach dem Satzpunkt fehlt ein Leerzeichen", repl(i + 1, i + 1, " "));
                    }
                }
            }
        }
        // mehrfache Satzzeichen
        if matches!(ch, ',' | '!' | '?' | ';' | ':') && c.get(i + 1) == Some(&ch) && (i == 0 || c[i - 1] != ch) {
            let mut e = i;
            while e < n && c[e] == ch {
                e += 1;
            }
            cx.add("mehrfach-satzzeichen", i, e, format!("Mehrfaches „{ch}“"), del(i + 1, e));
        }
        if ch == '.' && c.get(i + 1) == Some(&'.') && (i == 0 || c[i - 1] != '.') {
            let mut e = i;
            while e < n && c[e] == '.' {
                e += 1;
            }
            if e - i == 2 || e - i > 3 {
                cx.add("mehrfach-satzzeichen", i, e, "Auslassungspunkte bestehen aus drei Punkten", repl(i, e, "…"));
            }
        }
        // Klammern
        if matches!(ch, '(' | '[') && c.get(i + 1) == Some(&' ') && c.get(i + 2).is_some_and(|x| !x.is_whitespace()) {
            cx.add("leerzeichen-klammer", i + 1, i + 2, "Leerzeichen nach der öffnenden Klammer", del(i + 1, i + 2));
        }
        if matches!(ch, ')' | ']') && i >= 2 && c[i - 1] == ' ' && !c[i - 2].is_whitespace() {
            cx.add("leerzeichen-klammer", i - 1, i, "Leerzeichen vor der schließenden Klammer", del(i - 1, i));
        }
        // Bindestrich als Gedankenstrich
        if ch == '-' && i >= 2 && c[i - 1] == ' ' && c.get(i + 1) == Some(&' ') && !c[i - 2].is_whitespace() && c.get(i + 2).is_some_and(|x| !x.is_whitespace()) {
            cx.add("gedankenstrich", i, i + 1, "Gedankenstrich statt Bindestrich", repl(i, i + 1, "–"));
        }
        i += 1;
    }
}

/// Wortbezogene Regeln beider Sprachen: doppelte Wörter, Satzanfang.
fn words(cx: &mut Cx) {
    for k in 0..cx.t.len() {
        let (s, e, lc, w) = (cx.t[k].s, cx.t[k].e, cx.t[k].lc.clone(), cx.t[k].w.clone());
        // doppeltes Wort
        if let Some(p) = cx.prev_tok(k) {
            let ok_double = cx.lang == Lang::En && matches!(lc.as_str(), "had" | "that");
            if p.lc == lc && lc.chars().count() >= 2 && lc.chars().all(|x| x.is_alphabetic()) && !ok_double {
                let a = p.e;
                cx.add("doppeltes-wort", s, e, format!("Das Wort „{w}“ steht doppelt"), del(a, e));
            }
        }
        // kleiner Satzanfang (nicht am Absatzanfang)
        let first = w.chars().next().unwrap_or(' ');
        if first.is_lowercase() && w.chars().count() >= 2 && w.chars().all(|x| x.is_alphabetic()) && s > 0 && cx.prev_nonspace(s).is_some() && satzanfang(cx.c, s, &[]) {
            // Aufzählungen „a) …“ und Kürzel nicht melden
            let big: String = w.chars().next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
            cx.add("satzanfang-klein", s, e, "Satzanfang klein geschrieben", repl(s, s + 1, &big));
        }
    }
}

fn prev_char_sentence_end(cx: &Cx, s: usize) -> bool {
    match cx.prev_nonspace(s) {
        None => true,
        Some(p) => matches!(cx.c[p], '.' | '!' | '?' | ':' | ';' | '(' | '–' | '—' | '"' | '„' | '“' | '»' | '«' | '…'),
    }
}

/// Wortlisten, nach denen „dass/weil/obwohl“ kein eigenes Komma verlangt.
const NO_COMMA_DASS: &[&str] = &["und", "oder", "sowie", "bzw", "beziehungsweise", "ohne", "statt", "anstatt", "als", "bis", "außer", "so", "auf", "nur", "selbst", "sondern", "denn", "aber", "doch", "dass", "wenn", "ob", "wie"];
const NO_COMMA_WEIL: &[&str] = &["und", "oder", "nur", "auch", "gerade", "schon", "allein", "besonders", "sowie", "bzw", "vor", "aber", "sondern", "denn", "doch"];
const NO_COMMA_OBWOHL: &[&str] = &["und", "oder", "auch", "sowie", "bzw", "sondern", "denn", "aber", "doch"];
const THINK: &[&str] = &[
    "glaube", "denke", "hoffe", "weiß", "wusste", "sage", "sagte", "meine", "meinte", "finde", "fand", "dachte", "glaubte", "hoffte", "behaupte", "behauptet", "behauptete", "schade", "klar", "sicher", "bekannt", "wichtig", "richtig", "gut", "schön", "traurig", "froh", "möglich", "wahr", "offensichtlich", "bedauere", "freue", "fürchte", "vermute", "annehme", "höre", "hörte", "sehe", "merke", "merkte", "scheint", "stimmt", "wünsche", "wünschte", "selbstverständlich", "unbestritten", "erwarte", "erwartete", "versprach", "verspreche", "überzeugt", "erkannt", "bemerkte",
];
const PRON: &[&str] = &["ich", "du", "er", "sie", "es", "wir", "ihr", "man"];
const NOUN_START: &[&str] = &["ich", "du", "er", "sie", "es", "wir", "ihr", "man", "sich", "ein", "eine", "der", "die", "dort", "hier", "alle", "kein", "keine", "nicht", "jetzt", "heute", "morgen", "gestern", "wirklich", "niemand", "jeder"];

/// Regeln für Deutsch.
fn german(cx: &mut Cx) {
    for k in 0..cx.t.len() {
        let (s, e, lc) = (cx.t[k].s, cx.t[k].e, cx.t[k].lc.clone());
        let after_sent_end = prev_char_sentence_end(cx, s);
        let prev_lc = cx.prev_tok(k).map(|p| p.lc.clone());
        let prev_comma = cx.prev_nonspace(s).is_some_and(|p| cx.c[p] == ',');
        let prev_end = cx.prev_tok(k).map(|p| p.e);
        // Komma vor Nebensatz
        let (id, skip_set): (&'static str, &[&str]) = match lc.as_str() {
            "dass" => ("komma-dass", NO_COMMA_DASS),
            "weil" => ("komma-weil", NO_COMMA_WEIL),
            "obwohl" => ("komma-obwohl", NO_COMMA_OBWOHL),
            "aber" => ("komma-aber", &["und", "oder", "doch", "sondern", "ja", "nur", "nun", "wenn", "dann", "jedoch", "sowie"]),
            _ => ("", &[]),
        };
        if !id.is_empty() && !after_sent_end && !prev_comma {
            if let (Some(pl), Some(pe)) = (&prev_lc, prev_end) {
                let nx_ok = lc != "aber" || cx.next_tok(k).is_some_and(|n| PRON.contains(&n.lc.as_str()));
                let orig_lower = cx.c[s].is_lowercase();
                if !skip_set.contains(&pl.as_str()) && nx_ok && orig_lower && cx.c[pe - 1].is_alphanumeric() {
                    let w = cx.t[k].w.clone();
                    cx.add(id, s, e, format!("Vor „{w}“ fehlt ein Komma"), repl(pe, pe, ","));
                }
            }
        }
        // das / dass
        if lc == "das" && prev_comma {
            let before = cx.prev_nonspace(s).and_then(|p| cx.t.iter().rev().find(|t| t.e == p).map(|t| t.lc.clone()));
            let next = cx.next_tok(k).map(|n| n.lc.clone());
            if let (Some(b), Some(nx)) = (before, next) {
                if THINK.contains(&b.as_str()) && NOUN_START.contains(&nx.as_str()) {
                    cx.add("das-statt-dass", s, e, "„dass“ mit Doppel-s: Die Konjunktion leitet hier einen Nebensatz ein", repl(s, e, "dass"));
                }
            }
        }
        if lc == "dass" {
            let next = cx.next_tok(k).map(|n| (n.w.clone(), n.lc.clone()));
            let next2 = cx.t.get(k + 2).map(|n| n.lc.clone());
            let cap = |w: &str| w.chars().next().is_some_and(|x| x.is_uppercase());
            let fix_case = if cx.c[s].is_uppercase() { "Das" } else { "das" };
            if let Some((nw, nlc)) = &next {
                let prep = matches!(prev_lc.as_deref(), Some("in" | "an" | "mit" | "aus" | "bei" | "von" | "zu" | "für" | "durch" | "über" | "unter" | "nach" | "vor" | "gegen"));
                let start_noun = after_sent_end && cap(nw) && matches!(next2.as_deref(), Some("ist" | "war" | "hat" | "wird" | "sind" | "gibt" | "wurde" | "kann" | "muss"));
                if (prep && cap(nw) && !PRON.contains(&nlc.as_str())) || start_noun {
                    cx.add("dass-statt-das", s, e, "„das“ mit einem s: hier Artikel oder Pronomen, nicht die Konjunktion", repl(s, e, fix_case));
                }
            }
        }
        // seid / seit
        if lc == "seid" {
            const ZEIT: &[&str] = &["gestern", "langem", "kurzem", "einem", "einer", "einiger", "jahren", "monaten", "wochen", "tagen", "stunden", "jahr", "monat", "woche", "tag", "beginn", "damals", "dem", "wann", "heute", "montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag", "sonntag", "längerem", "ewigkeiten", "geraumer", "mehreren", "zwei", "drei", "vier", "fünf", "zehn", "etwa", "fast"];
            if cx.next_tok(k).is_some_and(|n| ZEIT.contains(&n.lc.as_str()) || n.lc.chars().all(|x| x.is_ascii_digit())) {
                let to = if cx.c[s].is_uppercase() { "Seit" } else { "seit" };
                cx.add("seid-statt-seit", s, e, "„seit“ (Zeitangabe) wird mit t geschrieben", repl(s, e, to));
            }
        }
        if lc == "seit" && cx.next_tok(k).is_some_and(|n| n.lc == "ihr") {
            // Frage „Seit ihr bereit?“: der Satz endet mit Fragezeichen
            let mut j = e;
            while j < cx.c.len() && !matches!(cx.c[j], '.' | '!' | '?') {
                j += 1;
            }
            let question = cx.c.get(j) == Some(&'?');
            let third = cx.t.get(k + 2).map(|n| n.lc.clone());
            let possessive = third.as_deref().is_some_and(|x| matches!(x, "mann" | "frau" | "kind" | "kinder" | "sohn" | "tochter" | "vater" | "mutter" | "bruder" | "schwester" | "freund" | "leben" | "tod" | "haus" | "buch" | "auto"));
            if question && !possessive && (after_sent_end || prev_comma || matches!(prev_lc.as_deref(), Some("wo" | "wann" | "warum" | "wie" | "wer" | "was" | "ob"))) {
                let to = if cx.c[s].is_uppercase() { "Seid" } else { "seid" };
                cx.add("seit-statt-seid", s, e, "„seid“ (Form von „sein“) wird mit d geschrieben", repl(s, e, to));
            }
        }
        // wider / wieder
        wider_wieder(cx, k, &lc);
        // Doppelpunkt: Satz danach groß
        if cx.c[s].is_lowercase() && PRON.contains(&lc.as_str()) && s > 0 && cx.next_tok(k).is_some() {
            if let Some(p) = cx.prev_nonspace(s) {
                if cx.c[p] == ':' && p > 0 && cx.c[p - 1].is_alphabetic() && s > p + 1 {
                    let big: String = cx.c[s].to_uppercase().collect();
                    cx.add("doppelpunkt-gross", s, e, "Nach dem Doppelpunkt beginnt ein ganzer Satz: groß weiterschreiben", repl(s, s + 1, &big));
                }
            }
        }
    }
}

const WIEDER_FALSCH: &[(&str, &str)] = &[
    ("wiedersprech", "widersprech"), ("wiedersproch", "widersproch"), ("wiederspruch", "widerspruch"), ("wiederspräch", "widerspräch"), ("wiederstand", "widerstand"), ("wiederstehen", "widerstehen"), ("wiederlich", "widerlich"), ("wiederlegen", "widerlegen"), ("wiederruf", "widerruf"), ("wiederspenstig", "widerspenstig"), ("wiederrechtlich", "widerrechtlich"), ("wiederwillig", "widerwillig"), ("wiederwärtig", "widerwärtig"), ("wiederspiegel", "widerspiegel"), ("wiedersetz", "widersetz"), ("wiederfahr", "widerfahr"), ("wiederhall", "widerhall"),
];
const WIDER_FALSCH: &[(&str, &str)] = &[
    ("widerhol", "wiederhol"), ("widersehen", "wiedersehen"), ("widerum", "wiederum"), ("widerkomm", "wiederkomm"), ("widerkehr", "wiederkehr"), ("widerfind", "wiederfind"), ("widergeb", "wiedergeb"), ("widergabe", "wiedergabe"), ("widerherstell", "wiederherstell"), ("widerverwert", "wiederverwert"), ("widerbeleb", "wiederbeleb"), ("widerwahl", "wiederwahl"), ("widereröffn", "wiedereröffn"), ("widereinführ", "wiedereinführ"), ("widerauf", "wiederauf"), ("widererkenn", "wiedererkenn"), ("widergutmach", "wiedergutmach"),
];

fn wider_wieder(cx: &mut Cx, k: usize, lc: &str) {
    let (s, e) = (cx.t[k].s, cx.t[k].e);
    let w = cx.t[k].w.clone();
    for (table, id) in [(WIEDER_FALSCH, "wieder-statt-wider"), (WIDER_FALSCH, "wider-statt-wieder")] {
        for (bad, good) in table {
            if lc.starts_with(bad) {
                let rest: String = w.chars().skip(bad.chars().count()).collect();
                let fixed = apply_case(&w, &format!("{good}{rest}"));
                let fixed = if w.chars().all(|c| !c.is_lowercase()) { fixed } else { fixed };
                cx.add(id, s, e, format!("Richtig: „{fixed}“"), repl(s, e, &fixed));
                return;
            }
        }
    }
    // „wieder besseres Wissen“, „wieder Willen“, „wieder Erwarten“
    if lc == "wieder" {
        let two: Vec<String> = [1, 2].iter().filter_map(|d| cx.t.get(k + d).map(|t| t.lc.clone())).collect();
        let hit = (two.first().map(String::as_str) == Some("besseres") && two.get(1).map(String::as_str) == Some("wissen")) || matches!(two.first().map(String::as_str), Some("willen" | "erwarten"));
        if hit {
            let to = apply_case(&w, "wider");
            cx.add("wieder-statt-wider", s, e, "„wider“ (gegen) wird ohne „ie“ geschrieben", repl(s, e, &to));
        }
    }
}

const ITS_AFTER: &[&str] = &["a", "an", "the", "been", "not", "going", "very", "so", "too", "just", "also", "only", "still", "always", "never", "now", "getting", "being", "because", "raining", "snowing", "like"];
const ITS_POSS: &[&str] = &["own", "name", "color", "colour", "size", "shape", "purpose", "value", "owner", "way", "place", "position", "head", "tail", "wings", "surface", "price", "weight", "length", "role", "content", "contents", "meaning", "history", "kind", "life", "population"];

/// Klingt der Anfang des Wortes wie ein Vokal?
fn vowel_sound(w: &str) -> bool {
    let lw = w.to_lowercase();
    let letters: Vec<char> = w.chars().filter(|c| c.is_alphabetic()).collect();
    // Abkürzungen werden buchstabiert: an FBI, a UFO
    if letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()) {
        return letters.first().is_some_and(|c| "AEFHILMNORSX".contains(*c));
    }
    const CONS: &[&str] = &["unit", "unite", "unique", "union", "unicorn", "uniform", "unify", "unified", "universe", "universal", "universit", "unison", "unisex", "unilateral", "use", "usual", "usu", "util", "utop", "ubiq", "euro", "eu", "one", "once", "ewe", "ukrain", "ukule", "uran"];
    const VOW: &[&str] = &["hour", "honest", "honor", "honour", "heir", "unin", "unim", "unid"];
    if VOW.iter().any(|p| lw.starts_with(p)) {
        return true;
    }
    if CONS.iter().any(|p| lw.starts_with(p)) {
        return false;
    }
    lw.chars().next().is_some_and(|c| "aeiou".contains(c))
}

/// Regeln für Englisch.
fn english(cx: &mut Cx) {
    for k in 0..cx.t.len() {
        let (s, e, lc, w) = (cx.t[k].s, cx.t[k].e, cx.t[k].lc.clone(), cx.t[k].w.clone());
        // a / an
        if matches!(lc.as_str(), "a" | "an") && cx.ch(e) != Some(')') && cx.ch(e) != Some('.') {
            let upper = w == "A" || w == "An";
            let at_start = prev_char_sentence_end(cx, s);
            if let Some(nx) = cx.next_tok(k) {
                let starts_letter = nx.w.chars().next().is_some_and(|c| c.is_alphabetic());
                if starts_letter && (!upper || at_start || lc == "an") && !(w == "A" && !at_start) {
                    let vs = vowel_sound(&nx.w);
                    if lc == "a" && vs {
                        let to = if upper { "An" } else { "an" };
                        cx.add("a-statt-an", s, e, format!("Vor „{}“ steht „an“", nx.w), repl(s, e, to));
                    } else if lc == "an" && !vs {
                        let to = if upper { "A" } else { "a" };
                        cx.add("an-statt-a", s, e, format!("Vor „{}“ steht „a“", nx.w), repl(s, e, to));
                    }
                }
            }
        }
        // its / it's
        if lc == "its" {
            if cx.next_tok(k).is_some_and(|n| ITS_AFTER.contains(&n.lc.as_str())) {
                let to = if cx.c[s].is_uppercase() { "It's" } else { "it's" };
                cx.add("its-zu-it-s", s, e, "„it's“ (it is) mit Apostroph", repl(s, e, to));
            }
        } else if lc == "it's" && cx.next_tok(k).is_some_and(|n| ITS_POSS.contains(&n.lc.as_str())) {
            let to = if cx.c[s].is_uppercase() { "Its" } else { "its" };
            cx.add("it-s-zu-its", s, e, "Besitz: „its“ ohne Apostroph", repl(s, e, to));
        }
        // i -> I
        if w == "i" || (w.starts_with("i'") && w.chars().count() <= 4) {
            cx.add("i-gross", s, s + 1, "„I“ wird großgeschrieben", repl(s, s + 1, "I"));
        }
    }
}

/// Anführungszeichen.
fn quotes(cx: &mut Cx) {
    let c = cx.c;
    let de = cx.lang == Lang::De;
    let (open, close) = if de { ('„', '“') } else { ('“', '”') };
    for i in 0..c.len() {
        let ch = c[i];
        if !matches!(ch, '"' | '“' | '”' | '„') {
            continue;
        }
        // Zollzeichen: 5" ohne Wort danach
        if ch == '"' && i > 0 && c[i - 1].is_ascii_digit() && !c.get(i + 1).is_some_and(|x| x.is_alphabetic()) {
            continue;
        }
        let is_open = i == 0 || c[i - 1].is_whitespace() || matches!(c[i - 1], '(' | '[' | '{' | '–' | '—' | '/' | '„' | '»' | '‚');
        let want = if is_open { open } else { close };
        if ch == '"' {
            cx.add("anf-gerade", i, i + 1, "Gerades Anführungszeichen", repl(i, i + 1, &want.to_string()));
        } else if ch != want {
            let id = if de { "anf-de" } else { "anf-en" };
            let msg = if de { "Deutsche Anführungszeichen: unten öffnen, oben schließen" } else { "Englische Anführungszeichen: oben öffnen und oben schließen" };
            cx.add(id, i, i + 1, msg, repl(i, i + 1, &want.to_string()));
        }
    }
}

const UNITS: &[&str] = &["kg", "g", "mg", "t", "km", "m", "cm", "mm", "l", "ml", "dl", "h", "min", "s", "kb", "mb", "gb", "tb", "khz", "mhz", "ghz", "hz", "kw", "mw", "kwh", "w", "v", "ha", "km/h", "m²", "m³", "cm²", "mm²", "mph", "lb", "oz", "ft", "kcal"];

/// Zahl und Einheit.
fn units(cx: &mut Cx) {
    let c = cx.c;
    let n = c.len();
    let mut i = 0;
    while i < n {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let st = i;
        while i < n && (c[i].is_ascii_digit() || (matches!(c[i], '.' | ',') && c.get(i + 1).is_some_and(|x| x.is_ascii_digit()))) {
            i += 1;
        }
        // keine Zahl mitten im Wort („A4“, „mp3“, „H2O“)
        if st > 0 && (c[st - 1].is_alphabetic() || c[st - 1] == '/' || c[st - 1] == '-' && st > 1 && c[st - 2].is_alphabetic()) {
            continue;
        }
        let mut e = i;
        while e < n && (c[e].is_alphabetic() || matches!(c[e], '°' | '%' | '€' | '$' | '²' | '³' | '/')) {
            e += 1;
        }
        if e == i {
            continue;
        }
        let unit: String = c[i..e].iter().collect();
        let low = unit.to_lowercase();
        let de_extra = cx.lang == Lang::De && matches!(low.as_str(), "%" | "°c" | "°f" | "€" | "$" | "‰");
        let known = UNITS.contains(&low.as_str()) && (unit == low || matches!(unit.as_str(), "kB" | "MB" | "GB" | "TB" | "kHz" | "MHz" | "GHz" | "Hz" | "kW" | "MW" | "kWh" | "V" | "W" | "Ha" | "KB" | "KG" | "KM" | "L" | "ML" | "H"));
        if (known || de_extra) && !c.get(e).is_some_and(|x| x.is_alphanumeric()) {
            cx.add("zahl-einheit", i, e, format!("Zwischen Zahl und „{unit}“ fehlt ein (geschütztes) Leerzeichen"), repl(i, i, "\u{a0}"));
        }
    }
}

const STOP_DE: &[&str] = &["und", "der", "die", "das", "ein", "eine", "ich", "wir", "sie", "er", "es", "den", "dem", "des", "nicht", "auch", "aber", "dann", "wenn", "dies", "diese", "dieser", "dieses"];
const STOP_EN: &[&str] = &["the", "and", "this", "that", "with", "there", "they", "then", "when", "what", "which", "these", "those"];

/// Satzanfang und Wiederholungen in Folgesätzen.
fn repeats(cx: &mut Cx) {
    if !cx.on("wort-folgesatz") {
        return;
    }
    // Sätze: Token-Bereiche, getrennt durch . ! ? (nicht bei Abkürzungen)
    let mut sents: Vec<Vec<usize>> = vec![Vec::new()];
    for k in 0..cx.t.len() {
        if k > 0 {
            let (a, b) = (cx.t[k - 1].e, cx.t[k].s);
            let gap: String = cx.c[a..b].iter().collect();
            let ends = gap.contains(['!', '?']) || (gap.contains('.') && !is_abbrev(&cx.t[k - 1].lc) && !cx.t[k - 1].lc.chars().all(|x| x.is_ascii_digit()) && cx.t[k - 1].lc.chars().count() > 1);
            if ends {
                sents.push(Vec::new());
            }
        }
        if let Some(l) = sents.last_mut() {
            l.push(k);
        }
    }
    let stop = if cx.lang == Lang::De { STOP_DE } else { STOP_EN };
    for pair in sents.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.is_empty() || b.is_empty() || a.len() < 3 || b.len() < 3 {
            continue;
        }
        let (fa, fb) = (&cx.t[a[0]], &cx.t[b[0]]);
        if fa.lc == fb.lc && fa.lc.chars().count() >= 3 && fa.lc.chars().all(|x| x.is_alphabetic()) {
            let (s, e, w) = (fb.s, fb.e, fb.w.clone());
            cx.add("wort-folgesatz", s, e, format!("Zwei Sätze beginnen hintereinander mit „{w}“"), None);
            continue;
        }
        // langes Wort in beiden Sätzen
        let mut found = None;
        'o: for &x in b.iter() {
            let t = &cx.t[x];
            if t.lc.chars().count() >= 9 && t.lc.chars().all(|ch| ch.is_alphabetic()) && !stop.contains(&t.lc.as_str()) && a.iter().any(|&y| cx.t[y].lc == t.lc) {
                found = Some((t.s, t.e, t.w.clone()));
                break 'o;
            }
        }
        if let Some((s, e, w)) = found {
            cx.add("wort-folgesatz", s, e, format!("Das Wort „{w}“ steht schon im vorigen Satz"), None);
        }
    }
}

// ---------------------------------------------------------------- Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str, l: Lang) -> Vec<Issue> {
        check_with(text, l, &HashSet::new())
    }

    fn hit(text: &str, l: Lang, id: &str) -> Option<Issue> {
        all(text, l).into_iter().find(|i| i.rule == id)
    }

    /// Wendet die Korrektur der Regel an.
    fn fixed(text: &str, l: Lang, id: &str) -> String {
        let i = hit(text, l, id).unwrap_or_else(|| panic!("{id} meldet nichts in „{text}“: {:?}", all(text, l)));
        apply_fix(text, i.fix.as_ref().expect("Korrektur"))
    }

    /// Wendet alle Korrekturen der Regel von hinten nach vorn an.
    fn fixed_all(text: &str, l: Lang, id: &str) -> String {
        let mut v: Vec<Issue> = all(text, l).into_iter().filter(|i| i.rule == id).collect();
        assert!(!v.is_empty(), "{id} meldet nichts in „{text}“");
        v.reverse();
        let mut t = text.to_string();
        for i in v {
            t = apply_fix(&t, i.fix.as_ref().expect("Korrektur"));
        }
        t
    }

    fn quiet(text: &str, l: Lang, id: &str) {
        assert!(hit(text, l, id).is_none(), "{id} meldet fälschlich in „{text}“");
    }

    #[test]
    fn mindestens_25_regeln_mit_eindeutigen_kennungen() {
        assert!(RULES.len() >= 25, "{}", RULES.len());
        let ids: HashSet<&str> = RULES.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), RULES.len());
        for r in RULES {
            assert!(!r.name.is_empty() && !r.explain.is_empty());
        }
    }

    #[test]
    fn doppeltes_wort() {
        assert_eq!(fixed("Das ist der der Hund.", Lang::De, "doppeltes-wort"), "Das ist der Hund.");
        assert_eq!(fixed("This is is wrong.", Lang::En, "doppeltes-wort"), "This is wrong.");
        quiet("He said that that was fine.", Lang::En, "doppeltes-wort");
        quiet("Er ging 11 11 Mal.", Lang::De, "doppeltes-wort");
    }

    #[test]
    fn leerzeichen() {
        assert_eq!(fixed("Ein  Satz.", Lang::De, "doppeltes-leerzeichen"), "Ein Satz.");
        quiet("  Eingerückt.", Lang::De, "doppeltes-leerzeichen");
        assert_eq!(fixed("Hallo , Welt .", Lang::De, "leerzeichen-vor-satzzeichen"), "Hallo, Welt .");
        quiet("Warte...", Lang::De, "leerzeichen-vor-satzzeichen");
        quiet("Wirklich ... nein", Lang::De, "leerzeichen-vor-satzzeichen");
        assert_eq!(fixed("Hallo,Welt", Lang::De, "leerzeichen-nach-satzzeichen"), "Hallo, Welt");
        assert_eq!(fixed("Das Ende.Der Anfang", Lang::De, "leerzeichen-nach-satzzeichen"), "Das Ende. Der Anfang");
        quiet("Mail an info@beispiel.de,bitte", Lang::De, "leerzeichen-nach-satzzeichen");
        quiet("Preis 3,50 und 1.000.", Lang::De, "leerzeichen-nach-satzzeichen");
        quiet("z.B.Test", Lang::De, "leerzeichen-nach-satzzeichen");
        quiet("Siehe www.Beispiel.Com heute", Lang::De, "leerzeichen-nach-satzzeichen");
    }

    #[test]
    fn satzanfang() {
        assert_eq!(fixed("Das geht. aber nicht.", Lang::De, "satzanfang-klein"), "Das geht. Aber nicht.");
        assert_eq!(fixed("It works. then it fails.", Lang::En, "satzanfang-klein"), "It works. Then it fails.");
        quiet("z.B. neuer Text", Lang::De, "satzanfang-klein");
        quiet("am 1. mai ist es so", Lang::De, "satzanfang-klein");
        quiet("kleiner Absatzanfang", Lang::De, "satzanfang-klein");
    }

    #[test]
    fn komma_vor_nebensaetzen() {
        assert_eq!(fixed("Ich glaube dass er kommt.", Lang::De, "komma-dass"), "Ich glaube, dass er kommt.");
        assert_eq!(fixed("Er bleibt weil es regnet.", Lang::De, "komma-weil"), "Er bleibt, weil es regnet.");
        assert_eq!(fixed("Sie ging obwohl es spät war.", Lang::De, "komma-obwohl"), "Sie ging, obwohl es spät war.");
        assert_eq!(fixed("Ich wollte kommen aber ich war krank.", Lang::De, "komma-aber"), "Ich wollte kommen, aber ich war krank.");
        quiet("Ich glaube, dass er kommt.", Lang::De, "komma-dass");
        quiet("Weil es regnet, bleibt er.", Lang::De, "komma-weil");
        quiet("Er sagt, dass A gilt und dass B gilt.", Lang::De, "komma-dass");
        quiet("Er geht ohne dass sie es merkt.", Lang::De, "komma-dass");
        quiet("Das ist aber schön.", Lang::De, "komma-aber");
        quiet("Er kam und aber ich nicht.", Lang::De, "komma-aber");
    }

    #[test]
    fn das_und_dass() {
        assert_eq!(fixed("Ich glaube, das er kommt.", Lang::De, "das-statt-dass"), "Ich glaube, dass er kommt.");
        quiet("Das Buch, das er liest, ist alt.", Lang::De, "das-statt-dass");
        assert_eq!(fixed("Er geht in dass Haus.", Lang::De, "dass-statt-das"), "Er geht in das Haus.");
        assert_eq!(fixed("Dass Wetter ist schön.", Lang::De, "dass-statt-das"), "Das Wetter ist schön.");
        quiet("Er sagt, dass er kommt.", Lang::De, "dass-statt-das");
        quiet("Er geht in dass er will.", Lang::De, "dass-statt-das");
    }

    #[test]
    fn seid_und_seit() {
        assert_eq!(fixed("Ich warte seid gestern.", Lang::De, "seid-statt-seit"), "Ich warte seit gestern.");
        assert_eq!(fixed("Seit ihr bereit?", Lang::De, "seit-statt-seid"), "Seid ihr bereit?");
        assert_eq!(fixed("Wo seit ihr?", Lang::De, "seit-statt-seid"), "Wo seid ihr?");
        quiet("Seid ihr bereit?", Lang::De, "seid-statt-seit");
        quiet("Ich kenne sie, seit ihr Mann starb.", Lang::De, "seit-statt-seid");
        quiet("Ich wohne seit Jahren hier.", Lang::De, "seid-statt-seit");
    }

    #[test]
    fn wider_und_wieder() {
        assert_eq!(fixed("Er hat wiedersprochen.", Lang::De, "wieder-statt-wider"), "Er hat widersprochen.");
        assert_eq!(fixed("Das geschah wieder besseres Wissen.", Lang::De, "wieder-statt-wider"), "Das geschah wider besseres Wissen.");
        assert_eq!(fixed("Wiederstand ist zwecklos.", Lang::De, "wieder-statt-wider"), "Widerstand ist zwecklos.");
        assert_eq!(fixed("Bis zum Widersehen.", Lang::De, "wider-statt-wieder"), "Bis zum Wiedersehen.");
        assert_eq!(fixed("Das ist widerum falsch.", Lang::De, "wider-statt-wieder"), "Das ist wiederum falsch.");
        quiet("Er kam wieder und widersprach.", Lang::De, "wieder-statt-wider");
        quiet("Ein Widerspruch und Widerstand.", Lang::De, "wider-statt-wieder");
    }

    #[test]
    fn anfuehrungszeichen() {
        assert_eq!(fixed_all("Er sagte \"Hallo\" laut.", Lang::De, "anf-gerade"), "Er sagte „Hallo“ laut.");
        assert_eq!(fixed_all("He said \"hello\" loudly.", Lang::En, "anf-gerade"), "He said “hello” loudly.");
        assert_eq!(fixed_all("Er sagte “Hallo” laut.", Lang::De, "anf-de"), "Er sagte „Hallo“ laut.");
        assert_eq!(fixed_all("He said „hello“ loudly.", Lang::En, "anf-en"), "He said “hello” loudly.");
        quiet("Er sagte „Hallo“ laut.", Lang::De, "anf-de");
        quiet("Ein 5\" Display.", Lang::De, "anf-gerade");
    }

    #[test]
    fn a_und_an() {
        assert_eq!(fixed("This is a apple.", Lang::En, "a-statt-an"), "This is an apple.");
        assert_eq!(fixed("She waited a hour.", Lang::En, "a-statt-an"), "She waited an hour.");
        assert_eq!(fixed("He is a FBI agent.", Lang::En, "a-statt-an"), "He is an FBI agent.");
        assert_eq!(fixed("It is an book.", Lang::En, "an-statt-a"), "It is a book.");
        assert_eq!(fixed("He studies at an university.", Lang::En, "an-statt-a"), "He studies at a university.");
        quiet("An apple a day, a unique plan, an honest man.", Lang::En, "a-statt-an");
        quiet("An apple a day, a unique plan, an honest man.", Lang::En, "an-statt-a");
        quiet("Option a) is better.", Lang::En, "a-statt-an");
    }

    #[test]
    fn its_und_it_s() {
        assert_eq!(fixed("I think its a good idea.", Lang::En, "its-zu-it-s"), "I think it's a good idea.");
        assert_eq!(fixed("The cat licked it's paws, it's own name.", Lang::En, "it-s-zu-its"), "The cat licked it's paws, its own name.");
        quiet("The dog wagged its tail.", Lang::En, "its-zu-it-s");
        quiet("It’s a good idea.", Lang::En, "it-s-zu-its");
    }

    #[test]
    fn doppelpunkt() {
        assert_eq!(fixed("Er sagte: ich komme morgen.", Lang::De, "doppelpunkt-gross"), "Er sagte: Ich komme morgen.");
        quiet("Zutaten: Mehl, Eier.", Lang::De, "doppelpunkt-gross");
        quiet("Er sagte: Ich komme morgen.", Lang::De, "doppelpunkt-gross");
    }

    #[test]
    fn zahl_und_einheit() {
        assert_eq!(fixed("Es wiegt 5kg.", Lang::De, "zahl-einheit"), "Es wiegt 5\u{a0}kg.");
        assert_eq!(fixed("Heute sind es 20°C.", Lang::De, "zahl-einheit"), "Heute sind es 20\u{a0}°C.");
        assert_eq!(fixed("Das sind 100% sicher.", Lang::De, "zahl-einheit"), "Das sind 100\u{a0}% sicher.");
        assert_eq!(fixed("It weighs 3,5kg now.", Lang::En, "zahl-einheit"), "It weighs 3,5\u{a0}kg now.");
        quiet("100% sure", Lang::En, "zahl-einheit");
        quiet("Papier A4, H2O, mp3 und 3D.", Lang::De, "zahl-einheit");
        quiet("Es wiegt 5 kg.", Lang::De, "zahl-einheit");
        quiet("am 1st und 2nd Tag", Lang::En, "zahl-einheit");
    }

    #[test]
    fn wortwiederholung_in_folgesaetzen() {
        let mut off = HashSet::new();
        off.remove("wort-folgesatz");
        let t = "Der Hund lief schnell weg. Der Hund kam nie zurück.";
        let i = check_with(t, Lang::De, &off).into_iter().find(|i| i.rule == "wort-folgesatz");
        assert!(i.is_some());
        let t = "Die Entscheidung fiel gestern spät. Wegen der Entscheidung gab es Streit.";
        assert!(check_with(t, Lang::De, &off).iter().any(|i| i.rule == "wort-folgesatz"));
        let t = "Der Hund lief weg. Dann kam die Katze zurück.";
        assert!(!check_with(t, Lang::De, &off).iter().any(|i| i.rule == "wort-folgesatz"));
        // in den Vorgaben ist die Regel aus
        assert!(!rule("wort-folgesatz").unwrap().default_on);
    }

    #[test]
    fn satzzeichen_gedankenstrich_klammer_ich() {
        assert_eq!(fixed("Was??", Lang::De, "mehrfach-satzzeichen"), "Was?");
        assert_eq!(fixed("Warte..", Lang::De, "mehrfach-satzzeichen"), "Warte…");
        quiet("Warte… oder ?! so", Lang::De, "mehrfach-satzzeichen");
        quiet("Warte...", Lang::De, "mehrfach-satzzeichen");
        assert_eq!(fixed("Das ist - wie gesagt - gut.", Lang::De, "gedankenstrich"), "Das ist – wie gesagt - gut.");
        quiet("Nord-Süd-Gefälle", Lang::De, "gedankenstrich");
        assert_eq!(fixed("Ein ( Test) hier.", Lang::De, "leerzeichen-klammer"), "Ein (Test) hier.");
        assert_eq!(fixed("Ein (Test ) hier.", Lang::De, "leerzeichen-klammer"), "Ein (Test) hier.");
        assert_eq!(fixed("Yesterday i went home.", Lang::En, "i-gross"), "Yesterday I went home.");
        assert_eq!(fixed("i'm here", Lang::En, "i-gross"), "I'm here");
        quiet("I am here, vitamin i", Lang::De, "i-gross");
    }

    #[test]
    fn sprachen_und_url() {
        // Regeln gelten nur für ihre Sprache
        assert!(hit("Ich glaube dass er kommt.", Lang::En, "komma-dass").is_none());
        assert!(hit("This is a apple.", Lang::De, "a-statt-an").is_none());
        // andere Sprachen: keine Prüfung
        assert!(all("Hola  mundo ,", Lang::Es).is_empty());
        // URLs und Adressen
        assert!(all("Siehe https://beispiel.de/a,b und info@beispiel.de,ja", Lang::De).is_empty());
    }

    #[test]
    fn beliebige_eingaben_stuerzen_nicht_ab() {
        for t in ["", " ", "\"", "„", ":", ".", "..", "a", "1", "°", "5", "5%", "a a", "a an", "(", ")", " )", "( ", "-", " - ", "Dass", "seit", "seid", "der der", "—", "\u{a0}", "ä", "5kg", "\"\"\"", "?!", "x:y", "x.Y", "wieder", "its", "it's", "i", "A"] {
            for l in [Lang::De, Lang::En, Lang::Fr] {
                for i in all(t, l) {
                    let n = t.chars().count();
                    assert!(i.start <= i.end && i.end <= n, "{t:?}: {i:?}");
                    if let Some(f) = &i.fix {
                        assert!(f.start <= f.end && f.end <= n);
                        let _ = apply_fix(t, f);
                    }
                }
            }
        }
        let lang = "Das ist ein Satz. ".repeat(500);
        let _ = all(&lang, Lang::De);
    }

    #[test]
    fn regeln_ein_und_ausschalten() {
        let off: HashSet<String> = ["doppeltes-wort".to_string()].into_iter().collect();
        assert!(check_with("der der Hund", Lang::De, &off).is_empty());
        assert!(!check_with("der der Hund", Lang::De, &HashSet::new()).is_empty());
        // Einstellungen: ein fremder Regelname stört nicht, die Schalterfunktionen arbeiten auf der Menge
        let old = disabled_rules();
        set_rule_enabled("i-gross", false);
        assert!(!rule_enabled("i-gross"));
        assert!(check("yesterday i went", Lang::En).iter().all(|i| i.rule != "i-gross"));
        set_rule_enabled("i-gross", true);
        assert!(check("yesterday i went", Lang::En).iter().any(|i| i.rule == "i-gross"));
        set_disabled_rules(old);
    }

    #[test]
    fn vorschlagstexte() {
        let t = "Das ist der der Hund.";
        let i = all(t, Lang::De).into_iter().next().unwrap();
        assert_eq!(i.suggestion(t).as_deref(), Some("„der“ löschen"));
        let t = "Hallo,Welt";
        let i = all(t, Lang::De).into_iter().next().unwrap();
        assert_eq!(i.suggestion(t).as_deref(), Some("„ “ einfügen"));
    }
}
