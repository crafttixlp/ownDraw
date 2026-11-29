//! Bedingungen und Zahlenformate für Felder: kleine Ausdrucksauswertung (Vergleiche, AND/OR/NOT, Rechnen, Variablen,
//! Zahlen, Texte in Anführungszeichen) für bedingten Text, versteckten Text/Absatz, Bereiche, Textmarken und
//! Seriendruck sowie die Zahlenformate der Variablen-, Benutzer- und Formelfelder.
//!
//! Ein Name im Ausdruck wird über die übergebene Abfrage aufgelöst (Benutzerfelder, gesetzte Variablen,
//! Seriendruckspalten …); unbekannte Namen gelten als leerer Text. Fehlerhafte Ausdrücke liefern `None`
//! bzw. „falsch“ – nie eine Panik.

/// Wert eines Ausdrucks.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Text(String),
}

impl Val {
    /// Zahl, falls der Wert eine ist oder sich als Zahl lesen lässt („3“, „2,5“, „1.234,5“).
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(v) => Some(*v),
            Val::Text(t) => parse_num(t),
        }
    }
    /// Wahrheitswert: Zahl ≠ 0, Text nicht leer und nicht „0“/„falsch“/„false“.
    pub fn truthy(&self) -> bool {
        match self {
            Val::Num(v) => *v != 0.0 && !v.is_nan(),
            Val::Text(t) => {
                let t = t.trim();
                if let Some(v) = parse_num(t) {
                    return v != 0.0;
                }
                !(t.is_empty() || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("falsch"))
            }
        }
    }
    /// Als Text (Zahlen ohne überflüssige Nachkommastellen, Dezimalkomma).
    pub fn text(&self) -> String {
        match self {
            Val::Num(v) => format_number(*v, ""),
            Val::Text(t) => t.clone(),
        }
    }
}

