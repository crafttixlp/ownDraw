//! Adressbuch aus vCard-Dateien (.vcf, Version 2.1/3.0/4.0): Karten lesen, Felder wählen und zuordnen, daraus eine
//! Datenquelle für den Serienbrief bauen. Das Dokument merkt sich die Verknüpfung ([`AddressLink`]) und kann sie
//! jederzeit aktualisieren.

use super::model::MergeData;
use serde::{Deserialize, Serialize};

/// Verknüpfung zu einem Adressbuch (Datei oder Ordner mit .vcf-Dateien).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddressLink {
    /// Name der Datenquelle im Dokument (wie `MergeData::name`).
    pub name: String,
    /// Ort der Datei bzw. des Ordners (Schlüssel der Plattform, z. B. `path:/…`).
    pub key: String,
    /// Ordner mit mehreren .vcf-Dateien statt einer Datei.
    pub folder: bool,
    /// Zuordnung: (Spaltenname in der Datenquelle, Eigenschaft aus [`PROPS`]).
    pub map: Vec<(String, String)>,
}

/// Eigenschaften einer Karte: (Kennung, Anzeigename, Standardspalte).
pub const PROPS: [(&str, &str, &str); 18] = [
    ("fn", "Vollständiger Name", "Name"),
    ("given", "Vorname", "Vorname"),
    ("family", "Nachname", "Nachname"),
    ("prefix", "Anrede/Titel", "Titel"),
    ("org", "Firma", "Firma"),
    ("title", "Position", "Position"),
    ("street", "Straße", "Straße"),
    ("zip", "Postleitzahl", "PLZ"),
    ("city", "Ort", "Ort"),
    ("country", "Land", "Land"),
    ("tel", "Telefon", "Telefon"),
    ("mobile", "Mobiltelefon", "Mobil"),
    ("work", "Telefon geschäftlich", "Telefon geschäftlich"),
    ("email", "E-Mail", "E-Mail"),
    ("url", "Webseite", "Webseite"),
    ("bday", "Geburtstag", "Geburtstag"),
    ("note", "Notiz", "Notiz"),
    ("label", "Adresse in einer Zeile", "Adresse"),
];

/// Eine Karte: Eigenschaft → Wert (nur die gefüllten, in der Reihenfolge von [`PROPS`] abrufbar).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    vals: Vec<(&'static str, String)>,
}

