//! Zahlenformate für Tabellenzellen: Kategorien, Formatcodes (deutsche Schreibweise), Anzeige und Zahlenerkennung.
//!
//! Ein Zellwert ist eine Zahl (`f64`). Datum und Uhrzeit sind Seriennummern: Tage seit dem 30.12.1899 (Nachkommastellen =
//! Tageszeit). Wahrheitswerte sind 1/0. Das Format ([`NumFmt`]) legt nur die Anzeige fest; maßgeblich ist der
//! Formatcode (`code`), z. B. `#.##0,00 €`, `0,0%`, `TT.MM.JJJJ`, `hh:mm`, `0,00E+00`, `# ??/??`, `[Rot]-0,00`.
//!
//! Codes: `0` Pflichtstelle, `#` optionale Stelle, `.` Tausendertrenner, `,` Dezimalkomma, `%` Prozent (mal 100),
//! `E+00` Exponent, `?/?` Bruch, `"Text"` oder `\x` Festtext, `;` trennt Abschnitte (positiv; negativ; null),
//! `[Rot]` färbt den Abschnitt. Datum: `JJJJ JJ MMMM MMM MM M TTTT TTT TT T`; Uhrzeit: `hh h mm m ss s` (Klein: Minute/Sekunde).

use serde::{Deserialize, Serialize};

/// Kategorie des Zahlenformats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NumCat {
    #[default]
    Standard,
    Zahl,
    Prozent,
    Waehrung,
    Datum,
    Uhrzeit,
    Wissenschaftlich,
    Bruch,
    Wahrheitswert,
    Text,
    /// Eigener Formatcode.
    Benutzer,
}

impl NumCat {
    pub const ALLE: [NumCat; 10] = [NumCat::Standard, NumCat::Zahl, NumCat::Prozent, NumCat::Waehrung, NumCat::Datum, NumCat::Uhrzeit, NumCat::Wissenschaftlich, NumCat::Bruch, NumCat::Wahrheitswert, NumCat::Text];

    pub fn name(self) -> &'static str {
        match self {
            NumCat::Standard => "Standard",
            NumCat::Zahl => "Zahl",
            NumCat::Prozent => "Prozent",
            NumCat::Waehrung => "Währung",
            NumCat::Datum => "Datum",
            NumCat::Uhrzeit => "Uhrzeit",
            NumCat::Wissenschaftlich => "Wissenschaftlich",
            NumCat::Bruch => "Bruch",
            NumCat::Wahrheitswert => "Wahrheitswert",
            NumCat::Text => "Text",
            NumCat::Benutzer => "Benutzerdefiniert",
        }
    }
}

/// Zahlenformat einer Zelle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NumFmt {
    pub cat: NumCat,
    /// Dezimalstellen (bei Bruch: Stellen des Nenners).
    pub dec: u8,
    pub thousands: bool,
    /// Negative Zahlen rot.
    pub neg_red: bool,
    /// Währungszeichen.
    pub currency: String,
    /// Formatcode; leer = Standard.
    pub code: String,
}

impl Default for NumFmt {
    fn default() -> Self {
        NumFmt { cat: NumCat::Standard, dec: 2, thousands: false, neg_red: false, currency: "€".into(), code: String::new() }
    }
}

/// Anzeige eines Werts.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub text: String,
    /// In Rot anzeigen (negativ mit „negative rot“ bzw. `[Rot]`).
    pub red: bool,
}

/// Ergebnis der Zahlenerkennung.
#[derive(Clone, Debug, PartialEq)]
pub struct Recognized {
    pub v: f64,
    pub fmt: NumFmt,
}

pub const DATE_CODES: [&str; 6] = ["TT.MM.JJJJ", "TT.MM.JJ", "TTTT, T. MMMM JJJJ", "T. MMM JJJJ", "JJJJ-MM-TT", "MM/JJJJ"];
pub const TIME_CODES: [&str; 4] = ["hh:mm:ss", "hh:mm", "hh:mm:ss,00", "hh:mm \"Uhr\""];