/// Liest eine Zahl in deutscher oder englischer Schreibweise („2,5“, „1.234,56“, „2.5“, „-3“, „1e3“). `None` bei Text.
pub fn parse_num(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches('%').trim_end_matches('€').trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    // deutsch: Punkte als Tausendertrenner, Komma als Dezimaltrenner
    let de = if t.contains(',') { t.replace('.', "").replace(',', ".") } else { t.replace('.', "") };
    if t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')) {
        if let Ok(v) = de.parse::<f64>() {
            return v.is_finite().then_some(v);
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Name(String),
    Op(&'static str),
    Open,
    Close,
}

fn lex(src: &str) -> Option<Vec<Tok>> {
    let ch: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            '"' | '\'' | '„' | '“' | '»' | '«' => {
                let close: &[char] = match c {
                    '"' => &['"', '“', '”'],
                    '\'' => &['\''],
                    '„' => &['“', '"', '”'],
                    '»' => &['«'],
                    '«' => &['»'],
                    _ => &['"', '”'],
                };
                let mut s = String::new();
                i += 1;
                while i < ch.len() && !close.contains(&ch[i]) {
                    s.push(ch[i]);
                    i += 1;
                }
                i += 1;
                out.push(Tok::Str(s));
            }
            '0'..='9' => {
                let st = i;
                while i < ch.len() && (ch[i].is_ascii_digit() || ((ch[i] == ',' || ch[i] == '.') && ch.get(i + 1).is_some_and(|d| d.is_ascii_digit()))) {
                    i += 1;
                }
                if i < ch.len() && (ch[i] == 'e' || ch[i] == 'E') && ch.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-' || *d == '+') {
                    i += 2;
                    while i < ch.len() && ch[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let t: String = ch[st..i].iter().collect();
                out.push(Tok::Num(parse_num(&t).or_else(|| t.replace(',', ".").parse().ok()).unwrap_or(0.0)));
            }
            '=' | '!' | '<' | '>' | '&' | '|' => {
                let two: String = ch[i..(i + 2).min(ch.len())].iter().collect();
                let op = match two.as_str() {
                    "==" => Some("=="),
                    "!=" => Some("!="),
                    "<>" => Some("!="),
                    "<=" => Some("<="),
                    ">=" => Some(">="),
                    "&&" => Some("AND"),
                    "||" => Some("OR"),
                    _ => None,
                };
                if let Some(op) = op {
                    out.push(Tok::Op(op));
                    i += 2;
                } else {
                    out.push(Tok::Op(match c {
                        '=' => "==",
                        '!' => "NOT",
                        '<' => "<",
                        '>' => ">",
                        '&' => "AND",
                        _ => "OR",
                    }));
                    i += 1;
                }
            }
            '+' | '-' | '*' | '/' => {
                out.push(Tok::Op(match c {
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    _ => "/",
                }));
                i += 1;
            }
            _ if c.is_alphanumeric() || c == '_' || c == '.' || c == '#' => {
                let st = i;
                while i < ch.len() && (ch[i].is_alphanumeric() || matches!(ch[i], '_' | '.' | '#')) {
                    i += 1;
                }
                let w: String = ch[st..i].iter().collect();
                let up = w.to_uppercase();
                out.push(match up.as_str() {
                    "AND" | "UND" => Tok::Op("AND"),
                    "OR" | "ODER" => Tok::Op("OR"),
                    "NOT" | "NICHT" => Tok::Op("NOT"),
                    "EQ" => Tok::Op("=="),
                    "NEQ" => Tok::Op("!="),
                    "LT" => Tok::Op("<"),
                    "GT" => Tok::Op(">"),
                    "LEQ" => Tok::Op("<="),
                    "GEQ" => Tok::Op(">="),
                    "TRUE" | "WAHR" => Tok::Num(1.0),
                    "FALSE" | "FALSCH" => Tok::Num(0.0),
                    _ => Tok::Name(w),
                });
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Parser<'a> {
    t: Vec<Tok>,
    i: usize,
    var: &'a dyn Fn(&str) -> Option<String>,
    depth: u32,
}

impl Parser<'_> {
    fn peek_op(&self) -> Option<&'static str> {
        match self.t.get(self.i) {
            Some(Tok::Op(o)) => Some(o),
            _ => None,
        }
    }
    fn or(&mut self) -> Option<Val> {
        let mut a = self.and()?;
        while self.peek_op() == Some("OR") {
            self.i += 1;
            let b = self.and()?;
            a = Val::Num(f64::from(u8::from(a.truthy() || b.truthy())));
        }
        Some(a)
    }
    fn and(&mut self) -> Option<Val> {
        let mut a = self.not()?;
        while self.peek_op() == Some("AND") {
            self.i += 1;
            let b = self.not()?;
            a = Val::Num(f64::from(u8::from(a.truthy() && b.truthy())));
        }
        Some(a)
    }
    fn not(&mut self) -> Option<Val> {
        if self.peek_op() == Some("NOT") {
            self.i += 1;
            self.depth += 1;
            if self.depth > 200 {
                return None;
            }
            let v = self.not()?;
            return Some(Val::Num(f64::from(u8::from(!v.truthy()))));
        }
        self.cmp()
    }
    fn cmp(&mut self) -> Option<Val> {
        let a = self.add()?;
        let Some(op) = self.peek_op().filter(|o| matches!(*o, "==" | "!=" | "<" | ">" | "<=" | ">=")) else { return Some(a) };
        self.i += 1;
        let b = self.add()?;
        let ord = match (a.num(), b.num()) {
            (Some(x), Some(y)) => x.partial_cmp(&y),
            _ => Some(a.text().trim().cmp(b.text().trim())),
        };
        let Some(ord) = ord else { return Some(Val::Num(0.0)) };
        use std::cmp::Ordering::*;
        let r = match op {
            "==" => ord == Equal,
            "!=" => ord != Equal,
            "<" => ord == Less,
            ">" => ord == Greater,
            "<=" => ord != Greater,
            _ => ord != Less,
        };
        Some(Val::Num(f64::from(u8::from(r))))
    }
    fn add(&mut self) -> Option<Val> {
        let mut a = self.mul()?;
        while let Some(op) = self.peek_op().filter(|o| *o == "+" || *o == "-") {
            self.i += 1;
            let b = self.mul()?;
            a = match (a.num(), b.num(), op) {
                (Some(x), Some(y), "+") => Val::Num(x + y),
                (Some(x), Some(y), _) => Val::Num(x - y),
                (_, _, "+") => Val::Text(format!("{}{}", a.text(), b.text())),
                _ => return None,
            };
        }
        Some(a)
    }
    fn mul(&mut self) -> Option<Val> {
        let mut a = self.unary()?;
        while let Some(op) = self.peek_op().filter(|o| *o == "*" || *o == "/") {
            self.i += 1;
            let b = self.unary()?;
            let (x, y) = (a.num().unwrap_or(0.0), b.num().unwrap_or(0.0));
            a = Val::Num(if op == "*" { x * y } else if y == 0.0 { return None } else { x / y });
        }
        Some(a)
    }
    fn unary(&mut self) -> Option<Val> {
        if self.peek_op() == Some("-") {
            self.i += 1;
            self.depth += 1;
            if self.depth > 200 {
                return None;
            }
            return Some(Val::Num(-self.unary()?.num().unwrap_or(0.0)));
        }
        if self.peek_op() == Some("+") {
            self.i += 1;
        }
        self.prim()
    }
    fn prim(&mut self) -> Option<Val> {
        let t = self.t.get(self.i)?.clone();
        self.i += 1;
        match t {
            Tok::Num(v) => Some(Val::Num(v)),
            Tok::Str(s) => Some(Val::Text(s)),
            Tok::Name(n) => {
                let v = (self.var)(&n).or_else(|| n.rsplit('.').next().filter(|x| *x != n).and_then(|x| (self.var)(x))).unwrap_or_default();
                Some(match parse_num(&v) {
                    Some(x) => Val::Num(x),
                    None => Val::Text(v),
                })
            }
            Tok::Open => {
                self.depth += 1;
                if self.depth > 200 {
                    return None;
                }
                let v = self.or()?;
                if self.t.get(self.i) == Some(&Tok::Close) {
                    self.i += 1;
                }
                Some(v)
            }
            _ => None,
        }
    }
}

/// Wertet einen Ausdruck aus; `None` bei Syntaxfehler (oder Teilen durch null).
pub fn eval(expr: &str, var: &dyn Fn(&str) -> Option<String>) -> Option<Val> {
    let t = lex(expr)?;
    if t.is_empty() {
        return None;
    }
    let mut p = Parser { t, i: 0, var, depth: 0 };
    let v = p.or()?;
    (p.i == p.t.len()).then_some(v)
}

/// Ist die Bedingung erfüllt? Leere oder fehlerhafte Bedingungen sind „falsch“.
pub fn test(expr: &str, var: &dyn Fn(&str) -> Option<String>) -> bool {
    !expr.trim().is_empty() && eval(expr, var).is_some_and(|v| v.truthy())
}

// ---------------------------------------------------------------- Zahlenformate

/// Zahlenformate für Variablen-, Benutzer- und Formelfelder: (Kennung, Beschriftung). Leer = Standard.
pub const NUM_FORMATS: &[(&str, &str)] = &[
    ("", "Standard"),
    ("0", "Ganzzahl (0)"),
    ("0,00", "Zwei Nachkommastellen (0,00)"),
    ("#.##0", "Mit Tausenderpunkt (1.234)"),
    ("#.##0,00", "Tausenderpunkt und Nachkommastellen (1.234,56)"),
    ("0%", "Prozent (12%)"),
    ("0,00%", "Prozent (12,34%)"),
    ("#.##0,00 €", "Währung (1.234,56 €)"),
    ("0,00E+00", "Wissenschaftlich (1,23E+03)"),
];

fn group3(int: &str) -> String {
    let digits: Vec<char> = int.chars().collect();
    let mut out = String::new();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(*c);
    }
    out
}

/// Formatiert eine Zahl nach einem Zahlenformat aus [`NUM_FORMATS`] (oder einem ähnlichen Muster: Anzahl der
/// Nachkommastellen nach „,“, „#.##0“ = Tausenderpunkt, „%“, „€“, „E+00“). Leeres Format = so kurz wie möglich.
pub fn format_number(v: f64, fmt: &str) -> String {
    if !v.is_finite() {
        return "** Wert fehlerhaft **".into();
    }
    let fmt = fmt.trim();
    if fmt.is_empty() {
        // Standard: bis zu 10 Nachkommastellen, ohne Nullen am Ende
        let s = format!("{:.10}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        let s = if s == "-0" { "0" } else { s };
        return s.replace('.', ",");
    }
    let pct = fmt.contains('%');
    let euro = fmt.contains('€');
    let sci = fmt.contains('E') || fmt.contains('e');
    let dec = fmt.split(|c| c == 'E' || c == 'e').next().unwrap_or("").split_once(',').map(|(_, d)| d.chars().filter(|c| *c == '0' || *c == '#').count()).unwrap_or(0).min(12);
    let group = fmt.contains("#.") || fmt.contains("0.0");
    let mut x = if pct { v * 100.0 } else { v };
    if sci {
        let exp = if x == 0.0 { 0 } else { x.abs().log10().floor() as i32 };
        let mant = x / 10f64.powi(exp);
        let m = format!("{:.*}", dec, mant).replace('.', ",");
        return format!("{m}E{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    // kaufmännisch runden (0,5 aufwärts), nicht zur geraden Ziffer
    let f = 10f64.powi(dec as i32);
    let r = (x * f).round() / f;
    if r.is_finite() && (x * f).abs() < 1e15 {
        x = r;
    }
    if x == 0.0 {
        x = 0.0;
    }
    let s = format!("{:.*}", dec, x);
    let neg = s.starts_with('-') && s.trim_start_matches('-').chars().any(|c| c != '0' && c != '.');
    let s = s.trim_start_matches('-');
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let int = if group { group3(int) } else { int.to_string() };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out.push_str(&int);
    if !frac.is_empty() {
        out.push(',');
        out.push_str(frac);
    }
    if pct {
        out.push('%');
    }
    if euro {
        out.push_str(" €");
    }
    out
}

/// Formatiert einen Feldwert: Zahlen nach `fmt`, Text bleibt Text (auch bei gewähltem Zahlenformat).
pub fn format_value(s: &str, fmt: &str) -> String {
    if fmt.trim().is_empty() {
        return s.to_string();
    }
    match parse_num(s) {
        Some(v) => format_number(v, fmt),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(n: &str) -> Option<String> {
        match n {
            "Anrede" => Some("Frau".into()),
            "Betrag" => Some("1.250,50".into()),
            "Anzahl" => Some("3".into()),
            "leer" => Some(String::new()),
            _ => None,
        }
    }

    #[test]
    fn bedingungen_vergleiche_und_logik() {
        assert!(test("Anrede == \"Frau\"", &vars));
        assert!(!test("Anrede != \"Frau\"", &vars));
        assert!(test("Anrede EQ 'Frau'", &vars));
        assert!(test("Betrag > 1000", &vars));
        assert!(test("Betrag >= 1250,5 AND Anzahl < 4", &vars));
        assert!(test("Anzahl = 5 OR Anzahl <= 3", &vars));
        assert!(test("NOT (Anzahl > 3)", &vars));
        assert!(test("!leer", &vars));
        assert!(test("Anzahl * 2 + 1 == 7", &vars));
        assert!(test("(Anzahl - 1) / 2 == 1", &vars));
        assert!(test("unbekannt == \"\"", &vars));
        assert!(test("Tabelle1.Anzahl == 3", &vars));
        assert!(!test("leer", &vars));
        assert!(test("Anrede", &vars));
        assert!(test("TRUE", &vars) && !test("FALSE", &vars));
        assert!(test("\"b\" > \"a\"", &vars));
        assert!(test("Anrede UND Anzahl == 3", &vars));
    }

    #[test]
    fn bedingungen_fehlerhaft_stuerzen_nicht_ab() {
        for e in ["", "   ", "(", ")", "==", "1 ==", "\"offen", "1 / 0", "a b c", "NOT", "--", "((((((", "§$%", "1e", "1,", ",5"] {
            let _ = eval(e, &vars);
            let _ = test(e, &vars);
        }
        let tief = "(".repeat(5000) + "1" + &")".repeat(5000);
        let _ = test(&tief, &vars);
        let nots = "NOT ".repeat(5000) + "1";
        let _ = test(&nots, &vars);
        assert!(!test("1 / 0", &vars));
        assert_eq!(eval("2+3", &vars), Some(Val::Num(5.0)));
        assert_eq!(eval("\"a\" + \"b\"", &vars), Some(Val::Text("ab".into())));
    }

    #[test]
    fn zahlen_lesen() {
        assert_eq!(parse_num("3"), Some(3.0));
        assert_eq!(parse_num("2,5"), Some(2.5));
        assert_eq!(parse_num("1.234,56"), Some(1234.56));
        assert_eq!(parse_num("2.5"), Some(2.5));
        assert_eq!(parse_num("12%"), Some(12.0));
        assert_eq!(parse_num("abc"), None);
        assert_eq!(parse_num(""), None);
    }

    #[test]
    fn zahlenformate() {
        assert_eq!(format_number(1234.5, ""), "1234,5");
        assert_eq!(format_number(2.0, ""), "2");
        assert_eq!(format_number(1234.567, "0"), "1235");
        assert_eq!(format_number(1234.567, "0,00"), "1234,57");
        assert_eq!(format_number(1234567.0, "#.##0"), "1.234.567");
        assert_eq!(format_number(1234.5, "#.##0,00"), "1.234,50");
        assert_eq!(format_number(0.125, "0%"), "13%");
        assert_eq!(format_number(0.12345, "0,00%"), "12,35%");
        assert_eq!(format_number(1234.5, "#.##0,00 €"), "1.234,50 €");
        assert_eq!(format_number(-1234.5, "#.##0,00 €"), "-1.234,50 €");
        assert_eq!(format_number(1234.0, "0,00E+00"), "1,23E+03");
        assert_eq!(format_number(0.00123, "0,00E+00"), "1,23E-03");
        assert_eq!(format_number(-0.001, "0"), "0");
        assert_eq!(format_number(f64::NAN, "0"), "** Wert fehlerhaft **");
        for (f, _) in NUM_FORMATS {
            assert!(!format_number(42.0, f).is_empty());
        }
        assert_eq!(format_value("Text", "0,00"), "Text");
        assert_eq!(format_value("3,5", "0,00"), "3,50");
        assert_eq!(format_value("3,5", ""), "3,5");
    }
}
