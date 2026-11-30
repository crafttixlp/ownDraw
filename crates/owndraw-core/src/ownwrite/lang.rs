//! Rechtschreibprüfung, Silbentrennung und Autokorrektur, reines Rust.
//!
//! Deutsch und Englisch: Wörterbuch aus Häufigkeitslisten (FrequencyWords, CC-BY-SA-4.0) und Trennmuster
//! (hyph-utf8, MIT bzw. Kuiken-Lizenz); siehe `assets/lang/LICENSE-wortlisten.md`. Die Daten sind gzip-komprimiert
//! (`include_bytes!`) und werden beim ersten Aufruf entpackt (`OnceLock`).
//!
//! Französisch, Spanisch, Italienisch, Niederländisch, Portugiesisch: selbst erstellte Grundwortliste
//! (`assets/lang/grund-*.txt`, von OwnDraw geschrieben, Lizenz wie der Programmcode) und regelbasierte
//! Silbentrennung (`lang/small.rs`). Für diese Sprachen gibt es kein vollständiges Wörterbuch; die Prüfung meldet
//! nur offensichtlich unmögliche Wörter.
//!
//! Die Sprache gilt je Textstelle ([`Scope`]): `zxx` wird nicht geprüft, Sprachen ohne Wörterbuch ebenfalls nicht.

pub mod collate;
pub mod doc;
mod small;

use flate2::read::GzDecoder;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Sprache für Trennung und Wörterbuch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    De,
    En,
    Fr,
    Es,
    It,
    Nl,
    Pt,
}

impl Lang {
    /// Alle Sprachen mit Wörterbuch oder Grundwortliste.
    pub const ALL: [Lang; 7] = [Lang::De, Lang::En, Lang::Fr, Lang::Es, Lang::It, Lang::Nl, Lang::Pt];

    /// Sprache aus einer BCP-47-Kennung („de-DE“, „fr“, „pt_BR“); `None` bei leer, `zxx` und unbekannten Sprachen.
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let t = tag.trim().to_ascii_lowercase();
        let base = t.split(['-', '_']).next().unwrap_or("");
        Some(match base {
            "de" | "deu" | "ger" => Lang::De,
            "en" | "eng" => Lang::En,
            "fr" | "fra" | "fre" => Lang::Fr,
            "es" | "spa" => Lang::Es,
            "it" | "ita" => Lang::It,
            "nl" | "nld" | "dut" => Lang::Nl,
            "pt" | "por" => Lang::Pt,
            _ => return None,
        })
    }

    /// Zweibuchstabiger Sprachcode.
    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::It => "it",
            Lang::Nl => "nl",
            Lang::Pt => "pt",
        }
    }

    /// Deutscher Name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "Englisch",
            Lang::Fr => "Französisch",
            Lang::Es => "Spanisch",
            Lang::It => "Italienisch",
            Lang::Nl => "Niederländisch",
            Lang::Pt => "Portugiesisch",
        }
    }

    /// Hat die Sprache ein vollständiges Wörterbuch (sonst nur Grundwortliste und Regeln)?
    pub fn has_dictionary(self) -> bool {
        matches!(self, Lang::De | Lang::En) || has_imported(self)
    }
}

/// Wofür ein Textstück geprüft wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Keine Prüfung und keine Trennung (`zxx`, Sprache ohne Daten).
    Skip,
    /// Eine bestimmte Sprache.
    Lang(Lang),
    /// Ohne Sprachangabe: Deutsch und Englisch zusammen (wie früher).
    Auto,
}

impl Scope {
    /// Aus einer Sprachkennung: leer = [`Scope::Auto`], `zxx`/unbekannt = [`Scope::Skip`].
    pub fn from_tag(tag: &str) -> Scope {
        let t = tag.trim();
        if t.is_empty() {
            return Scope::Auto;
        }
        match Lang::from_tag(t) {
            Some(l) => Scope::Lang(l),
            None => Scope::Skip,
        }
    }
}

/// Schalter der Rechtschreibprüfung (Rechtschreibdialog ▸ Optionen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpellOpts {
    /// Großschreibung prüfen: kleiner Wortanfang am Satzanfang und Großbuchstaben mitten im Wort melden.
    pub check_caps: bool,
    /// Wörter mit Zahlen prüfen (sonst übersprungen).
    pub check_numbers: bool,
    /// Wörter in GROSSBUCHSTABEN ignorieren (Abkürzungen).
    pub ignore_upper: bool,
}

impl Default for SpellOpts {
    fn default() -> Self {
        SpellOpts { check_caps: false, check_numbers: false, ignore_upper: true }
    }
}

fn opts_cell() -> &'static Mutex<SpellOpts> {
    static O: OnceLock<Mutex<SpellOpts>> = OnceLock::new();
    O.get_or_init(|| Mutex::new(SpellOpts::default()))
}

static GEN: AtomicU64 = AtomicU64::new(0);

/// Zähler, der bei jeder Änderung an Wörterlisten oder Schaltern der Prüfung steigt (zum Entwerten von
/// Zwischenspeichern der Wellenlinien).
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

/// Meldet eine Änderung an den Einstellungen der Prüfung.
pub fn bump_generation() {
    GEN.fetch_add(1, Ordering::Relaxed);
}

/// Aktuelle Schalter der Rechtschreibprüfung.
pub fn spell_opts() -> SpellOpts {
    opts_cell().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Schalter der Rechtschreibprüfung setzen.
pub fn set_spell_opts(o: SpellOpts) {
    *opts_cell().lock().unwrap_or_else(|e| e.into_inner()) = o;
    bump_generation();
}

// ---------------------------------------------------------------- Daten

const DE_GZ: &[u8] = include_bytes!("../../assets/lang/de.txt.gz");
const EN_GZ: &[u8] = include_bytes!("../../assets/lang/en.txt.gz");
const HYPH_DE_GZ: &[u8] = include_bytes!("../../assets/lang/hyph-de.pat.gz");
const HYPH_EN_GZ: &[u8] = include_bytes!("../../assets/lang/hyph-en.pat.gz");

fn gunzip(b: &[u8]) -> String {
    let mut s = String::new();
    let _ = GzDecoder::new(b).read_to_string(&mut s);
    s
}

/// Maske für den Vorfilter: Editierdistanz <= 2 bedeutet höchstens 4 verschiedene Buchstaben-Bits.
fn mask(w: &[char]) -> u64 {
    let mut m = 0u64;
    for &c in w {
        let b = if c.is_ascii_lowercase() { c as u32 - 'a' as u32 } else { 26 + (c as u32 % 38) };
        m |= 1 << b;
    }
    m
}

/// Ein Wörterbuch: Wörter in Häufigkeitsreihenfolge (Index = Rang).
struct Dict {
    text: &'static str,
    spans: Vec<(u32, u32)>,
    /// Indizes in `spans`, alphabetisch sortiert (Binärsuche).
    sorted: Vec<u32>,
    /// nach Zeichenlänge: (Rang, Maske)
    buckets: Vec<Vec<(u32, u64)>>,
}

const MAX_BUCKET: usize = 32;

impl Dict {
    fn load(gz: &[u8], blocked: &HashSet<&str>) -> Dict {
        Dict::from_text(Box::leak(gunzip(gz).into_boxed_str()), blocked)
    }

    /// Wörterbuch aus Text mit einem Wort je Zeile (in Häufigkeitsreihenfolge).
    fn from_text(text: &'static str, blocked: &HashSet<&str>) -> Dict {
        let mut spans = Vec::new();
        let mut buckets: Vec<Vec<(u32, u64)>> = vec![Vec::new(); MAX_BUCKET + 1];
        let mut pos = 0usize;
        let mut chars: Vec<char> = Vec::new();
        for line in text.split('\n') {
            let (s, e) = (pos, pos + line.len());
            pos = e + 1;
            if line.is_empty() || blocked.contains(line) {
                continue;
            }
            chars.clear();
            chars.extend(line.chars());
            let rank = spans.len() as u32;
            spans.push((s as u32, e as u32));
            if chars.len() <= MAX_BUCKET {
                buckets[chars.len()].push((rank, mask(&chars)));
            }
        }
        let mut sorted: Vec<u32> = (0..spans.len() as u32).collect();
        sorted.sort_unstable_by(|&a, &b| {
            let (x, y) = (spans[a as usize], spans[b as usize]);
            text[x.0 as usize..x.1 as usize].cmp(&text[y.0 as usize..y.1 as usize])
        });
        Dict { text, spans, sorted, buckets }
    }

    fn word(&self, rank: u32) -> &'static str {
        let (s, e) = self.spans[rank as usize];
        &self.text[s as usize..e as usize]
    }

    fn contains(&self, w: &str) -> bool {
        self.sorted.binary_search_by(|&i| self.word(i).cmp(w)).is_ok()
    }
}