impl NumFmt {
    /// Format aus Kategorie und Optionen (setzt den Formatcode).
    pub fn build(cat: NumCat, dec: u8, thousands: bool, neg_red: bool, currency: &str) -> NumFmt {
        let dec = dec.min(15);
        let currency = if currency.trim().is_empty() { "€".to_string() } else { currency.trim().to_string() };
        let num = |th: bool| {
            let mut s = if th { "#.##0".to_string() } else { "0".to_string() };
            if dec > 0 {
                s.push(',');
                s.push_str(&"0".repeat(dec as usize));
            }
            s
        };
        let red = |pos: String| if neg_red { format!("{pos};[Rot]-{pos}") } else { pos };
        let code = match cat {
            NumCat::Standard => String::new(),
            NumCat::Zahl => red(num(thousands)),
            NumCat::Prozent => red(format!("{}%", num(false))),
            NumCat::Waehrung => red(format!("{} {}", num(thousands), currency)),
            NumCat::Datum => DATE_CODES[0].to_string(),
            NumCat::Uhrzeit => TIME_CODES[0].to_string(),
            NumCat::Wissenschaftlich => red(format!("{}E+00", num(false))),
            NumCat::Bruch => if dec >= 2 { "# ??/??".into() } else { "# ?/?".into() },
            NumCat::Wahrheitswert => "Wahrheitswert".into(),
            NumCat::Text => "@".into(),
            NumCat::Benutzer => String::new(),
        };
        NumFmt { cat, dec, thousands, neg_red, currency, code }
    }

    /// Format zu einem Formatcode (erkennt die Kategorie und die Optionen).
    pub fn from_code(code: &str) -> NumFmt {
        let code = code.trim();
        let mut f = NumFmt { code: code.to_string(), ..NumFmt::default() };
        if code.is_empty() || code.eq_ignore_ascii_case("standard") {
            f.code.clear();
            return f;
        }
        if code == "@" {
            f.cat = NumCat::Text;
            return f;
        }
        if code.eq_ignore_ascii_case("wahrheitswert") {
            f.cat = NumCat::Wahrheitswert;
            return f;
        }
        let bare = strip_literals(code);
        let date = bare.contains("JJ") || bare.contains("TT") || bare.contains("MMM") || (bare.contains("MM") && !bare.contains('h'));
        let time = bare.contains('h') || bare.contains("ss");
        if date {
            f.cat = NumCat::Datum;
            return f;
        }
        if time {
            f.cat = NumCat::Uhrzeit;
            return f;
        }
        let first = split_sections(code).into_iter().next().unwrap_or_default();
        let fb = strip_literals(&first);
        f.neg_red = code.contains("[Rot]") || code.contains("[Red]");
        f.thousands = fb.contains('.');
        f.dec = fb.split(',').nth(1).map(|d| d.chars().take_while(|c| matches!(c, '0' | '#')).count()).unwrap_or(0).min(15) as u8;
        f.cat = if fb.contains("E+") || fb.contains("E-") {
            NumCat::Wissenschaftlich
        } else if fb.contains('/') && fb.contains('?') {
            f.dec = (fb.rsplit('/').next().map(|d| d.chars().filter(|c| *c == '?').count()).unwrap_or(1)).clamp(1, 3) as u8;
            NumCat::Bruch
        } else if fb.contains('%') {
            NumCat::Prozent
        } else if first.contains('€') || first.contains('$') || first.contains("EUR") {
            for cur in ["€", "$", "EUR"] {
                if first.contains(cur) {
                    f.currency = cur.to_string();
                    break;
                }
            }
            NumCat::Waehrung
        } else {
            NumCat::Zahl
        };
        f
    }

    pub fn is_standard(&self) -> bool {
        self.code.is_empty() && matches!(self.cat, NumCat::Standard)
    }

    /// Zahlen und Daten rechtsbündig setzen?
    pub fn right_aligned(&self) -> bool {
        !matches!(self.cat, NumCat::Text)
    }
}

// ---------------------------------------------------------------- Hilfen für Codes

/// Teilt an `;` außerhalb von Anführungszeichen und eckigen Klammern.
fn split_sections(code: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut q, mut br) = (false, false);
    let mut esc = false;
    for ch in code.chars() {
        if esc {
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            q = !q;
        } else if ch == '[' && !q {
            br = true;
        } else if ch == ']' && !q {
            br = false;
        } else if ch == ';' && !q && !br {
            out.push(String::new());
            continue;
        }
        if let Some(l) = out.last_mut() {
            l.push(ch);
        }
    }
    out
}

/// Code ohne Festtext in Anführungszeichen, ohne `\x` und ohne `[...]`.
fn strip_literals(code: &str) -> String {
    let mut out = String::new();
    let (mut q, mut br, mut esc) = (false, false, false);
    for ch in code.chars() {
        if esc {
            esc = false;
        } else if ch == '\\' && !q {
            esc = true;
        } else if ch == '"' {
            q = !q;
        } else if ch == '[' && !q {
            br = true;
        } else if ch == ']' && !q {
            br = false;
        } else if !q && !br {
            out.push(ch);
        }
    }
    out
}

