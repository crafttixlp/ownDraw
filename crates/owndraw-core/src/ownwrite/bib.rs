//! Literaturdatenbank: Import und Export von BibTeX (`.bib`) und RIS (`.ris`) für [`Source`].
//! Mehrere Autoren stehen in `Source::author` getrennt durch „; “ (BibTeX: „ and “).

use super::model::Source;

/// Quellenarten (wie im Dialog „Literaturverweis“).
pub const KINDS: [&str; 8] = ["Buch", "Zeitschriftenartikel", "Aufsatz im Sammelband", "Konferenzbeitrag", "Bericht", "Abschlussarbeit", "Webseite", "Sonstiges"];

const MAX_ENTRIES: usize = 20_000;

fn kind_of_bibtex(t: &str) -> &'static str {
    match t.to_ascii_lowercase().as_str() {
        "book" | "booklet" | "proceedings" | "manual" => KINDS[0],
        "article" => KINDS[1],
        "incollection" | "inbook" => KINDS[2],
        "inproceedings" | "conference" => KINDS[3],
        "techreport" | "report" => KINDS[4],
        "phdthesis" | "mastersthesis" | "thesis" => KINDS[5],
        "online" | "electronic" | "www" | "webpage" => KINDS[6],
        _ => KINDS[7],
    }
}

fn bibtex_type(kind: &str) -> &'static str {
    match kind {
        "Buch" => "book",
        "Zeitschriftenartikel" => "article",
        "Aufsatz im Sammelband" => "incollection",
        "Konferenzbeitrag" => "inproceedings",
        "Bericht" => "techreport",
        "Abschlussarbeit" => "phdthesis",
        "Webseite" => "online",
        _ => "misc",
    }
}