struct Dicts {
    de: Dict,
    en: Dict,
}

fn dicts() -> &'static Dicts {
    static D: OnceLock<Dicts> = OnceLock::new();
    D.get_or_init(|| {
        let blocked: HashSet<&str> = TYPOS.iter().map(|t| t.0).collect();
        Dicts { de: Dict::load(DE_GZ, &blocked), en: Dict::load(EN_GZ, &blocked) }
    })
}

// ---------------------------------------------------------------- Importierte Wörterbücher (Hunspell)

type ImportMap = HashMap<Lang, &'static Dict>;

fn imported() -> &'static Mutex<ImportMap> {
    static M: OnceLock<Mutex<ImportMap>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Setzt das vom Benutzer importierte Wörterbuch einer Sprache (`None` = entfernen). Die Wörter müssen klein
/// geschrieben sein (siehe [`super::userdict::parse_hunspell`]).
pub fn set_imported(l: Lang, words: Option<&[String]>) {
    let mut m = imported().lock().unwrap_or_else(|e| e.into_inner());
    match words {
        Some(w) if !w.is_empty() => {
            let text: &'static str = Box::leak(w.join("\n").into_boxed_str());
            m.insert(l, Box::leak(Box::new(Dict::from_text(text, &HashSet::new()))));
        }
        _ => {
            m.remove(&l);
        }
    }
    drop(m);
    bump_generation();
}

/// Strenge Prüfung mit importiertem Wörterbuch: Wort in der Grundwortliste oder im Import (bei Apostroph jeder Teil).
fn strict_known(lc: &str, base: &Dict, imp: &Dict) -> bool {
    let ok = |t: &str| imp.contains(t) || base.contains(t);
    ok(lc) || (lc.contains('\'') && lc.split('\'').filter(|t| !t.is_empty()).all(|t| t.chars().count() <= 2 || ok(t)))
}

fn imported_dict(l: Lang) -> Option<&'static Dict> {
    imported().lock().unwrap_or_else(|e| e.into_inner()).get(&l).copied()
}

/// Hat die Sprache ein importiertes Wörterbuch?
pub fn has_imported(l: Lang) -> bool {
    imported_dict(l).is_some()
}

/// Anzahl der Wörter des importierten Wörterbuchs (0 = keines).
pub fn imported_count(l: Lang) -> usize {
    imported_dict(l).map_or(0, |d| d.spans.len())
}

// ---------------------------------------------------------------- Benutzerwörter, Ausnahmen, ignorierte Wörter

/// Wortliste ohne Duplikate (Groß-/Kleinschreibung egal), Reihenfolge des Hinzufügens.
#[derive(Default)]
struct WordList {
    list: Vec<String>,
    lower: HashSet<String>,
}

impl WordList {
    fn add(&mut self, w: &str) -> bool {
        let w = w.trim();
        if w.is_empty() || !self.lower.insert(w.to_lowercase()) {
            return false;
        }
        self.list.push(w.to_string());
        true
    }

    fn remove(&mut self, w: &str) -> bool {
        let lc = w.trim().to_lowercase();
        if !self.lower.remove(&lc) {
            return false;
        }
        self.list.retain(|x| x.to_lowercase() != lc);
        true
    }

    fn set(&mut self, v: Vec<String>) {
        self.list.clear();
        self.lower.clear();
        for w in v {
            self.add(&w);
        }
    }
}

fn user() -> &'static Mutex<WordList> {
    static U: OnceLock<Mutex<WordList>> = OnceLock::new();
    U.get_or_init(|| Mutex::new(WordList::default()))
}

/// Ausnahmen: Wörter, die immer als falsch gelten (auch wenn das Wörterbuch sie kennt).
fn exceptions() -> &'static Mutex<WordList> {
    static U: OnceLock<Mutex<WordList>> = OnceLock::new();
    U.get_or_init(|| Mutex::new(WordList::default()))
}

/// „Alle ignorieren“: gilt nur für diese Sitzung.
fn ignored() -> &'static Mutex<WordList> {
    static U: OnceLock<Mutex<WordList>> = OnceLock::new();
    U.get_or_init(|| Mutex::new(WordList::default()))
}