impl Card {
    pub fn get(&self, id: &str) -> &str {
        self.vals.iter().find(|(k, _)| *k == id).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    fn set(&mut self, id: &'static str, v: String) {
        let v = v.trim().to_string();
        if v.is_empty() || !self.get(id).is_empty() {
            return;
        }
        self.vals.push((id, v));
    }
    pub fn is_empty(&self) -> bool {
        self.vals.is_empty()
    }
}

const MAX_CARDS: usize = 50_000;

fn unesc(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(x) => out.push(x),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Teilt an `;` ohne maskierte Trenner.
fn split_semi(v: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut esc = false;
    for c in v.chars() {
        if esc {
            out.last_mut().map(|s| {
                s.push('\\');
                s.push(c)
            });
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ';' {
            out.push(String::new());
        } else {
            out.last_mut().map(|s| s.push(c));
        }
    }
    out.into_iter().map(|s| unesc(&s)).collect()
}

/// Quoted-printable (vCard 2.1) und Zeichensatz-Angabe: nur UTF-8/Latin-1 grob unterstützt.
fn qp_decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            if let Some(x) = v.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    match String::from_utf8(out.clone()) {
        Ok(s) => s,
        Err(_) => out.iter().map(|b| *b as char).collect(),
    }
}

/// Liest alle Karten aus dem Text einer .vcf-Datei.
pub fn parse(s: &str) -> Vec<Card> {
    let mut lines: Vec<String> = Vec::new();
    let mut qp_open = false;
    for l in s.trim_start_matches('\u{FEFF}').replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if qp_open && !lines.is_empty() {
            // weicher Zeilenumbruch (vCard 2.1, quoted-printable): am Zeilenende „=“
            qp_open = l.ends_with('=');
            let t = if qp_open { &l[..l.len() - 1] } else { l };
            if let Some(last) = lines.last_mut() {
                last.push_str(t);
            }
        } else if (l.starts_with(' ') || l.starts_with('\t')) && !lines.is_empty() {
            if let Some(last) = lines.last_mut() {
                last.push_str(l.get(1..).unwrap_or(""));
            }
        } else if l.ends_with('=') && l.to_ascii_uppercase().contains("QUOTED-PRINTABLE") {
            qp_open = true;
            lines.push(l[..l.len() - 1].to_string());
        } else {
            lines.push(l.to_string());
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<Card> = None;
    for l in lines {
        let up = l.to_ascii_uppercase();
        if up.starts_with("BEGIN:VCARD") {
            cur = Some(Card::default());
            continue;
        }
        if up.starts_with("END:VCARD") {
            if let Some(c) = cur.take() {
                if !c.is_empty() {
                    out.push(c);
                    if out.len() >= MAX_CARDS {
                        break;
                    }
                }
            }
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        let Some((key, raw)) = l.split_once(':') else { continue };
        let parts: Vec<&str> = key.split(';').collect();
        let name = parts[0].rsplit('.').next().unwrap_or("").to_ascii_uppercase();
        let params = parts[1..].join(";").to_ascii_uppercase();
        let val = if params.contains("QUOTED-PRINTABLE") { qp_decode(raw) } else { raw.to_string() };
        let kind = |t: &str| params.contains(t);
        match name.as_str() {
            "FN" => c.set("fn", unesc(&val)),
            "N" => {
                let p = split_semi(&val);
                c.set("family", p.first().cloned().unwrap_or_default());
                c.set("given", p.get(1).cloned().unwrap_or_default());
                c.set("prefix", p.get(3).cloned().unwrap_or_default());
            }
            "ORG" => c.set("org", split_semi(&val).first().cloned().unwrap_or_default()),
            "TITLE" => c.set("title", unesc(&val)),
            "ADR" => {
                let p = split_semi(&val);
                let g = |i: usize| p.get(i).cloned().unwrap_or_default();
                c.set("street", g(2));
                c.set("city", g(3));
                c.set("zip", g(5));
                c.set("country", g(6));
                let line = [g(2), format!("{} {}", g(5), g(3)).trim().to_string(), g(6)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
                c.set("label", line);
            }
            "TEL" => {
                let v = unesc(&val);
                if kind("CELL") || kind("MOBILE") {
                    c.set("mobile", v.clone());
                }
                if kind("WORK") {
                    c.set("work", v.clone());
                }
                if !(kind("CELL") || kind("MOBILE") || kind("WORK")) || kind("VOICE") || kind("HOME") {
                    c.set("tel", v);
                }
            }
            "EMAIL" => c.set("email", unesc(&val)),
            "URL" => c.set("url", unesc(&val)),
            "BDAY" => {
                let v = unesc(&val);
                let d: String = v.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
                let d = if d.len() == 8 && !d.contains('-') { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { d };
                // JJJJ-MM-TT → TT.MM.JJJJ
                let p: Vec<&str> = d.split('-').collect();
                c.set("bday", if p.len() == 3 { format!("{}.{}.{}", p[2].get(..2).unwrap_or(p[2]), p[1], p[0]) } else { v });
            }
            "NOTE" => c.set("note", unesc(&val)),
            _ => {}
        }
    }
    out
}

/// Standardzuordnung: jede Eigenschaft in ihre Standardspalte.
pub fn default_map() -> Vec<(String, String)> {
    PROPS.iter().filter(|p| !matches!(p.0, "prefix" | "title" | "work" | "url" | "bday" | "note" | "label")).map(|p| (p.2.to_string(), p.0.to_string())).collect()
}

/// Datenquelle aus Karten nach Zuordnung (`map` leer = Standardzuordnung).
pub fn build(cards: &[Card], map: &[(String, String)]) -> MergeData {
    let default;
    let map = if map.is_empty() {
        default = default_map();
        &default
    } else {
        map
    };
    let map: Vec<&(String, String)> = map.iter().filter(|(c, p)| !c.trim().is_empty() && PROPS.iter().any(|x| x.0 == p)).collect();
    if map.is_empty() || cards.is_empty() {
        return MergeData::default();
    }
    let head: Vec<String> = map.iter().map(|(c, _)| c.trim().to_string()).collect();
    let rows: Vec<Vec<String>> = cards
        .iter()
        .map(|card| {
            map.iter()
                .map(|(_, p)| {
                    let v = card.get(p);
                    if v.is_empty() && p == "fn" {
                        [card.get("given"), card.get("family")].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ")
                    } else {
                        v.to_string()
                    }
                })
                .collect()
        })
        .collect();
    MergeData { head, rows, ..Default::default() }
}

/// Übernimmt die Daten einer Verknüpfung ins Dokument: Eine Datenquelle gleichen Namens wird ersetzt, sonst wird die neue
/// zur aktiven (die bisherige aktive rückt in die weiteren Quellen). Die Verknüpfung selbst wird (nach Ort) ersetzt
/// oder ergänzt. Rückgabe: Anzahl der Datensätze.
pub fn apply_link(d: &mut super::model::Doc, link: &AddressLink, mut data: MergeData) -> usize {
    data.name = link.name.clone();
    let n = data.rows.len();
    if d.merge.as_ref().is_some_and(|m| m.name == link.name) {
        let skip: Vec<usize> = d.merge.as_ref().map(|m| m.skip.iter().copied().filter(|i| *i < n).collect()).unwrap_or_default();
        data.skip = skip;
        d.merge = Some(data);
    } else if let Some(x) = d.data_sources.iter_mut().find(|m| m.name == link.name) {
        *x = data;
    } else if let Some(old) = d.merge.replace(data) {
        if !old.head.is_empty() {
            d.data_sources.push(old);
        }
    }
    match d.address_links.iter_mut().find(|l| l.key == link.key) {
        Some(l) => *l = link.clone(),
        None => d.address_links.push(link.clone()),
    }
    n
}

/// Karten aus mehreren Dateien (Name, Inhalt): alle Karten hintereinander.
pub fn parse_all(files: &[(String, String)]) -> Vec<Card> {
    let mut v = Vec::new();
    for (_, t) in files {
        v.extend(parse(t));
        if v.len() >= MAX_CARDS {
            v.truncate(MAX_CARDS);
            break;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Erika Muster\r\nN:Muster;Erika;;Dr.;\r\nORG:Firma\\, GmbH;Abt\r\nTITLE:Leiterin\r\nADR;TYPE=home:;;Hauptstr. 1;Berlin;;10115;Deutschland\r\nTEL;TYPE=cell:+49 171 1\r\nTEL;TYPE=work:+49 30 2\r\nTEL;TYPE=home,voice:+49 30 3\r\nitem1.EMAIL;TYPE=INTERNET:erika@example.org\r\nBDAY:19800131\r\nNOTE:Zeile eins\\nZeile zwei\r\nEND:VCARD\r\nBEGIN:VCARD\r\nN:Beispiel;Max\r\nEND:VCARD\r\nBEGIN:VCARD\r\nEND:VCARD\r\n";

    #[test]
    fn verknuepfung_ersetzt_gleichnamige_quelle() {
        let mut d = super::super::model::Doc::new();
        let link = AddressLink { name: "Adressen".into(), key: "path:/a.vcf".into(), folder: false, map: Vec::new() };
        let a = build(&parse(V), &[]);
        assert_eq!(apply_link(&mut d, &link, a), 2);
        assert_eq!(d.merge.as_ref().map(|m| m.name.as_str()), Some("Adressen"));
        d.merge.as_mut().unwrap().skip = vec![1];
        let b = build(&parse("BEGIN:VCARD\nFN:Nur Einer\nEND:VCARD\n"), &[]);
        assert_eq!(apply_link(&mut d, &link, b), 1);
        assert_eq!(d.merge.as_ref().unwrap().rows.len(), 1);
        // Auslassung außerhalb der neuen Zeilen fällt weg
        assert!(d.merge.as_ref().unwrap().skip.is_empty());
        assert_eq!(d.address_links.len(), 1);
        // andere Quelle: die bisherige aktive rückt nach
        let link2 = AddressLink { name: "Zweite".into(), key: "path:/b.vcf".into(), ..AddressLink::default() };
        apply_link(&mut d, &link2, build(&parse(V), &[]));
        assert_eq!(d.merge.as_ref().unwrap().name, "Zweite");
        assert_eq!(d.data_sources.len(), 1);
        assert_eq!(d.address_links.len(), 2);
    }

    #[test]
    fn karten_werden_gelesen() {
        let c = parse(V);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].get("fn"), "Erika Muster");
        assert_eq!(c[0].get("family"), "Muster");
        assert_eq!(c[0].get("prefix"), "Dr.");
        assert_eq!(c[0].get("org"), "Firma, GmbH");
        assert_eq!(c[0].get("zip"), "10115");
        assert_eq!(c[0].get("mobile"), "+49 171 1");
        assert_eq!(c[0].get("work"), "+49 30 2");
        assert_eq!(c[0].get("tel"), "+49 30 3");
        assert_eq!(c[0].get("email"), "erika@example.org");
        assert_eq!(c[0].get("bday"), "31.01.1980");
        assert_eq!(c[0].get("note"), "Zeile eins Zeile zwei");
        assert_eq!(c[0].get("label"), "Hauptstr. 1, 10115 Berlin, Deutschland");
    }

    #[test]
    fn zuordnung_bestimmt_die_spalten() {
        let c = parse(V);
        let m = build(&c, &[("Anschrift".into(), "label".into()), ("Wer".into(), "fn".into()), ("Leer".into(), "ungueltig".into())]);
        assert_eq!(m.head, vec!["Anschrift".to_string(), "Wer".to_string()]);
        assert_eq!(m.rows[0][1], "Erika Muster");
        assert_eq!(m.rows[1][1], "Max Beispiel");
        let d = build(&c, &[]);
        assert_eq!(d.head.len(), default_map().len());
        assert_eq!(d.rows.len(), 2);
        assert!(build(&[], &[]).head.is_empty());
    }

    #[test]
    fn quoted_printable_und_fortsetzung() {
        let v = "BEGIN:VCARD\nVERSION:2.1\nFN;ENCODING=QUOTED-PRINTABLE:M=C3=BCller\nNOTE:lang\n er Text\nEND:VCARD\n";
        let c = parse(v);
        assert_eq!(c[0].get("fn"), "Müller");
        assert_eq!(c[0].get("note"), "langer Text");
    }

    #[test]
    fn kaputtes_stuerzt_nicht_ab() {
        for t in ["", "BEGIN:VCARD", "END:VCARD", "BEGIN:VCARD\nFN", "BEGIN:VCARD\nN:;;;;;;;\nEND:VCARD", "BEGIN:VCARD\nFN;ENCODING=QUOTED-PRINTABLE:=\nEND:VCARD", "BEGIN:VCARD\nBDAY:x\nEND:VCARD", "\\"] {
            let c = parse(t);
            let _ = build(&c, &[]);
        }
    }
}