/// Zerlegt einen Abschnitt in Vorspann, Zahlenmuster und Nachspann (Festtexte ausgewertet) und liefert, ob eine Farbe
/// `[Rot]` gesetzt war.
fn parse_section(sec: &str) -> (String, String, String, bool) {
    let mut red = false;
    let mut pre = String::new();
    let mut run = String::new();
    let mut post = String::new();
    let mut state = 0; // 0 vor, 1 im Lauf, 2 nach
    let ch: Vec<char> = sec.chars().collect();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        let lit: Option<String> = match c {
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < ch.len() && ch[i] != '"' {
                    s.push(ch[i]);
                    i += 1;
                }
                Some(s)
            }
            '\\' => {
                i += 1;
                ch.get(i).map(|c| c.to_string())
            }
            '[' => {
                let mut s = String::new();
                i += 1;
                while i < ch.len() && ch[i] != ']' {
                    s.push(ch[i]);
                    i += 1;
                }
                if s.eq_ignore_ascii_case("rot") || s.eq_ignore_ascii_case("red") {
                    red = true;
                }
                Some(String::new())
            }
            _ => None,
        };
        if let Some(l) = lit {
            if state == 1 {
                state = 2;
            }
            if state == 0 {
                pre.push_str(&l);
            } else {
                post.push_str(&l);
            }
            i += 1;
            continue;
        }
        // Leerzeichen zwischen Ganzzahl und Bruch („# ?/?“) gehört zum Muster
        let frac_space = c == ' ' && state == 1 && matches!(ch.get(i + 1), Some('?' | '#' | '0')) && ch[i + 1..].contains(&'/');
        let in_run = frac_space || matches!(c, '0' | '#' | '?' | '.' | ',' | '/' | '%' | 'E') && !(c == 'E' && !matches!(ch.get(i + 1), Some('+' | '-')));
        let digit_like = matches!(c, '0' | '#' | '?');
        if state == 0 && digit_like {
            state = 1;
        }
        if state == 1 && (in_run || ((c == '+' || c == '-') && ch.get(i.wrapping_sub(1)) == Some(&'E'))) {
            run.push(c);
        } else if state == 1 && c == '%' {
            run.push(c);
        } else {
            if state == 1 {
                state = 2;
            }
            if state == 0 {
                pre.push(c);
            } else {
                post.push(c);
            }
        }
        i += 1;
    }
    (pre, run, post, red)
}

/// Gruppiert die Ziffern mit Punkten.
fn group(int: &str) -> String {
    let n = int.chars().count();
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Zahl mit Muster `run` (z. B. `#.##0,00`, `0,0%`, `0,00E+00`) formatieren; `v` ist nichtnegativ.
fn number_by_run(v: f64, run: &str) -> String {
    if let Some(e) = run.find("E+").or_else(|| run.find("E-")) {
        let (mant, exp) = run.split_at(e);
        let ed = exp[2..].chars().filter(|c| matches!(c, '0' | '#')).count().max(1);
        let dec = mant.split(',').nth(1).map(|d| d.chars().filter(|c| matches!(c, '0' | '#')).count()).unwrap_or(0);
        let (m, x) = if v == 0.0 {
            (0.0, 0)
        } else {
            let mut x = v.log10().floor() as i32;
            let mut m = v / 10f64.powi(x);
            if format!("{m:.dec$}").parse::<f64>().unwrap_or(m) >= 10.0 {
                m /= 10.0;
                x += 1;
            }
            (m, x)
        };
        let ms = format!("{m:.dec$}").replace('.', ",");
        let sign = if x < 0 { "-" } else if exp.starts_with("E+") { "+" } else { "" };
        return format!("{ms}E{sign}{:0ed$}", x.abs());
    }
    let pct = run.ends_with('%');
    let run = run.trim_end_matches('%');
    let v = if pct { v * 100.0 } else { v };
    if let Some(sl) = run.find('/') {
        let den_w = run[sl + 1..].chars().filter(|c| matches!(c, '?' | '0' | '#')).count().clamp(1, 3);
        let whole_part = run[..sl].contains(' ');
        return fraction(v, den_w, whole_part);
    }
    let (ip, fp) = match run.find(',') {
        Some(i) => (&run[..i], &run[i + 1..]),
        None => (run, ""),
    };
    let max_dec = fp.chars().filter(|c| matches!(c, '0' | '#' | '?')).count().min(15);
    let min_dec = fp.chars().filter(|c| *c == '0').count();
    let thousands = ip.contains('.');
    let min_int = ip.chars().filter(|c| *c == '0').count();
    let s = format!("{v:.max_dec$}");
    let (mut i, mut f) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (s, String::new()),
    };
    while f.len() > min_dec && f.ends_with('0') {
        f.pop();
    }
    while i.len() < min_int {
        i.insert(0, '0');
    }
    if i == "0" && min_int == 0 && !ip.is_empty() {
        i.clear();
        if f.is_empty() {
            i = "0".into();
        }
    }
    let i = if thousands { group(&i) } else { i };
    let out = if f.is_empty() { i } else { format!("{i},{f}") };
    if pct {
        format!("{out}%")
    } else {
        out
    }
}