fn locked(m: &'static Mutex<WordList>) -> std::sync::MutexGuard<'static, WordList> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Wort zum Benutzerwörterbuch hinzufügen (ohne Duplikate, Groß-/Kleinschreibung egal).
pub fn add_user_word(w: &str) {
    bump_generation();
    locked(user()).add(w);
    locked(exceptions()).remove(w);
}

/// Wort aus dem Benutzerwörterbuch löschen; `true`, wenn es darin war.
pub fn remove_user_word(w: &str) -> bool {
    bump_generation();
    locked(user()).remove(w)
}

/// Alle Benutzerwörter (Reihenfolge des Hinzufügens).
pub fn user_words() -> Vec<String> {
    locked(user()).list.clone()
}

/// Benutzerwörter ersetzen (z. B. beim Laden der Einstellungen).
pub fn set_user_words(v: Vec<String>) {
    bump_generation();
    locked(user()).set(v);
}

/// Wort als Ausnahme eintragen: es wird immer als falsch gemeldet. Ein gleiches Benutzerwort wird entfernt.
pub fn add_exception_word(w: &str) {
    bump_generation();
    if locked(exceptions()).add(w) {
        locked(user()).remove(w);
    }
}

/// Ausnahme löschen; `true`, wenn sie vorhanden war.
pub fn remove_exception_word(w: &str) -> bool {
    bump_generation();
    locked(exceptions()).remove(w)
}

/// Alle Ausnahmewörter.
pub fn exception_words() -> Vec<String> {
    locked(exceptions()).list.clone()
}

/// Ausnahmewörter ersetzen.
pub fn set_exception_words(v: Vec<String>) {
    bump_generation();
    locked(exceptions()).set(v);
}

/// Wort für diese Sitzung ignorieren („Alle ignorieren“).
pub fn ignore_word(w: &str) {
    bump_generation();
    locked(ignored()).add(w);
}

/// Alle in dieser Sitzung ignorierten Wörter.
pub fn ignored_words() -> Vec<String> {
    locked(ignored()).list.clone()
}

/// Die Liste der ignorierten Wörter leeren.
pub fn clear_ignored() {
    bump_generation();
    locked(ignored()).set(Vec::new());
}

fn is_user_word(lc: &str) -> bool {
    locked(user()).lower.contains(lc) || locked(ignored()).lower.contains(lc)
}

fn is_exception(lc: &str) -> bool {
    locked(exceptions()).lower.contains(lc)
}

// ---------------------------------------------------------------- Rechtschreibung

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// Deutsches Kompositum: zwei bekannte Teile (je >= 3 Buchstaben), links optional mit Fuge.
fn is_compound(lc: &str) -> bool {
    let d = &dicts().de;
    let idx: Vec<usize> = lc.char_indices().map(|(i, _)| i).chain(std::iter::once(lc.len())).collect();
    let n = idx.len() - 1;
    if n < 6 {
        return false;
    }
    for k in 3..=n - 3 {
        let (l, r) = (&lc[..idx[k]], &lc[idx[k]..]);
        if !d.contains(r) {
            continue;
        }
        if d.contains(l) {
            return true;
        }
        for fuge in ["s", "es", "en", "n", "e"] {
            if let Some(stamm) = l.strip_suffix(fuge) {
                if stamm.chars().count() >= 3 && d.contains(stamm) {
                    return true;
                }
            }
        }
    }
    false
}

/// Ein Wort ohne Bindestrich.
fn check_single_in(p: &str, sc: Scope) -> bool {
    if p.chars().count() <= 1 || sc == Scope::Skip {
        return true;
    }
    let lc = lower(p);
    if is_exception(&lc) {
        return false;
    }
    if is_user_word(&lc) {
        return true;
    }
    let d = dicts();
    // Wörterbücher, die zur Sprache gehören
    let (use_de, use_en) = match sc {
        Scope::Lang(Lang::De) => (true, false),
        Scope::Lang(Lang::En) => (false, true),
        Scope::Lang(l) => {
            // mit importiertem Wörterbuch streng prüfen (Grundwortliste und Import), sonst nur auf Plausibilität
            return match imported_dict(l) {
                Some(imp) => strict_known(&lc, small::dict(l), imp),
                None => small::known(&lc, l),
            };
        }
        _ => (true, true),
    };
    let imp_de = imported_dict(Lang::De).filter(|_| use_de);
    let imp_en = imported_dict(Lang::En).filter(|_| use_en);
    let known = |t: &str| (use_de && d.de.contains(t)) || (use_en && d.en.contains(t)) || imp_de.is_some_and(|x| x.contains(t)) || imp_en.is_some_and(|x| x.contains(t));
    if known(&lc) {
        return true;
    }
    // Apostroph: "geht's", "it's", "Peter's": Teile einzeln, kurze Reste (s, ll, t ...) erlaubt
    if lc.contains('\'') {
        return lc.split('\'').filter(|t| !t.is_empty()).all(|t| t.chars().count() <= 2 || known(t));
    }
    use_de && is_compound(&lc)
}

/// Ist das Wort in Deutsch oder Englisch bekannt, ein Benutzerwort, eine Zahl, Abkürzung oder URL?
pub fn is_correct(word: &str) -> bool {
    is_correct_in(word, Scope::Auto)
}

/// Wie [`is_correct`] für eine bestimmte Sprache (und mit den Schaltern aus [`spell_opts`]).
pub fn is_correct_in(word: &str, sc: Scope) -> bool {
    if sc == Scope::Skip {
        return true;
    }
    let o = spell_opts();
    let w = word.trim().replace('\u{2019}', "'");
    if w.contains('@') || w.contains("://") || w.starts_with("www.") {
        return true;
    }
    let w = w.trim_matches(|c: char| !c.is_alphanumeric());
    if w.is_empty() {
        return true;
    }
    if w.chars().any(|c| c.is_ascii_digit()) {
        if !o.check_numbers {
            return true;
        }
        // nur die Buchstabenteile prüfen ("10kg" -> "kg")
        return w.split(|c: char| c.is_ascii_digit()).filter(|t| t.chars().count() > 1 && t.chars().all(|c| c.is_alphabetic())).all(|t| check_single_in(t, sc));
    }
    let letters = w.chars().filter(|c| c.is_alphabetic());
    // Abkürzung in Großbuchstaben (USA, PDF, ÖPNV)
    if o.ignore_upper && letters.clone().count() >= 2 && letters.clone().all(|c| c.is_uppercase()) && !w.contains('-') {
        return true;
    }
    // "z.B", "u.a": kurze Teile mit Punkten
    if w.contains('.') {
        return w.split('.').all(|t| t.chars().count() <= 3);
    }
    w.split('-').filter(|t| !t.is_empty()).all(|t| check_single_in(t, sc))
}

/// Zeichenbereiche (Start, Ende exklusiv; char-Indizes) falsch geschriebener Wörter (Deutsch und Englisch).
pub fn misspelled(text: &str) -> Vec<(usize, usize)> {
    misspelled_in(text, &|_| Scope::Auto)
}

/// Wie [`misspelled`], aber mit Sprache je Textstelle: `scope_at(i)` liefert den [`Scope`] des Zeichens `i`.
/// Wörter in Stellen mit [`Scope::Skip`] werden nicht geprüft.
pub fn misspelled_in(text: &str, scope_at: &dyn Fn(usize) -> Scope) -> Vec<(usize, usize)> {
    let c: Vec<char> = text.chars().collect();
    let o = spell_opts();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        // Block bis zum nächsten Leerzeichen; URLs und E-Mail-Adressen überspringen
        let mut e = i;
        while e < c.len() && !c[e].is_whitespace() {
            e += 1;
        }
        let chunk: String = c[i..e].iter().collect();
        if !(chunk.contains('@') || chunk.contains("://") || chunk.starts_with("www.")) {
            let mut j = i;
            while j < e {
                if !c[j].is_alphanumeric() {
                    j += 1;
                    continue;
                }
                let mut k = j;
                while k < e {
                    let join = matches!(c[k], '\'' | '\u{2019}' | '-')
                        && k > j
                        && k + 1 < e
                        && c[k - 1].is_alphanumeric()
                        && c[k + 1].is_alphanumeric();
                    if c[k].is_alphanumeric() || join {
                        k += 1;
                    } else {
                        break;
                    }
                }
                let sc = scope_at(j);
                let w: String = c[j..k].iter().collect();
                // Abkürzungen mit Punkt ("z.B.") nicht zerlegen
                let abk = k < e && c[k] == '.' && k + 1 < e && c[k + 1].is_alphabetic();
                if sc != Scope::Skip && !abk && (!is_correct_in(&w, sc) || (o.check_caps && caps_error(&c, j, k))) {
                    out.push((j, k));
                }
                j = k.max(j + 1);
            }
        }
        i = e;
    }
    out
}