/// LaTeX-Akzente und -Sonderzeichen in Unicode umwandeln, geschweifte Klammern der Gruppierung entfernen.
fn latex_to_text(s: &str) -> String {
    let ch: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        match c {
            '{' | '}' => i += 1,
            '~' => {
                out.push('\u{a0}');
                i += 1;
            }
            '\\' => {
                i += 1;
                let Some(&n) = ch.get(i) else { break };
                if matches!(n, '"' | '\'' | '`' | '^' | '~' | '=' | '.') {
                    i += 1;
                    // Buchstabe, evtl. in Klammern
                    let mut base = ch.get(i).copied();
                    if base == Some('{') {
                        base = ch.get(i + 1).copied();
                        if base == Some('\\') {
                            // {\i}
                            if ch.get(i + 2) == Some(&'i') {
                                base = Some('i');
                                i += 2;
                            }
                        }
                        i += 1;
                        if ch.get(i + 1) == Some(&'}') {
                            i += 1;
                        }
                    }
                    if let Some(b) = base {
                        out.push(accent(n, b));
                        i += 1;
                    }
                } else if n.is_alphabetic() {
                    let st = i;
                    while i < ch.len() && ch[i].is_alphabetic() {
                        i += 1;
                    }
                    let cmd: String = ch[st..i].iter().collect();
                    if ch.get(i) == Some(&' ') {
                        i += 1;
                    } else if ch.get(i) == Some(&'{') && ch.get(i + 1) == Some(&'}') {
                        i += 2;
                    }
                    match cmd.as_str() {
                        "ss" => out.push('ß'),
                        "ae" => out.push('æ'),
                        "AE" => out.push('Æ'),
                        "oe" => out.push('œ'),
                        "OE" => out.push('Œ'),
                        "o" => out.push('ø'),
                        "O" => out.push('Ø'),
                        "aa" => out.push('å'),
                        "AA" => out.push('Å'),
                        "l" => out.push('ł'),
                        "L" => out.push('Ł'),
                        "i" => out.push('i'),
                        "textendash" => out.push('–'),
                        "textemdash" => out.push('—'),
                        _ => {}
                    }
                } else {
                    out.push(n);
                    i += 1;
                }
            }
            '-' if ch.get(i + 1) == Some(&'-') => {
                let mut j = i;
                while ch.get(j) == Some(&'-') {
                    j += 1;
                }
                out.push(if j - i >= 3 { '—' } else { '–' });
                i = j;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn accent(acc: char, b: char) -> char {
    let t: &[(char, &str, &str)] = &[
        ('"', "aouAOUeiyEI", "äöüÄÖÜëïÿËÏ"),
        ('\'', "aeiouyAEIOUYcnsCNSz", "áéíóúýÁÉÍÓÚÝćńśĆŃŚź"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('~', "anoANO", "ãñõÃÑÕ"),
    ];
    for (a, from, to) in t {
        if *a == acc {
            if let Some(p) = from.chars().position(|x| x == b) {
                return to.chars().nth(p).unwrap_or(b);
            }
        }
    }
    b
}

/// Schreibweise „Nachname, Vorname“ der Autoren unverändert lassen; „A and B“ → „A; B“.
fn authors_in(s: &str) -> String {
    latex_to_text(s).split(" and ").map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("; ")
}

/// Liest BibTeX. Unbekannte Felder werden ignoriert, Einträge ohne Titel und Schlüssel übersprungen.
pub fn parse_bibtex(text: &str) -> Vec<Source> {
    let ch: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let mut strings: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let months = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    while i < ch.len() && out.len() < MAX_ENTRIES {
        if ch[i] != '@' {
            i += 1;
            continue;
        }
        i += 1;
        let st = i;
        while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_') {
            i += 1;
        }
        let ty: String = ch[st..i].iter().collect();
        while i < ch.len() && ch[i].is_whitespace() {
            i += 1;
        }
        let Some(&open) = ch.get(i) else { break };
        if open != '{' && open != '(' {
            continue;
        }
        let close = if open == '{' { '}' } else { ')' };
        i += 1;
        // Ende des Eintrags (Klammern zählen)
        let body_start = i;
        let mut depth = 1;
        let mut in_q = false;
        while i < ch.len() {
            match ch[i] {
                '\\' => i += 1,
                '"' if open == '(' || depth == 1 => in_q = !in_q,
                c if c == open && !in_q => depth += 1,
                c if c == close && !in_q => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let body: Vec<char> = ch[body_start..i.min(ch.len())].to_vec();
        i += 1;
        let tl = ty.to_ascii_lowercase();
        if matches!(tl.as_str(), "comment" | "preamble") {
            continue;
        }
        if tl == "string" {
            if let Some((k, v)) = split_field(&body, &strings) {
                strings.insert(k.to_ascii_lowercase(), v);
            }
            continue;
        }
        // Schlüssel bis zum ersten Komma
        let comma = body.iter().position(|c| *c == ',');
        let key: String = body[..comma.unwrap_or(body.len())].iter().collect::<String>().trim().to_string();
        let mut s = Source { key, kind: kind_of_bibtex(&ty).into(), ..Default::default() };
        let mut rest = comma.map(|c| &body[c + 1..]).unwrap_or(&[]).to_vec();
        let mut guard = 0;
        while !rest.is_empty() && guard < 200 {
            guard += 1;
            // ein Feld bis zum nächsten Komma auf Klammertiefe 0
            let (mut d, mut q, mut j) = (0i32, false, 0usize);
            while j < rest.len() {
                match rest[j] {
                    '\\' => j += 1,
                    '{' if !q => d += 1,
                    '}' if !q => d -= 1,
                    '"' if d == 0 => q = !q,
                    ',' if d == 0 && !q => break,
                    _ => {}
                }
                j += 1;
            }
            let field = &rest[..j.min(rest.len())];
            if let Some((k, v)) = split_field(field, &strings) {
                apply_field(&mut s, &k.to_ascii_lowercase(), &v, &months);
            }
            rest = if j + 1 <= rest.len() { rest[(j + 1).min(rest.len())..].to_vec() } else { Vec::new() };
        }
        if tl == "mastersthesis" && s.note.is_empty() {
            s.note = "Masterarbeit".into();
        }
        if !s.key.is_empty() || !s.title.is_empty() {
            out.push(s);
        }
    }
    out
}

/// „name = wert“ → (name, ausgewerteter Wert).
fn split_field(f: &[char], strings: &std::collections::HashMap<String, String>) -> Option<(String, String)> {
    let eq = f.iter().position(|c| *c == '=')?;
    let name: String = f[..eq].iter().collect::<String>().trim().to_string();
    if name.is_empty() {
        return None;
    }
    // Wert: Teile mit # verbunden: {…} "…" Zahl Makro
    let v = &f[eq + 1..];
    let mut out = String::new();
    let mut j = 0;
    while j < v.len() {
        while j < v.len() && (v[j].is_whitespace() || v[j] == '#') {
            j += 1;
        }
        if j >= v.len() {
            break;
        }
        match v[j] {
            '{' => {
                let (mut d, st) = (0, j + 1);
                while j < v.len() {
                    match v[j] {
                        '\\' => j += 1,
                        '{' => d += 1,
                        '}' => {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                out.push_str(&v[st..j.min(v.len())].iter().collect::<String>());
                j += 1;
            }
            '"' => {
                let st = j + 1;
                j += 1;
                let mut d = 0;
                while j < v.len() {
                    match v[j] {
                        '\\' => j += 1,
                        '{' => d += 1,
                        '}' => d -= 1,
                        '"' if d <= 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                out.push_str(&v[st..j.min(v.len())].iter().collect::<String>());
                j += 1;
            }
            _ => {
                let st = j;
                while j < v.len() && !v[j].is_whitespace() && v[j] != '#' {
                    j += 1;
                }
                let w: String = v[st..j].iter().collect();
                out.push_str(strings.get(&w.to_ascii_lowercase()).map(String::as_str).unwrap_or(&w));
            }
        }
    }
    Some((name, out))
}

fn apply_field(s: &mut Source, k: &str, v: &str, months: &[&str; 12]) {
    let t = latex_to_text(v);
    match k {
        "author" => s.author = authors_in(v),
        "editor" => s.editor = authors_in(v),
        "title" | "booktitle" if s.title.is_empty() || k == "title" => {
            if k == "booktitle" && s.journal.is_empty() {
                s.journal = t.clone();
            }
            if k == "title" {
                s.title = t;
            } else if s.title.is_empty() {
                s.title = s.journal.clone();
            }
        }
        "year" => s.year = t,
        "date" => {
            if s.year.is_empty() {
                s.year = t.chars().take(4).collect();
            }
        }
        "publisher" => s.publisher = t,
        "address" | "location" => s.place = t,
        "pages" => s.pages = t,
        "url" => s.url = v.trim().to_string(),
        "doi" => s.doi = v.trim().to_string(),
        "edition" => s.edition = t,
        "isbn" | "issn" => s.isbn = t,
        "series" => s.series = t,
        "volume" | "number" if s.volume.is_empty() => s.volume = t,
        "month" => {
            let low = t.to_ascii_lowercase();
            let names = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
            s.month = match names.iter().position(|n| low.starts_with(n)).or_else(|| t.parse::<usize>().ok().filter(|m| (1..=12).contains(m)).map(|m| m - 1)) {
                Some(p) => months[p].to_string(),
                None => t,
            };
        }
        "journal" | "journaltitle" => s.journal = t,
        "institution" | "school" | "organization" => s.institution = t,
        "note" | "annote" => s.note = t,
        _ => {}
    }
}

fn esc_bib(s: &str) -> String {
    s.replace('\\', "\\textbackslash{}").replace('&', "\\&").replace('%', "\\%").replace('#', "\\#").replace('_', "\\_")
}

/// Schreibt Quellen als BibTeX.
pub fn to_bibtex(list: &[Source]) -> String {
    let months = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let mut o = String::new();
    let mut used: Vec<String> = Vec::new();
    for (n, s) in list.iter().enumerate() {
        let mut key: String = s.key.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')).collect();
        if key.is_empty() {
            key = format!("quelle{}", n + 1);
        }
        let base = key.clone();
        let mut k = 2;
        while used.contains(&key) {
            key = format!("{base}{k}");
            k += 1;
        }
        used.push(key.clone());
        o.push_str(&format!("@{}{{{},\n", bibtex_type(&s.kind), key));
        let mut put = |name: &str, v: &str, raw: bool| {
            let v = v.trim();
            if !v.is_empty() {
                o.push_str(&format!("  {name} = {{{}}},\n", if raw { v.to_string() } else { esc_bib(v) }));
            }
        };
        put("author", &s.author.split(';').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" and "), false);
        put("editor", &s.editor.split(';').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" and "), false);
        put("title", &s.title, false);
        let jf = match s.kind.as_str() {
            "Zeitschriftenartikel" => "journal",
            "Aufsatz im Sammelband" | "Konferenzbeitrag" => "booktitle",
            _ => "journal",
        };
        put(jf, &s.journal, false);
        put("year", &s.year, false);
        let m = months.iter().position(|x| x.eq_ignore_ascii_case(s.month.trim()));
        match m {
            Some(p) => put("month", &(p + 1).to_string(), true),
            None => put("month", &s.month, false),
        }
        put("publisher", &s.publisher, false);
        put("address", &s.place, false);
        put("pages", &s.pages, false);
        put("volume", &s.volume, false);
        put("series", &s.series, false);
        put("edition", &s.edition, false);
        put("institution", &s.institution, false);
        put("isbn", &s.isbn, false);
        put("doi", &s.doi, true);
        put("url", &s.url, true);
        put("note", &s.note, false);
        if o.ends_with(",\n") {
            o.truncate(o.len() - 2);
            o.push('\n');
        }
        o.push_str("}\n\n");
    }
    o
}

fn kind_of_ris(t: &str) -> &'static str {
    match t.trim() {
        "BOOK" | "EBOOK" | "EDBOOK" => KINDS[0],
        "JOUR" | "MGZN" | "NEWS" | "EJOUR" => KINDS[1],
        "CHAP" | "ECHAP" => KINDS[2],
        "CONF" | "CPAPER" => KINDS[3],
        "RPRT" => KINDS[4],
        "THES" => KINDS[5],
        "ELEC" | "WEB" | "BLOG" => KINDS[6],
        _ => KINDS[7],
    }
}

fn ris_type(kind: &str) -> &'static str {
    match kind {
        "Buch" => "BOOK",
        "Zeitschriftenartikel" => "JOUR",
        "Aufsatz im Sammelband" => "CHAP",
        "Konferenzbeitrag" => "CONF",
        "Bericht" => "RPRT",
        "Abschlussarbeit" => "THES",
        "Webseite" => "ELEC",
        _ => "GEN",
    }
}

/// Liest RIS.
pub fn parse_ris(text: &str) -> Vec<Source> {
    let mut out = Vec::new();
    let mut cur: Option<Source> = None;
    let mut authors: Vec<String> = Vec::new();
    let mut editors: Vec<String> = Vec::new();
    let (mut sp, mut ep) = (String::new(), String::new());
    for line in text.lines() {
        let l = line.trim_start_matches('\u{FEFF}');
        let (tag, val) = match l.get(..2) {
            Some(t) if l.get(2..6) == Some("  - ") || l.get(2..5) == Some("  -") => (t, l.get(6..).unwrap_or("").trim()),
            _ => continue,
        };
        if tag == "TY" {
            cur = Some(Source { kind: kind_of_ris(val).into(), ..Default::default() });
            authors.clear();
            editors.clear();
            sp.clear();
            ep.clear();
            continue;
        }
        let Some(s) = cur.as_mut() else { continue };
        match tag {
            "ID" => s.key = val.to_string(),
            "AU" | "A1" => authors.push(val.to_string()),
            "ED" | "A2" => editors.push(val.to_string()),
            "TI" | "T1" => s.title = val.to_string(),
            "T2" | "JO" | "JF" | "JA" | "BT" => {
                if s.journal.is_empty() {
                    s.journal = val.to_string();
                }
            }
            "PY" | "Y1" | "DA" => {
                if s.year.is_empty() {
                    s.year = val.chars().take(4).collect();
                }
            }
            "PB" => s.publisher = val.to_string(),
            "CY" => s.place = val.to_string(),
            "SP" => sp = val.to_string(),
            "EP" => ep = val.to_string(),
            "UR" | "L1" | "L2" => {
                if s.url.is_empty() {
                    s.url = val.to_string();
                }
            }
            "DO" => s.doi = val.to_string(),
            "SN" => s.isbn = val.to_string(),
            "VL" | "IS" => {
                if s.volume.is_empty() {
                    s.volume = val.to_string();
                }
            }
            "ET" => s.edition = val.to_string(),
            "T3" => s.series = val.to_string(),
            "N1" | "AB" => {
                if s.note.is_empty() {
                    s.note = val.to_string();
                }
            }
            "ER" => {
                let mut s = cur.take().unwrap_or_default();
                s.author = authors.join("; ");
                s.editor = editors.join("; ");
                s.pages = match (sp.is_empty(), ep.is_empty()) {
                    (false, false) => format!("{sp}–{ep}"),
                    (false, true) => sp.clone(),
                    _ => String::new(),
                };
                if !s.title.is_empty() || !s.key.is_empty() {
                    out.push(s);
                }
                if out.len() >= MAX_ENTRIES {
                    break;
                }
            }
            _ => {}
        }
    }
    out
}

/// Schreibt Quellen als RIS.
pub fn to_ris(list: &[Source]) -> String {
    let mut o = String::new();
    for s in list {
        o.push_str(&format!("TY  - {}\r\n", ris_type(&s.kind)));
        let mut put = |tag: &str, v: &str| {
            let v = v.trim();
            if !v.is_empty() {
                o.push_str(&format!("{tag}  - {v}\r\n"));
            }
        };
        put("ID", &s.key);
        for a in s.author.split(';') {
            put("AU", a);
        }
        for a in s.editor.split(';') {
            put("ED", a);
        }
        put("TI", &s.title);
        put("T2", &s.journal);
        put("PY", &s.year);
        put("PB", &s.publisher);
        put("CY", &s.place);
        match s.pages.split_once(['–', '-']) {
            Some((a, b)) => {
                put("SP", a);
                put("EP", b);
            }
            None => put("SP", &s.pages),
        }
        put("VL", &s.volume);
        put("ET", &s.edition);
        put("T3", &s.series);
        put("SN", &s.isbn);
        put("DO", &s.doi);
        put("UR", &s.url);
        put("N1", &s.note);
        o.push_str("ER  - \r\n\r\n");
    }
    o
}

/// Erkennt das Format am Inhalt und liest die Quellen (BibTeX oder RIS).
pub fn parse_any(text: &str) -> Vec<Source> {
    let t = text.trim_start_matches('\u{FEFF}').trim_start();
    if t.starts_with("TY  -") || t.contains("\nTY  -") {
        parse_ris(text)
    } else {
        parse_bibtex(text)
    }
}

/// Fügt `new` in `list` ein; Quellen mit gleicher Kurzbezeichnung ersetzen die vorhandenen. Rückgabe: (neu, ersetzt).
pub fn merge(list: &mut Vec<Source>, new: Vec<Source>) -> (usize, usize) {
    let (mut added, mut replaced) = (0, 0);
    for mut s in new {
        match list.iter().position(|x| !s.key.is_empty() && x.key == s.key) {
            Some(p) => {
                s.id = list[p].id;
                list[p] = s;
                replaced += 1;
            }
            None => {
                list.push(s);
                added += 1;
            }
        }
    }
    (added, replaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIB: &str = r#"
@string{vlg = "Springer"}
@comment{ignoriert}
@Book{mue20,
  author = {M{\"u}ller, Anna and Meier, Bernd},
  title = {Ein {gro{\ss}es} Buch},
  year = 2020,
  publisher = vlg,
  address = {Berlin},
  month = mar,
  isbn = {978-3-16-148410-0},
}
@article{lee19, author="Lee, Kim", title="Kurz", journal={Zeitschrift f\"ur Tests}, year={2019}, pages={12--18}, volume={7}, doi={10.1000/x_y}}
"#;

    #[test]
    fn bibtex_wird_gelesen() {
        let v = parse_bibtex(BIB);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].key, "mue20");
        assert_eq!(v[0].kind, "Buch");
        assert_eq!(v[0].author, "Müller, Anna; Meier, Bernd");
        assert_eq!(v[0].title, "Ein großes Buch");
        assert_eq!(v[0].publisher, "Springer");
        assert_eq!(v[0].month, "März");
        assert_eq!(v[0].year, "2020");
        assert_eq!(v[1].kind, "Zeitschriftenartikel");
        assert_eq!(v[1].journal, "Zeitschrift für Tests");
        assert_eq!(v[1].pages, "12–18");
        assert_eq!(v[1].doi, "10.1000/x_y");
    }

    #[test]
    fn bibtex_rundlauf() {
        let v = parse_bibtex(BIB);
        let t = to_bibtex(&v);
        let w = parse_bibtex(&t);
        assert_eq!(w.len(), 2);
        for (a, b) in v.iter().zip(&w) {
            assert_eq!(a.key, b.key);
            assert_eq!(a.author, b.author);
            assert_eq!(a.title, b.title);
            assert_eq!(a.year, b.year);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.doi, b.doi);
        }
    }

    #[test]
    fn ris_rundlauf() {
        let v = parse_bibtex(BIB);
        let t = to_ris(&v);
        let w = parse_ris(&t);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].author, "Müller, Anna; Meier, Bernd");
        assert_eq!(w[1].pages, "12–18");
        assert_eq!(w[1].kind, "Zeitschriftenartikel");
        assert_eq!(parse_any(&t).len(), 2);
        assert_eq!(parse_any(BIB).len(), 2);
    }

    #[test]
    fn zusammenfuehren_ersetzt_gleiche_kuerzel() {
        let mut l = parse_bibtex(BIB);
        let n = parse_bibtex("@book{mue20, title={Neu}}\n@book{x1, title={Anders}}");
        assert_eq!(merge(&mut l, n), (1, 1));
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].title, "Neu");
    }

    #[test]
    fn kaputte_eingaben_stuerzen_nicht_ab() {
        for t in ["@", "@book", "@book{", "@book{x,", "@book{x, title = {a", "@book{x, title = \"a", "@@@{{{", "TY  - ", "TY  - BOOK\nER  -", "@book{x, a = b # c # {d}}", "\\", "@book{x, title={\\\"}}"] {
            let _ = parse_bibtex(t);
            let _ = parse_ris(t);
            let _ = parse_any(t);
        }
        assert!(to_bibtex(&[]).is_empty());
    }
}