/// Bruch: beste Näherung mit Nenner bis 10^`den_w` − 1.
fn fraction(v: f64, den_w: usize, with_whole: bool) -> String {
    let max_den = 10u64.pow(den_w as u32) - 1;
    let neg = v < 0.0;
    let a = v.abs();
    let mut whole = a.floor();
    let frac = a - whole;
    let (mut n, mut d) = (0u64, 1u64);
    let mut best = f64::MAX;
    for den in 1..=max_den {
        let num = (frac * den as f64).round();
        let err = (frac - num / den as f64).abs();
        if err < best - 1e-12 {
            best = err;
            n = num as u64;
            d = den;
            if err < 1e-9 {
                break;
            }
        }
    }
    if n == d {
        whole += 1.0;
        n = 0;
    }
    let g = gcd(n, d).max(1);
    let (n, d) = (n / g, d / g);
    let sign = if neg { "-" } else { "" };
    if n == 0 {
        return format!("{sign}{}", whole as u64);
    }
    if with_whole {
        if whole == 0.0 {
            format!("{sign}{n}/{d}")
        } else {
            format!("{sign}{} {n}/{d}", whole as u64)
        }
    } else {
        format!("{sign}{}/{d}", (whole as u64) * d + n)
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

// ---------------------------------------------------------------- Datum und Uhrzeit

const MONATE: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const TAGE: [&str; 7] = ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"];

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Seriennummer (Tage seit 30.12.1899) zu Jahr, Monat, Tag.
pub fn ymd_of(serial: f64) -> (i64, u32, u32) {
    civil_from_days(serial.floor() as i64 - 25_569)
}

/// Seriennummer zu Jahr/Monat/Tag; `None` bei ungültigem Datum.
pub fn serial_of(y: i64, m: u32, d: u32) -> Option<f64> {
    if !(1..=12).contains(&m) || d == 0 || !(1..=9999).contains(&y) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let (y2, m2, d2) = civil_from_days(days);
    (y2 == y && m2 == m && d2 == d).then_some((days + 25_569) as f64)
}

/// Seriennummer von heute aus „JJJJ-MM-TT“.
pub fn serial_of_iso(iso: &str) -> Option<f64> {
    let mut it = iso.split('-');
    let y = it.next()?.parse().ok()?;
    let m = it.next()?.parse().ok()?;
    let d = it.next()?.get(..2)?.parse().ok()?;
    serial_of(y, m, d)
}

fn date_time(v: f64, code: &str) -> String {
    if !v.is_finite() || !(-600_000.0..=3_000_000.0).contains(&v) {
        return "###".into();
    }
    let serial = v.floor();
    let (y, m, d) = ymd_of(serial);
    // 30.12.1899 (Seriennummer 0) war ein Samstag; Index 0 = Sonntag
    let wd = (((serial as i64) + 6).rem_euclid(7)) as usize;
    let mut secs = ((v - serial) * 86_400.0).round() as i64;
    if secs >= 86_400 {
        secs = 86_399;
    }
    let (hh, mi, ss) = ((secs / 3600) as u32, ((secs / 60) % 60) as u32, (secs % 60) as u32);
    let ch: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let run = |i: usize, c: char| ch[i..].iter().take_while(|x| **x == c).count();
    while i < ch.len() {
        let c = ch[i];
        match c {
            '"' => {
                i += 1;
                while i < ch.len() && ch[i] != '"' {
                    out.push(ch[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if let Some(x) = ch.get(i + 1) {
                    out.push(*x);
                }
                i += 2;
            }
            '[' => {
                while i < ch.len() && ch[i] != ']' {
                    i += 1;
                }
                i += 1;
            }
            'J' => {
                let n = run(i, 'J');
                if n >= 3 {
                    out.push_str(&format!("{y:04}"));
                } else {
                    out.push_str(&format!("{:02}", y.rem_euclid(100)));
                }
                i += n;
            }
            'M' => {
                let n = run(i, 'M');
                match n {
                    1 => out.push_str(&m.to_string()),
                    2 => out.push_str(&format!("{m:02}")),
                    3 => out.push_str(&MONATE[(m as usize - 1).min(11)].chars().take(3).collect::<String>()),
                    _ => out.push_str(MONATE[(m as usize - 1).min(11)]),
                }
                i += n;
            }
            'T' => {
                let n = run(i, 'T');
                match n {
                    1 => out.push_str(&d.to_string()),
                    2 => out.push_str(&format!("{d:02}")),
                    3 => out.push_str(&TAGE[wd].chars().take(2).collect::<String>()),
                    _ => out.push_str(TAGE[wd]),
                }
                i += n;
            }
            'h' => {
                let n = run(i, 'h');
                out.push_str(&if n >= 2 { format!("{hh:02}") } else { hh.to_string() });
                i += n;
            }
            'm' => {
                let n = run(i, 'm');
                out.push_str(&if n >= 2 { format!("{mi:02}") } else { mi.to_string() });
                i += n;
            }
            's' => {
                let n = run(i, 's');
                out.push_str(&if n >= 2 { format!("{ss:02}") } else { ss.to_string() });
                i += n;
                // Sekundenbruchteile „,00“ ignorieren (Anzeige auf ganze Sekunden)
                if ch.get(i) == Some(&',') && ch.get(i + 1) == Some(&'0') {
                    out.push_str(",00");
                    i += 1;
                    while ch.get(i) == Some(&'0') {
                        i += 1;
                    }
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- Anzeige

/// Allgemeines Format: bis zu zehn gültige Stellen, Komma, ohne Nullen am Ende, große/kleine Werte wissenschaftlich.
pub fn general(v: f64) -> String {
    if !v.is_finite() {
        return "###".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-5..1e15).contains(&a) {
        let s = number_by_run(a, "0,0#########E+00");
        let (m, e) = s.split_once('E').unwrap_or((&s, ""));
        let m = if m.contains(',') { m.trim_end_matches('0').trim_end_matches(',') } else { m };
        return format!("{m}E{e}").pipe_sign(v < 0.0);
    }
    let mag = a.log10().floor() as i32 + 1;
    let dec = (10 - mag).clamp(0, 12) as usize;
    let mut s = format!("{v:.dec$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".into();
    }
    s.replace('.', ",")
}

trait PipeSign {
    fn pipe_sign(self, neg: bool) -> String;
}

impl PipeSign for String {
    fn pipe_sign(self, neg: bool) -> String {
        if neg {
            format!("-{self}")
        } else {
            self
        }
    }
}

/// Zeigt `v` im Format `f`.
pub fn format(v: f64, f: &NumFmt) -> Shown {
    if !v.is_finite() {
        return Shown { text: "###".into(), red: false };
    }
    match f.cat {
        NumCat::Wahrheitswert => return Shown { text: if v != 0.0 { "WAHR" } else { "FALSCH" }.into(), red: false },
        NumCat::Text | NumCat::Standard if f.code.is_empty() || f.code == "@" => return Shown { text: general(v), red: false },
        _ => {}
    }
    if f.code.is_empty() {
        return Shown { text: general(v), red: false };
    }
    if f.cat == NumCat::Datum || f.cat == NumCat::Uhrzeit {
        return Shown { text: date_time(v, split_sections(&f.code).first().map(String::as_str).unwrap_or("")), red: false };
    }
    let secs = split_sections(&f.code);
    let neg = v < 0.0;
    let idx = if v == 0.0 && secs.len() >= 3 { 2 } else if neg && secs.len() >= 2 { 1 } else { 0 };
    let (pre, run, post, red) = parse_section(&secs[idx]);
    if run.is_empty() {
        // reiner Festtext
        return Shown { text: format!("{pre}{post}"), red };
    }
    let body = number_by_run(v.abs(), &run);
    let shown_zero = body.chars().all(|c| !c.is_ascii_digit() || c == '0');
    let sign = if neg && idx == 0 && !shown_zero { "-" } else { "" };
    Shown { text: format!("{sign}{pre}{body}{post}"), red: red && neg }
}

/// Anzeige in der Zelle mit dem Format der Zelle (leer = Standard).
pub fn show(v: f64, f: &NumFmt) -> Shown {
    let mut s = format(v, f);
    if f.neg_red && v < 0.0 {
        s.red = true;
    }
    s
}

// ---------------------------------------------------------------- Erkennung

/// Zahl in deutscher Schreibweise (ganzer Text); liefert Wert, Anzahl Nachkommastellen, Tausendergruppen.
fn parse_plain(t: &str) -> Option<(f64, usize, bool)> {
    let t = t.trim();
    let (neg, body) = match t.chars().next()? {
        '-' | '−' => (true, &t[t.chars().next()?.len_utf8()..]),
        '+' => (false, &t[1..]),
        _ => (false, t),
    };
    let body = body.trim();
    if body.is_empty() || !body.chars().next().is_some_and(|c| c.is_ascii_digit() || c == ',') || !body.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c == 'E' || c == 'e' || c == '+' || c == '-') {
        return None;
    }
    let (mant, exp) = match body.find(['E', 'e']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let commas = mant.matches(',').count();
    let dots = mant.matches('.').count();
    if commas > 1 {
        return None;
    }
    let (ip, fp) = match mant.find(',') {
        Some(i) => (&mant[..i], &mant[i + 1..]),
        None => (mant, ""),
    };
    let mut grouped = false;
    let int: String = if dots > 0 {
        let parts: Vec<&str> = ip.split('.').collect();
        let ok = parts[0].len() <= 3 && !parts[0].is_empty() && parts[1..].iter().all(|p| p.len() == 3);
        if ok && (commas == 1 || dots > 1 || parts[1].len() == 3) {
            grouped = true;
            parts.concat()
        } else if dots == 1 && commas == 0 {
            // „1.5“ als Dezimalpunkt
            let i = ip.find('.')?;
            let v: f64 = format!("{}.{}", &ip[..i], &ip[i + 1..]).parse().ok()?;
            return Some((if neg { -v } else { v }, ip.len() - i - 1, false));
        } else {
            return None;
        }
    } else {
        ip.to_string()
    };
    if !int.chars().all(|c| c.is_ascii_digit()) || !fp.chars().all(|c| c.is_ascii_digit()) || (int.is_empty() && fp.is_empty()) {
        return None;
    }
    let mut v: f64 = format!("{}.{}", if int.is_empty() { "0" } else { &int }, if fp.is_empty() { "0" } else { fp }).parse().ok()?;
    if let Some(e) = exp {
        let e: i32 = e.replace('+', "").parse().ok()?;
        if e.abs() > 300 {
            return None;
        }
        v *= 10f64.powi(e);
    }
    if !v.is_finite() {
        return None;
    }
    Some((if neg { -v } else { v }, fp.len(), grouped))
}

fn parse_date(t: &str) -> Option<f64> {
    let t = t.trim().trim_end_matches('.');
    let (y, m, d) = if t.contains('-') && t.split('-').count() == 3 {
        let p: Vec<&str> = t.split('-').collect();
        (p[0], p[1], p[2])
    } else if t.split('.').count() == 3 {
        let p: Vec<&str> = t.split('.').collect();
        (p[2], p[1], p[0])
    } else {
        return None;
    };
    if ![y, m, d].iter().all(|s| !s.is_empty() && s.len() <= 4 && s.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let mut yy: i64 = y.parse().ok()?;
    if y.len() <= 2 {
        yy += if yy < 30 { 2000 } else { 1900 };
    } else if y.len() != 4 {
        return None;
    }
    serial_of(yy, m.parse().ok()?, d.parse().ok()?)
}

fn parse_time(t: &str) -> Option<f64> {
    let t = t.trim().trim_end_matches("Uhr").trim();
    let p: Vec<&str> = t.split(':').collect();
    if !(2..=3).contains(&p.len()) || !p.iter().all(|s| !s.is_empty() && s.len() <= 2 && s.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let (h, m): (f64, f64) = (p[0].parse().ok()?, p[1].parse().ok()?);
    let s: f64 = p.get(2).map(|s| s.parse().unwrap_or(0.0)).unwrap_or(0.0);
    if h > 23.0 || m > 59.0 || s > 59.0 {
        return None;
    }
    Some((h * 3600.0 + m * 60.0 + s) / 86_400.0)
}

/// Erkennt eine getippte Zahl, Prozentangabe, Währung, ein Datum, eine Uhrzeit oder einen Wahrheitswert.
pub fn recognize(text: &str) -> Option<Recognized> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 40 {
        return None;
    }
    let low = t.to_lowercase();
    if low == "wahr" || low == "falsch" {
        return Some(Recognized { v: if low == "wahr" { 1.0 } else { 0.0 }, fmt: NumFmt::build(NumCat::Wahrheitswert, 0, false, false, "") });
    }
    if let Some(v) = parse_date(t) {
        return Some(Recognized { v, fmt: NumFmt::from_code(DATE_CODES[0]) });
    }
    if let Some((d, tm)) = t.split_once(' ') {
        if let (Some(a), Some(b)) = (parse_date(d), parse_time(tm)) {
            return Some(Recognized { v: a + b, fmt: NumFmt { cat: NumCat::Datum, code: "TT.MM.JJJJ hh:mm".into(), ..NumFmt::default() } });
        }
    }
    if let Some(v) = parse_time(t) {
        let code = if t.matches(':').count() == 2 { TIME_CODES[0] } else { TIME_CODES[1] };
        return Some(Recognized { v, fmt: NumFmt::from_code(code) });
    }
    if let Some(p) = t.strip_suffix('%') {
        let (v, dec, _) = parse_plain(p)?;
        return Some(Recognized { v: v / 100.0, fmt: NumFmt::build(NumCat::Prozent, dec.min(6) as u8, false, false, "") });
    }
    for cur in ["€", "EUR", "$"] {
        if let Some(p) = t.strip_suffix(cur) {
            let (v, dec, g) = parse_plain(p)?;
            return Some(Recognized { v, fmt: NumFmt::build(NumCat::Waehrung, dec.clamp(0, 6).max(2) as u8, g || v.abs() >= 1000.0, false, cur) });
        }
        if let Some(p) = t.strip_prefix(cur) {
            let (v, dec, g) = parse_plain(p)?;
            return Some(Recognized { v, fmt: NumFmt::build(NumCat::Waehrung, dec.clamp(0, 6).max(2) as u8, g, false, cur) });
        }
    }
    let (v, dec, g) = parse_plain(t)?;
    let fmt = if g { NumFmt::build(NumCat::Zahl, dec.min(10) as u8, true, false, "") } else { NumFmt::default() };
    Some(Recognized { v, fmt })
}

/// Wert eines getippten Texts in einer Zelle mit Format `f` (`None` = bleibt Text).
pub fn parse_for(text: &str, f: &NumFmt) -> Option<f64> {
    let t = text.trim();
    match f.cat {
        NumCat::Text => None,
        NumCat::Wahrheitswert => match t.to_lowercase().as_str() {
            "wahr" | "1" | "ja" | "true" => Some(1.0),
            "falsch" | "0" | "nein" | "false" => Some(0.0),
            _ => recognize(t).map(|r| r.v),
        },
        NumCat::Prozent => {
            if t.ends_with('%') {
                recognize(t).map(|r| r.v)
            } else {
                parse_plain(t).map(|(v, ..)| v / 100.0)
            }
        }
        NumCat::Bruch => {
            if let Some((a, b)) = t.split_once('/') {
                let (wh, n) = match a.trim().split_once(' ') {
                    Some((w, n)) => (parse_plain(w)?.0, parse_plain(n)?.0),
                    None => (0.0, parse_plain(a)?.0),
                };
                let d = parse_plain(b)?.0;
                (d != 0.0).then(|| wh + n / d)
            } else {
                recognize(t).map(|r| r.v)
            }
        }
        _ => recognize(t).map(|r| r.v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z(v: f64, code: &str) -> String {
        format(v, &NumFmt::from_code(code)).text
    }

    #[test]
    fn zahl_mit_tausendern_und_dezimalen() {
        assert_eq!(z(1234.5, "#.##0,00"), "1.234,50");
        assert_eq!(z(0.5, "0,0"), "0,5");
        assert_eq!(z(1234567.0, "#.##0"), "1.234.567");
        assert_eq!(z(-1234.5, "#.##0,00"), "-1.234,50");
        assert_eq!(z(5.0, "000"), "005");
    }

    #[test]
    fn prozent_und_waehrung() {
        assert_eq!(z(0.125, "0,0%"), "12,5%");
        assert_eq!(z(1234.5, "#.##0,00 €"), "1.234,50 €");
        let f = NumFmt::build(NumCat::Waehrung, 2, true, true, "€");
        let s = show(-3.0, &f);
        assert_eq!(s.text, "-3,00 €");
        assert!(s.red);
        assert!(!show(3.0, &f).red);
    }

    #[test]
    fn wissenschaftlich_und_bruch() {
        assert_eq!(z(12345.0, "0,00E+00"), "1,23E+04");
        assert_eq!(z(0.00012, "0,0E+00"), "1,2E-04");
        assert_eq!(z(1.5, "# ?/?"), "1 1/2");
        assert_eq!(z(0.75, "# ?/?"), "3/4");
        assert_eq!(z(2.0, "# ?/?"), "2");
        assert_eq!(z(0.333, "# ??/??"), "1/3");
    }

    #[test]
    fn datum_und_uhrzeit() {
        let d = serial_of(2026, 12, 24).unwrap();
        assert_eq!(z(d, "TT.MM.JJJJ"), "24.12.2026");
        assert_eq!(z(d, "TT.MM.JJ"), "24.12.26");
        assert_eq!(z(d, "T. MMMM JJJJ"), "24. Dezember 2026");
        assert_eq!(z(d, "TTTT"), "Donnerstag");
        assert_eq!(z(serial_of(1899, 12, 31).unwrap(), "TT.MM.JJJJ"), "31.12.1899");
        assert_eq!(z(0.5, "hh:mm"), "12:00");
        assert_eq!(z(0.75 + 1.0 / 86400.0, "hh:mm:ss"), "18:00:01");
        assert_eq!(serial_of(2025, 2, 29), None);
        assert_eq!(serial_of_iso("2026-01-01"), serial_of(2026, 1, 1));
    }

    #[test]
    fn wahrheitswert_text_standard() {
        assert_eq!(format(1.0, &NumFmt::build(NumCat::Wahrheitswert, 0, false, false, "")).text, "WAHR");
        assert_eq!(format(0.0, &NumFmt::build(NumCat::Wahrheitswert, 0, false, false, "")).text, "FALSCH");
        assert_eq!(general(1234.5), "1234,5");
        assert_eq!(general(0.1 + 0.2), "0,3");
        assert_eq!(general(1e20), "1E+20");
        assert_eq!(general(-2.5), "-2,5");
    }

    #[test]
    fn abschnitte_negativ_null() {
        assert_eq!(z(-5.0, "0,00;[Rot]-0,00"), "-5,00");
        assert!(format(-5.0, &NumFmt::from_code("0,00;[Rot]-0,00")).red);
        assert_eq!(z(0.0, "0;-0;\"leer\""), "leer");
        assert_eq!(z(-0.001, "0,00"), "0,00");
    }

    #[test]
    fn code_erkennt_kategorie() {
        assert_eq!(NumFmt::from_code("#.##0,00 €").cat, NumCat::Waehrung);
        assert_eq!(NumFmt::from_code("0,0%").cat, NumCat::Prozent);
        assert_eq!(NumFmt::from_code("TT.MM.JJJJ").cat, NumCat::Datum);
        assert_eq!(NumFmt::from_code("hh:mm").cat, NumCat::Uhrzeit);
        assert_eq!(NumFmt::from_code("0,00E+00").cat, NumCat::Wissenschaftlich);
        assert_eq!(NumFmt::from_code("# ?/?").cat, NumCat::Bruch);
        let f = NumFmt::from_code("#.##0,000");
        assert_eq!((f.cat, f.dec, f.thousands), (NumCat::Zahl, 3, true));
        assert!(NumFmt::from_code("").is_standard());
        for cat in NumCat::ALLE {
            let f = NumFmt::build(cat, 2, true, true, "€");
            let g = NumFmt::from_code(&f.code);
            assert_eq!(g.cat, cat, "{cat:?}");
        }
    }

    #[test]
    fn erkennung_getippter_werte() {
        assert_eq!(recognize("12,5").map(|r| r.v), Some(12.5));
        assert_eq!(recognize("1.234,50").map(|r| (r.v, r.fmt.cat)), Some((1234.5, NumCat::Zahl)));
        assert_eq!(recognize("1.234").map(|r| r.v), Some(1234.0));
        assert_eq!(recognize("-3").map(|r| r.v), Some(-3.0));
        assert_eq!(recognize("12 %").map(|r| r.v), Some(0.12));
        assert_eq!(recognize("12,5%").map(|r| (r.v, r.fmt.cat)), Some((0.125, NumCat::Prozent)));
        assert_eq!(recognize("9,99 €").map(|r| (r.v, r.fmt.cat)), Some((9.99, NumCat::Waehrung)));
        assert_eq!(recognize("24.12.2026").map(|r| r.v), serial_of(2026, 12, 24));
        assert_eq!(recognize("2026-12-24").map(|r| r.v), serial_of(2026, 12, 24));
        assert_eq!(recognize("1.2.26").map(|r| r.v), serial_of(2026, 2, 1));
        assert_eq!(recognize("12:30").map(|r| r.fmt.cat), Some(NumCat::Uhrzeit));
        assert_eq!(recognize("wahr").map(|r| r.v), Some(1.0));
        assert_eq!(recognize("32.13.2026"), None);
        assert_eq!(recognize("abc"), None);
        assert_eq!(recognize("12abc"), None);
        assert_eq!(recognize(""), None);
        assert_eq!(recognize("1,2,3"), None);
        assert_eq!(recognize("1E3").map(|r| r.v), Some(1000.0));
    }

    #[test]
    fn eingabe_im_format_der_zelle() {
        let p = NumFmt::build(NumCat::Prozent, 1, false, false, "");
        assert_eq!(parse_for("12", &p), Some(0.12));
        assert_eq!(parse_for("12%", &p), Some(0.12));
        assert_eq!(parse_for("x", &p), None);
        assert_eq!(parse_for("12", &NumFmt::build(NumCat::Text, 0, false, false, "")), None);
        assert_eq!(parse_for("1 1/2", &NumFmt::build(NumCat::Bruch, 1, false, false, "")), Some(1.5));
        assert_eq!(parse_for("falsch", &NumFmt::build(NumCat::Wahrheitswert, 0, false, false, "")), Some(0.0));
    }

    #[test]
    fn beliebige_codes_stuerzen_nicht() {
        for code in ["", ";", ";;;;", "\"", "[", "[Rot", "0,0,0,0", "E+", "E+00", "?/?", "/", "\\", "#.#.#", "hh:mm:ss,", "JJJJJJJJ", "%%", "0E+", "x\"y"] {
            for v in [0.0, -1.5, 1e300, f64::NAN, f64::INFINITY, 1e-300, 123456.789] {
                let _ = format(v, &NumFmt::from_code(code));
            }
        }
        let _ = date_time(1e12, "TT.MM.JJJJ");
        let _ = date_time(-1e12, "TT.MM.JJJJ");
    }
}