/// Großschreibung: kleiner Anfang am Satzanfang oder Großbuchstabe mitten im Wort („hAus“).
fn caps_error(c: &[char], j: usize, k: usize) -> bool {
    let w = &c[j..k];
    if w.len() < 2 || w.iter().any(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let s: String = w.iter().collect();
    if is_user_word(&lower(&s)) {
        return false;
    }
    let mixed = w.windows(2).any(|p| p[0].is_lowercase() && p[1].is_uppercase());
    mixed || (w[0].is_lowercase() && w.iter().all(|ch| ch.is_alphabetic() || *ch == '-') && satzanfang(c, j, &[]))
}

/// Editierdistanz (Damerau/OSA) bis 2; sonst 3.
fn osa(a: &[char], b: &[char]) -> u8 {
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > 2 || n > 40 || m > 40 {
        return 3;
    }
    let mut p2 = [0u8; 42];
    let mut p1 = [0u8; 42];
    let mut cur = [0u8; 42];
    for (j, v) in p1.iter_mut().enumerate().take(m + 1) {
        *v = j as u8;
    }
    for i in 1..=n {
        cur[0] = i as u8;
        let mut rmin = cur[0];
        for j in 1..=m {
            let cost = (a[i - 1] != b[j - 1]) as u8;
            let mut v = (p1[j] + 1).min(cur[j - 1] + 1).min(p1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(p2[j - 2] + 1);
            }
            cur[j] = v;
            rmin = rmin.min(v);
        }
        if rmin > 2 {
            return 3;
        }
        p2 = p1;
        p1 = cur;
    }
    p1[m].min(3)
}

fn capitalize(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(f) => f.to_uppercase().chain(it).collect(),
        None => String::new(),
    }
}

/// Schreibweise von `orig` (alles groß / erster Buchstabe groß / klein) auf `s` übertragen.
pub(crate) fn apply_case(orig: &str, s: &str) -> String {
    let letters: Vec<char> = orig.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        s.to_uppercase()
    } else if letters.first().is_some_and(|c| c.is_uppercase()) {
        capitalize(s)
    } else {
        s.to_string()
    }
}

/// Bis zu `n` Vorschläge (Editierdistanz <= 2, nach Distanz, dann Häufigkeit).
pub fn suggest(word: &str, n: usize) -> Vec<String> {
    suggest_in(word, n, Scope::Auto)
}

/// Wie [`suggest`] für eine bestimmte Sprache (nur deren Wörterbuch).
pub fn suggest_in(word: &str, n: usize, sc: Scope) -> Vec<String> {
    let lc: Vec<char> = lower(word.trim()).chars().collect();
    if n == 0 || lc.is_empty() || lc.len() > 30 {
        return Vec::new();
    }
    let lcs: String = lc.iter().collect();
    let m = mask(&lc);
    let d = dicts();
    let small_d;
    let list: Vec<&Dict> = match sc {
        Scope::Skip => return Vec::new(),
        Scope::Auto => vec![&d.de, &d.en],
        Scope::Lang(Lang::De) => [Some(&d.de), imported_dict(Lang::De)].into_iter().flatten().collect(),
        Scope::Lang(Lang::En) => [Some(&d.en), imported_dict(Lang::En)].into_iter().flatten().collect(),
        Scope::Lang(l) => {
            small_d = small::dict(l);
            [Some(small_d), imported_dict(l)].into_iter().flatten().collect()
        }
    };
    // (Distanz, Rang, Wort)
    let mut cand: Vec<(u8, u32, &str)> = Vec::new();
    let mut buf: Vec<char> = Vec::new();
    for dict in list {
        let lo = lc.len().saturating_sub(2).max(1);
        for len in lo..=(lc.len() + 2).min(MAX_BUCKET) {
            for &(rank, wm) in &dict.buckets[len] {
                if (wm ^ m).count_ones() > 4 {
                    continue;
                }
                let w = dict.word(rank);
                buf.clear();
                buf.extend(w.chars());
                let dist = osa(&lc, &buf);
                if dist <= 2 && w != lcs {
                    // Schlüssel: Distanz*2 + (Länge verschieden), damit Vertauscher vor Auslassungen kommen
                    let key = dist * 2 + (len != lc.len()) as u8;
                    cand.push((key, rank, w));
                }
            }
        }
    }
    // Benutzerwörter zuerst bei gleicher Distanz
    let uw: Vec<String> = user_words().iter().map(|w| lower(w)).collect();
    let mut ucand: Vec<(u8, u32, &str)> = Vec::new();
    for w in &uw {
        buf.clear();
        buf.extend(w.chars());
        let dist = osa(&lc, &buf);
        if dist <= 2 && *w != lcs {
            ucand.push((dist * 2, 0, w.as_str()));
        }
    }
    cand.sort_unstable();
    ucand.sort_unstable();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let (mut a, mut b) = (0, 0);
    while out.len() < n && (a < ucand.len() || b < cand.len()) {
        let take_user = b >= cand.len() || (a < ucand.len() && ucand[a].0 <= cand[b].0);
        let w = if take_user {
            a += 1;
            ucand[a - 1].2
        } else {
            b += 1;
            cand[b - 1].2
        };
        if seen.insert(w) {
            out.push(apply_case(word.trim(), w));
        }
    }
    out
}

// ---------------------------------------------------------------- Silbentrennung (Liang)

struct Patterns {
    map: HashMap<String, Box<[u8]>>,
    maxlen: usize,
    left: usize,
    right: usize,
}

fn load_patterns(gz: &[u8], left: usize, right: usize) -> Patterns {
    let mut map = HashMap::new();
    let mut maxlen = 0;
    for line in gunzip(gz).lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        let (mut letters, mut vals, mut pending) = (String::new(), Vec::new(), 0u8);
        for ch in line.chars() {
            if let Some(dg) = ch.to_digit(10) {
                pending = dg as u8;
            } else {
                vals.push(pending);
                pending = 0;
                letters.push(ch);
            }
        }
        vals.push(pending);
        maxlen = maxlen.max(letters.chars().count());
        map.insert(letters, vals.into_boxed_slice());
    }
    Patterns { map, maxlen, left, right }
}

fn patterns(l: Lang) -> &'static Patterns {
    static DE: OnceLock<Patterns> = OnceLock::new();
    static EN: OnceLock<Patterns> = OnceLock::new();
    match l {
        Lang::En => EN.get_or_init(|| load_patterns(HYPH_EN_GZ, 2, 3)),
        _ => DE.get_or_init(|| load_patterns(HYPH_DE_GZ, 2, 2)),
    }
}

/// Trennstellen eines reinen Buchstabenwortes (Index = Trennung vor diesem Zeichen).
fn liang(word: &[char], p: &Patterns) -> Vec<usize> {
    let n = word.len();
    if n < p.left + p.right {
        return Vec::new();
    }
    let mut w: Vec<char> = Vec::with_capacity(n + 2);
    w.push('.');
    w.extend(word.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)));
    w.push('.');
    let mut vals = vec![0u8; w.len() + 1];
    let mut key = String::new();
    for i in 0..w.len() {
        key.clear();
        for l in 1..=p.maxlen.min(w.len() - i) {
            key.push(w[i + l - 1]);
            if let Some(v) = p.map.get(key.as_str()) {
                for (k, &x) in v.iter().enumerate() {
                    if vals[i + k] < x {
                        vals[i + k] = x;
                    }
                }
            }
        }
    }
    // Trennung vor Wortzeichen c entspricht vals[c + 1]
    (p.left.max(1)..n).filter(|&c| n - c >= p.right && vals[c + 1] % 2 == 1).collect()
}

/// Sprache wählen: Umlaut/ß -> Deutsch; nur im englischen Wörterbuch bekannt -> Englisch; sonst Deutsch.
fn pick_lang(lc: &str) -> Lang {
    if lc.chars().any(|c| matches!(c, 'ä' | 'ö' | 'ü' | 'ß')) {
        return Lang::De;
    }
    let d = dicts();
    if d.en.contains(lc) && !d.de.contains(lc) {
        Lang::En
    } else {
        Lang::De
    }
}

/// Erlaubte Trennstellen als char-Index (Trennung vor diesem Zeichen); Sprache wird je Wort erraten.
pub fn hyphenate(word: &str) -> Vec<usize> {
    hyphenate_in(word, Scope::Auto)
}

/// Wie [`hyphenate`] für eine bestimmte Sprache: Deutsch und Englisch über Trennmuster, die übrigen Sprachen über
/// Silbenregeln. Bei [`Scope::Skip`] gibt es nur die Stellen hinter Bindestrichen.
pub fn hyphenate_in(word: &str, sc: Scope) -> Vec<usize> {
    let c: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_alphabetic() {
            i += 1;
            continue;
        }
        let mut e = i;
        while e < c.len() && c[e].is_alphabetic() {
            e += 1;
        }
        let seg = &c[i..e];
        let breaks = match sc {
            Scope::Skip => Vec::new(),
            Scope::Lang(l) if !l.has_dictionary() => small::hyphenate(seg, l),
            Scope::Lang(Lang::En) => liang(seg, patterns(Lang::En)),
            _ => {
                let s: String = seg.iter().collect();
                liang(seg, patterns(pick_lang(&lower(&s))))
            }
        };
        out.extend(breaks.into_iter().map(|x| x + i));
        // Bindestrich selbst ist auch eine Trennstelle (danach)
        if e + 1 < c.len() && c[e] == '-' && c[e + 1].is_alphabetic() {
            out.push(e + 1);
        }
        i = e;
    }
    out
}

// ---------------------------------------------------------------- Autokorrektur

/// Ergebnis einer Autokorrektur.
///
/// Der Aufrufer löscht `remove` Zeichen vor der Schreibmarke und fügt `insert` ein. Ist
/// `consume_typed` wahr, wurde das getippte Zeichen bereits in die Korrektur eingearbeitet (typografische
/// Anführungszeichen) und darf NICHT zusätzlich eingefügt werden; sonst fügt der Aufrufer es danach ein.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    pub remove: usize,
    pub insert: String,
    pub consume_typed: bool,
}

/// Häufige Tippfehler: (falsch kleingeschrieben, richtig). Beim Laden aus dem Wörterbuch ausgeblendet.
const TYPOS: &[(&str, &str)] = &[
    // Deutsch
    ("dsa", "das"), ("adss", "dass"), ("nciht", "nicht"), ("nihct", "nicht"), ("ihc", "ich"),
    ("udn", "und"), ("mcih", "mich"), ("dcih", "dich"), ("sihc", "sich"), ("ncoh", "noch"),
    ("abre", "aber"), ("wnen", "wenn"), ("eienr", "einer"), ("eien", "eine"), ("habne", "haben"),
    ("htate", "hatte"), ("wsa", "was"), ("sidn", "sind"), ("vielliecht", "vielleicht"),
    ("vileicht", "vielleicht"), ("villeicht", "vielleicht"), ("jezt", "jetzt"), ("jetz", "jetzt"),
    ("allso", "also"), ("alos", "also"), ("wiel", "weil"), ("wirklcih", "wirklich"),
    ("wiklich", "wirklich"), ("eigentlcih", "eigentlich"), ("natürlcih", "natürlich"),
    ("deshlab", "deshalb"), ("desshalb", "deshalb"), ("schno", "schon"), ("dnan", "dann"),
    ("dnake", "danke"), ("mti", "mit"), ("vno", "von"), ("zmu", "zum"), ("zru", "zur"),
    ("auhc", "auch"), ("acuh", "auch"), ("odre", "oder"), ("kien", "kein"), ("imemr", "immer"),
    ("immre", "immer"), ("imer", "immer"), ("heuet", "heute"),
    // Englisch
    ("teh", "the"), ("hte", "the"), ("adn", "and"), ("nad", "and"), ("taht", "that"),
    ("thta", "that"), ("waht", "what"), ("wiht", "with"), ("wtih", "with"), ("jsut", "just"),
    ("recieve", "receive"), ("recieved", "received"), ("seperate", "separate"),
    ("definately", "definitely"), ("occured", "occurred"), ("untill", "until"),
    ("thier", "their"), ("becuase", "because"), ("beacuse", "because"), ("alot", "a lot"),
    ("dont", "don't"), ("didnt", "didn't"), ("doesnt", "doesn't"), ("isnt", "isn't"),
    ("wasnt", "wasn't"), ("couldnt", "couldn't"), ("wouldnt", "wouldn't"),
    ("shouldnt", "shouldn't"), ("freind", "friend"), ("beleive", "believe"), ("wierd", "weird"),
    ("tommorow", "tomorrow"), ("goverment", "government"), ("neccessary", "necessary"),
    ("begining", "beginning"), ("yuo", "you"), ("yoru", "your"), ("peopel", "people"),
    ("poeple", "people"),
];

/// Häufige Tippfehler weiterer Sprachen (nur Autokorrektur; selbst erstellt).
const TYPOS_FR: &[(&str, &str)] = &[("jai", "j'ai"), ("sil", "s'il"), ("quil", "qu'il"), ("tres", "très"), ("deja", "déjà"), ("apres", "après"), ("ete", "été"), ("voila", "voilà"), ("francais", "français"), ("mercie", "merci"), ("bonjoure", "bonjour"), ("beacoup", "beaucoup"), ("beaucop", "beaucoup")];
const TYPOS_ES: &[(&str, &str)] = &[("tambien", "también"), ("mas", "más"), ("ahi", "ahí"), ("aqui", "aquí"), ("asi", "así"), ("despues", "después"), ("estan", "están"), ("espanol", "español"), ("senor", "señor"), ("manana", "mañana"), ("graciaz", "gracias"), ("porfavor", "por favor"), ("aver", "a ver"), ("haber si", "a ver si")];
const TYPOS_IT: &[(&str, &str)] = &[("perche", "perché"), ("piu", "più"), ("gia", "già"), ("cosi", "così"), ("pero", "però"), ("citta", "città"), ("qual'è", "qual è"), ("un'po", "un po'"), ("grazzie", "grazie"), ("ciaoo", "ciao"), ("sopratutto", "soprattutto"), ("qualcheduno", "qualcuno")];
const TYPOS_NL: &[(&str, &str)] = &[("mischien", "misschien"), ("nogsteeds", "nog steeds"), ("asjeblieft", "alsjeblieft"), ("alsjebleift", "alsjeblieft"), ("hoeveal", "hoeveel"), ("bedakt", "bedankt"), ("vandaa", "vandaag")];
const TYPOS_PT: &[(&str, &str)] = &[("voce", "você"), ("tambem", "também"), ("nao", "não"), ("ate", "até"), ("so", "só"), ("ja", "já"), ("entao", "então"), ("obrigdo", "obrigado"), ("porfavor", "por favor"), ("agente", "a gente"), ("mt", "muito")];

/// Index in [`TYPOS`], ab dem die englischen Einträge beginnen.
fn typos_en_start() -> usize {
    TYPOS.iter().position(|t| t.0 == "teh").unwrap_or(0)
}

/// Tippfehlertabelle für eine Sprachkennung (leer = Deutsch und Englisch zusammen).
pub fn typo_table(tag: &str) -> &'static [(&'static str, &'static str)] {
    match Scope::from_tag(tag) {
        Scope::Lang(Lang::De) => &TYPOS[..typos_en_start()],
        Scope::Lang(Lang::En) => &TYPOS[typos_en_start()..],
        Scope::Lang(Lang::Fr) => TYPOS_FR,
        Scope::Lang(Lang::Es) => TYPOS_ES,
        Scope::Lang(Lang::It) => TYPOS_IT,
        Scope::Lang(Lang::Nl) => TYPOS_NL,
        Scope::Lang(Lang::Pt) => TYPOS_PT,
        Scope::Skip => &[],
        Scope::Auto => TYPOS,
    }
}

fn typo_fix_in(lc: &str, tag: &str) -> Option<&'static str> {
    typo_table(tag).iter().find(|t| t.0 == lc && t.1 != lc).map(|t| t.1)
}

/// Kürzel, nach deren Punkt kein neuer Satz beginnt.
const ABKUERZUNGEN: &[&str] = &[
    "bzw", "usw", "ca", "vgl", "nr", "etc", "evtl", "ggf", "ggfs", "inkl", "max", "min", "str", "dr",
    "prof", "abb", "tel", "bzgl", "sog", "bspw", "mr", "mrs", "ms", "st", "vs", "mio", "mrd", "hrsg",
    "engl", "dt", "frz", "bd", "kap", "abs", "art", "vol", "no", "fig", "sen", "jun", "fa", "hr", "fr",
];

/// Ist `lc` (klein, ohne Punkt) eine bekannte Abkürzung?
pub(crate) fn is_abbrev(lc: &str) -> bool {
    ABKUERZUNGEN.contains(&lc)
}

const OEFFNER: &str = "\"„‚“‘'([{«»¡¿";
const SCHLIESSER: &str = "\"“”‘’')]}«»";

fn is_boundary(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '…')
}

/// Beginnt an Position `s` (Wortanfang) ein neuer Satz?
pub(crate) fn satzanfang(c: &[char], s: usize, extra: &[String]) -> bool {
    let mut j = s;
    while j > 0 && OEFFNER.contains(c[j - 1]) {
        j -= 1;
    }
    if j == 0 {
        return true;
    }
    let ws_ende = j;
    while j > 0 && c[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == ws_ende {
        return false;
    }
    if j == 0 {
        return true;
    }
    while j > 0 && SCHLIESSER.contains(c[j - 1]) {
        j -= 1;
    }
    if j == 0 || !matches!(c[j - 1], '.' | '!' | '?' | '…') {
        return false;
    }
    if c[j - 1] == '.' {
        // Wort vor dem Punkt: Ordnungszahl, "z.B.", Kürzel, Einzelbuchstabe -> kein Satzende
        let mut k = j - 1;
        while k > 0 && !c[k - 1].is_whitespace() {
            k -= 1;
        }
        let tok: String = c[k..j - 1].iter().collect::<String>().to_lowercase();
        let tok = tok.trim_start_matches(|ch: char| OEFFNER.contains(ch));
        if tok.is_empty()
            || tok.ends_with(|ch: char| ch.is_ascii_digit())
            || tok.contains('.')
            || tok.chars().count() <= 1
            || ABKUERZUNGEN.contains(&tok)
            || extra.iter().any(|x| x.trim().trim_end_matches('.').to_lowercase() == tok)
        {
            return false;
        }
    }
    true
}

/// Zwei Großbuchstaben am Wortanfang ("HAllo" -> "Hallo").
fn zwei_grossbuchstaben(w: &str) -> Option<String> {
    let c: Vec<char> = w.chars().collect();
    if c.len() >= 4 && c[0].is_uppercase() && c[1].is_uppercase() && c[2..].iter().all(|x| x.is_lowercase()) {
        let rest: String = c[1..].iter().collect();
        return Some(format!("{}{}", c[0], rest.to_lowercase()));
    }
    None
}

/// Schalter der AutoKorrektur beim Tippen (Extras ▸ AutoKorrektur-Optionen).
#[derive(Clone, Debug, PartialEq)]
pub struct AcOpts {
    /// Ersetzungstabelle: Symbole (`(c)`, `->`, `...`, Brüche) und häufige Tippfehler.
    pub replace: bool,
    /// `--` zu Gedankenstrich.
    pub dash: bool,
    /// Jeden Satz mit Großbuchstaben beginnen.
    pub sentence: bool,
    /// Zwei Großbuchstaben am Wortanfang korrigieren.
    pub two_caps: bool,
    /// Doppelte / einfache Anführungszeichen ersetzen.
    pub dbl: bool,
    pub sgl: bool,
    /// Zeichen: doppelt öffnend, doppelt schließend, einfach öffnend, einfach schließend.
    pub quotes: [char; 4],
    /// Ausnahmen: Abkürzungen (danach beginnt kein neuer Satz) und Wörter, die zwei Großbuchstaben behalten dürfen.
    pub abbr: Vec<String>,
    pub keep_caps: Vec<String>,
    /// Beim Tippen von der Oberfläche ausgewertet: Internetadressen verlinken, `*fett*`/`_unterstrichen_`,
    /// Ordnungszahlen hochstellen, Aufzählung bei „- “ und „1. “, Linie bei „---“ + Enter.
    pub url: bool,
    pub bold: bool,
    pub ordinal: bool,
    pub list: bool,
    pub rule: bool,
    /// Sprache der Textstelle (BCP-47, z. B. „fr-FR“) für die Tippfehlertabelle; leer = Deutsch und Englisch.
    pub lang: String,
}

impl Default for AcOpts {
    fn default() -> Self {
        AcOpts { replace: true, dash: true, sentence: true, two_caps: true, dbl: true, sgl: true, quotes: ['„', '“', '‚', '‘'], abbr: Vec::new(), keep_caps: Vec::new(), url: true, bold: true, ordinal: false, list: false, rule: false, lang: String::new() }
    }
}

/// Autokorrektur beim Tippen mit den Vorgaben. Siehe [`autocorrect_with`].
pub fn autocorrect(before: &str, typed: char) -> Option<Correction> {
    autocorrect_with(before, typed, &AcOpts::default())
}

/// Autokorrektur beim Tippen. `before` = Absatztext bis zur Schreibmarke (ohne `typed`).
///
/// - `"` und `'`: typografische Anführungszeichen (Art aus `o.quotes`), `consume_typed = true`.
/// - Bei Wortgrenzen (Leerzeichen, Satzzeichen): Symbole (`--`, `(c)`, `(r)`, `(tm)`, `->`, `<-`, `=>`,
///   `...`, `1/2` ...), Tippfehlerliste, "HAllo" -> "Hallo", Satzanfang groß – je nach Schaltern in `o`. Hier ist
///   `consume_typed = false`: der Aufrufer fügt `typed` nach dem Ersatz ein.
pub fn autocorrect_with(before: &str, typed: char, o: &AcOpts) -> Option<Correction> {
    let c: Vec<char> = before.chars().collect();
    // Anführungszeichen
    if typed == '"' || typed == '\'' {
        if (typed == '"' && !o.dbl) || (typed == '\'' && !o.sgl) {
            return None;
        }
        let [d0, d1, s0, s1] = o.quotes;
        let oeffnend = c.last().is_none_or(|&p| p.is_whitespace() || "([{–—„‚«/".contains(p) || p == d0 || p == s0);
        let z = if typed == '"' {
            if oeffnend { d0 } else { d1 }
        } else if oeffnend {
            s0
        } else {
            let offen = c.iter().filter(|&&x| x == s0).count() > c.iter().filter(|&&x| x == s1).count();
            if offen { s1 } else { '’' }
        };
        // Apostroph mitten im Wort ("geht's") nicht ersetzen, wenn kein einfaches Anfangszeichen offen ist
        return Some(Correction { remove: 0, insert: z.to_string(), consume_typed: true });
    }
    if !is_boundary(typed) {
        return None;
    }
    // Block ab dem letzten Leerzeichen
    let ts = c.iter().rposition(|x| x.is_whitespace()).map_or(0, |p| p + 1);
    let tok: String = c[ts..].iter().collect();
    let tl = tok.to_lowercase();
    let tn = tok.chars().count();
    // Symbole am Blockende
    if o.replace && !(typed == '.' && tok.ends_with('.')) {
        const SYM: &[(&str, &str)] = &[
            ("(c)", "©"), ("(r)", "®"), ("(tm)", "™"), ("->", "→"), ("<-", "←"), ("=>", "⇒"), ("...", "…"),
        ];
        for &(pat, rep) in SYM {
            if tl.ends_with(pat) && !(pat == "..." && tl.ends_with("....")) {
                return Some(Correction { remove: pat.chars().count(), insert: rep.to_string(), consume_typed: false });
            }
        }
    }
    if o.dash && !(typed == '.' && tok.ends_with('.')) {
        // "--" im Block (nicht "---")
        let tc: Vec<char> = tok.chars().collect();
        if let Some(p) = (0..tc.len().saturating_sub(1)).rev().find(|&i| tc[i] == '-' && tc[i + 1] == '-') {
            let davor = p > 0 && tc[p - 1] == '-';
            let danach = p + 2 < tc.len() && (tc[p + 2] == '-' || tc[p + 2] == '>');
            if !davor && !danach {
                let rest: String = tc[p + 2..].iter().collect();
                return Some(Correction { remove: tn - p, insert: format!("–{rest}"), consume_typed: false });
            }
        }
    }
    // Brüche
    let bruch = match tok.as_str() {
        "1/2" => Some("½"),
        "1/4" => Some("¼"),
        "3/4" => Some("¾"),
        _ => None,
    };
    if let (Some(b), true) = (bruch, o.replace) {
        return Some(Correction { remove: 3, insert: b.to_string(), consume_typed: false });
    }
    // Wort am Ende
    let mut s = c.len();
    while s > 0 && c[s - 1].is_alphabetic() {
        s -= 1;
    }
    if s == c.len() {
        return None;
    }
    if s > 0 {
        let p = c[s - 1];
        if p.is_alphanumeric() || matches!(p, '-' | '/' | '@' | '.' | '_' | '\'' | '\u{2019}' | ':' | '#' | '&') {
            return None;
        }
    }
    let orig: String = c[s..].iter().collect();
    let mut w = match o.replace.then(|| typo_fix_in(&lower(&orig), &o.lang)).flatten() {
        Some(r) => apply_case(&orig, r),
        None => orig.clone(),
    };
    if o.two_caps && !o.keep_caps.iter().any(|k| k.trim() == w) {
        if let Some(f) = zwei_grossbuchstaben(&w) {
            w = f;
        }
    }
    let first = w.chars().next()?;
    if o.sentence && first.is_lowercase() && w.chars().count() >= 2 && satzanfang(&c, s, &o.abbr) {
        w = capitalize(&w);
    }
    (w != orig).then(|| Correction { remove: c.len() - s, insert: w, consume_typed: false })
}

/// Wendet die AutoKorrektur auf fertigen Text an („Anwenden“ auf Auswahl oder Dokument): Der Text wird so
/// behandelt, als würde er getippt. Liefert die Ersetzungen als `(Zeichenabstand, entfernte Zeichen, Ersatz)` in
/// aufsteigender Reihenfolge, bezogen auf den Eingabetext; sie überlappen nicht.
pub fn autocorrect_text(text: &str, o: &AcOpts) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut last_end = 0usize;
    for i in 0..=chars.len() {
        let before: String = chars[..i].iter().collect();
        match chars.get(i).copied() {
            // gerade Anführungszeichen im Text werden ersetzt
            Some(q @ ('"' | '\'')) => {
                if let Some(cor) = autocorrect_with(&before, q, o) {
                    if i >= last_end {
                        out.push((i, 1, cor.insert));
                        last_end = i + 1;
                    }
                }
            }
            Some(ch) if is_boundary(ch) => {
                if let Some(cor) = autocorrect_with(&before, ch, o) {
                    let start = i.saturating_sub(cor.remove);
                    if start >= last_end && !cor.consume_typed {
                        out.push((start, cor.remove, cor.insert));
                        last_end = i;
                    }
                }
            }
            // Textende wie ein folgendes Leerzeichen behandeln
            None if chars.last().is_some_and(|c| c.is_alphabetic()) => {
                if let Some(cor) = autocorrect_with(&before, ' ', o) {
                    let start = i.saturating_sub(cor.remove);
                    if start >= last_end {
                        out.push((start, cor.remove, cor.insert));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------- Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechtschreibung() {
        for w in ["Haus", "Häuser", "Fahrrad", "Hausboot", "the", "Hallo,", "E-Mail", "USA", "2024", "geht's"] {
            assert!(is_correct(w), "{w} sollte richtig sein");
        }
        for w in ["Huas", "teh", "Fahrrdd", "Xqzvbn"] {
            assert!(!is_correct(w), "{w} sollte falsch sein");
        }
        assert!(suggest("Huas", 5).contains(&"Haus".to_string()), "{:?}", suggest("Huas", 5));
        assert!(suggest("teh", 5).contains(&"the".to_string()));
        assert_eq!(suggest("Huas", 1), vec!["Haus".to_string()]);
    }

    #[test]
    fn benutzerwort_und_bereiche() {
        set_user_words(vec![]);
        assert!(!is_correct("Zorkblatt"));
        add_user_word("Zorkblatt");
        add_user_word("zorkblatt");
        assert!(is_correct("Zorkblatt") && is_correct("zorkblatt"));
        assert_eq!(user_words(), vec!["Zorkblatt".to_string()]);
        // Zeichen-, nicht Byte-Indizes (ä = 1 Zeichen)
        let r = misspelled("Größe Huas www.beispiel.de x@y.de gut");
        assert_eq!(r, vec![(6, 10)], "{r:?}");
        set_user_words(vec![]);
    }

    #[test]
    fn silbentrennung() {
        assert_eq!(hyphenate("Silbentrennung"), vec![3, 6, 10]);
        assert!(hyphenate("Haus").is_empty() || hyphenate("Haus").iter().all(|&i| (2..=2).contains(&i)));
        assert!(!hyphenate("international").is_empty());
        // Bindestrich: Trennung danach
        assert!(hyphenate("Wort-Teil").contains(&5));
    }

    #[test]
    fn autokorrektur() {
        let k = |r: usize, i: &str| Some(Correction { remove: r, insert: i.to_string(), consume_typed: false });
        assert_eq!(autocorrect("a --", ' '), k(2, "–"));
        assert_eq!(autocorrect("Copyright (c)", ' '), k(3, "©"));
        assert_eq!(autocorrect("(R)", ' '), k(3, "®"));
        assert_eq!(autocorrect("Name(tm)", '.'), k(4, "™"));
        assert_eq!(autocorrect("a ->", ' '), k(2, "→"));
        assert_eq!(autocorrect("a <-", ' '), k(2, "←"));
        assert_eq!(autocorrect("a =>", ' '), k(2, "⇒"));
        assert_eq!(autocorrect("Hm...", ' '), k(3, "…"));
        assert_eq!(autocorrect("1/2", ' '), k(3, "½"));
        assert_eq!(autocorrect("Ich mag dsa", ' '), k(3, "das"));
        assert_eq!(autocorrect("dsa", ' '), k(3, "Das"));
        assert_eq!(autocorrect("Nciht", ' '), k(5, "Nicht"));
        assert_eq!(autocorrect("Ist es teh", ' '), k(3, "the"));
        assert_eq!(autocorrect("HAllo", ' '), k(5, "Hallo"));
        assert_eq!(autocorrect("Das ist gut. neuer", ' '), k(5, "Neuer"));
        assert_eq!(autocorrect("hallo", ' '), k(5, "Hallo"));
        assert_eq!(autocorrect("Das ist gut", ' '), None);
        assert_eq!(autocorrect("z.B. neuer", ' '), None);
        assert_eq!(autocorrect("am 1. mai", ' '), None);
        assert_eq!(autocorrect("ÖPNV", ' '), None);
        let q = |i: &str| Some(Correction { remove: 0, insert: i.to_string(), consume_typed: true });
        assert_eq!(autocorrect("", '"'), q("„"));
        assert_eq!(autocorrect("Er sagt \u{201e}Hallo", '"'), q("“"));
        assert_eq!(autocorrect("Er sagt ", '\''), q("‚"));
        assert_eq!(autocorrect("Er sagt ‚Hallo", '\''), q("‘"));
        assert_eq!(autocorrect("geht", '\''), q("’"));
    }

    #[test]
    fn autokorrektur_mit_schaltern() {
        let aus = AcOpts { replace: false, dash: false, sentence: false, two_caps: false, dbl: false, sgl: false, ..AcOpts::default() };
        assert_eq!(autocorrect_with("a --", ' ', &aus), None);
        assert_eq!(autocorrect_with("(c)", ' ', &aus), None);
        assert_eq!(autocorrect_with("Ich mag dsa", ' ', &aus), None);
        assert_eq!(autocorrect_with("hallo", ' ', &aus), None);
        assert_eq!(autocorrect_with("HAllo", ' ', &aus), None);
        assert_eq!(autocorrect_with("", '"', &aus), None);
        // Anführungszeichen-Art
        let fr = AcOpts { quotes: ['»', '«', '›', '‹'], ..AcOpts::default() };
        assert_eq!(autocorrect_with("", '"', &fr).map(|c| c.insert), Some("»".into()));
        assert_eq!(autocorrect_with("Er sagt »Hallo", '"', &fr).map(|c| c.insert), Some("«".into()));
        // Ausnahmen
        let ab = AcOpts { abbr: vec!["Hrsg.".into()], keep_caps: vec!["HAllo".into()], ..AcOpts::default() };
        assert_eq!(autocorrect_with("Hrsg. neuer", ' ', &ab), None);
        assert_eq!(autocorrect_with("HAllo", ' ', &ab), None);
    }

    #[test]
    fn autokorrektur_auf_fertigen_text() {
        let r = autocorrect_text("dsa ist \"gut\" -- ja. neuer Satz", &AcOpts::default());
        let mut t: Vec<char> = "dsa ist \"gut\" -- ja. neuer Satz".chars().collect();
        for (p, n, ins) in r.iter().rev() {
            t.splice(*p..*p + *n, ins.chars());
        }
        let t: String = t.into_iter().collect();
        assert_eq!(t, "Das ist „gut“ – ja. Neuer Satz");
        assert!(autocorrect_text("", &AcOpts::default()).is_empty());
        assert!(autocorrect_text("Alles gut.", &AcOpts::default()).is_empty());
    }

    #[test]
    fn importiertes_woerterbuch_prueft_streng() {
        let e = super::super::userdict::parse_hunspell("SFX S Y 1\nSFX S 0 s .\n", "2\nchat/S\nl'ami\n").unwrap();
        let text: &'static str = Box::leak(e.words.join("\n").into_boxed_str());
        let imp = Dict::from_text(text, &HashSet::new());
        let base = Dict::from_text("", &HashSet::new());
        assert!(strict_known("chats", &base, &imp));
        assert!(strict_known("chat", &base, &imp));
        // lautlich möglich, aber nicht im Wörterbuch: mit Import ein Fehler
        assert!(!strict_known("chien", &base, &imp));
        assert!(strict_known("l'chat", &base, &imp));
    }
}
