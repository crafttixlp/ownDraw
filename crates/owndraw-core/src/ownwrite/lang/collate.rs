//! Sortierregeln je Sprache (für Extras ▸ Sortieren): Deutsch, Deutsch (Telefonbuch), Englisch, Französisch,
//! Spanisch, Schwedisch und binär.
//!
//! Verglichen werden die Grundbuchstaben nach der Reihenfolge der Sprache (Umlaute und Akzente zählen wie ihr
//! Grundbuchstabe, außer wo die Sprache eigene Buchstaben kennt: spanisch „ñ“ nach „n“, schwedisch „å ä ö“ nach „z“).
//! Zahlen im Text zählen nach ihrem Wert („Teil 2“ vor „Teil 10“).

use std::cmp::Ordering;

/// Sortierregel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Collation {
    /// ä = a, ö = o, ü = u, ß = ss (DIN 5007-1).
    #[default]
    De,
    /// ä = ae, ö = oe, ü = ue, ß = ss (DIN 5007-2, Telefonbuch).
    DeTelefon,
    En,
    Fr,
    /// „ñ“ steht hinter „n“.
    Es,
    /// „å“, „ä“, „ö“ stehen hinter „z“.
    Sv,
    /// Nach Unicode-Wert, ohne jede Sprachregel.
    Binary,
}

impl Collation {
    /// Alle Regeln in der Reihenfolge der Auswahlliste.
    pub const ALL: [Collation; 7] = [Collation::De, Collation::DeTelefon, Collation::En, Collation::Fr, Collation::Es, Collation::Sv, Collation::Binary];

    /// Name für die Auswahlliste.
    pub fn name(self) -> &'static str {
        match self {
            Collation::De => "Deutsch",
            Collation::DeTelefon => "Deutsch (Telefonbuch)",
            Collation::En => "Englisch",
            Collation::Fr => "Französisch",
            Collation::Es => "Spanisch",
            Collation::Sv => "Schwedisch",
            Collation::Binary => "Binär (Unicode-Reihenfolge)",
        }
    }

    /// Regel zu einer Sprachkennung („sv-SE“, „es“ …); unbekannte Sprachen sortieren wie Englisch.
    pub fn from_tag(tag: &str) -> Collation {
        let t = tag.trim().to_ascii_lowercase();
        match t.split(['-', '_']).next().unwrap_or("") {
            "de" => Collation::De,
            "fr" => Collation::Fr,
            "es" => Collation::Es,
            "sv" => Collation::Sv,
            _ => Collation::En,
        }
    }

    /// Kurzname für Einstellungen.
    pub fn id(self) -> &'static str {
        match self {
            Collation::De => "de",
            Collation::DeTelefon => "de-telefon",
            Collation::En => "en",
            Collation::Fr => "fr",
            Collation::Es => "es",
            Collation::Sv => "sv",
            Collation::Binary => "binaer",
        }
    }

    /// Umkehrung von [`Collation::id`].
    pub fn from_id(id: &str) -> Option<Collation> {
        Collation::ALL.into_iter().find(|c| c.id() == id)
    }
}

/// Grundbuchstabe(n) eines Zeichens nach der Regel, kleingeschrieben. `None` = Zeichen bleibt unverändert.
fn base(c: char, rule: Collation) -> Option<&'static str> {
    // Sprachspezifische Buchstaben zuerst
    match (rule, c) {
        (Collation::Es, 'ñ') => return Some("n{"),
        (Collation::Sv, 'å') => return Some("{"),
        (Collation::Sv, 'ä' | 'æ') => return Some("|"),
        (Collation::Sv, 'ö' | 'ø') => return Some("}"),
        (Collation::DeTelefon, 'ä') => return Some("ae"),
        (Collation::DeTelefon, 'ö') => return Some("oe"),
        (Collation::DeTelefon, 'ü') => return Some("ue"),
        _ => {}
    }
    Some(match c {
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'ð' => "d",
        'þ' => "th",
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ő' => "o",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ś' | 'š' => "s",
        'ź' | 'ż' | 'ž' => "z",
        'ł' => "l",
        'ř' => "r",
        'ť' => "t",
        _ => return None,
    })
}

/// Vergleichsschlüssel der ersten Stufe (Grundbuchstaben, klein) nach der Regel. Bei [`Collation::Binary`] der Text selbst.
pub fn key(s: &str, rule: Collation) -> String {
    if rule == Collation::Binary {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.trim().chars() {
        for l in c.to_lowercase() {
            match base(l, rule) {
                Some(b) => out.push_str(b),
                None => out.push(l),
            }
        }
    }
    out
}

/// Natürlicher Vergleich: Zahlen nach Wert, Text nach Regel; bei Gleichstand entscheidet die genaue Schreibung
/// (Akzente vor Umlauten, klein vor groß), damit die Ordnung eindeutig ist.
pub fn natural_cmp(a: &str, b: &str, rule: Collation) -> Ordering {
    if rule == Collation::Binary {
        return a.cmp(b);
    }
    let (ka, kb): (Vec<char>, Vec<char>) = (key(a, rule).chars().collect(), key(b, rule).chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < ka.len() && j < kb.len() {
        if ka[i].is_ascii_digit() && kb[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < ka.len() && ka[i].is_ascii_digit() {
                i += 1;
            }
            while j < kb.len() && kb[j].is_ascii_digit() {
                j += 1;
            }
            let (x, y): (String, String) = (ka[si..i].iter().collect(), kb[sj..j].iter().collect());
            let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = ka[i].cmp(&kb[j]);
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (ka.len() - i).cmp(&(kb.len() - j))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sortiert(v: &[&str], r: Collation) -> Vec<String> {
        let mut x: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        x.sort_by(|a, b| natural_cmp(a, b, r));
        x
    }

    #[test]
    fn deutsch_und_telefonbuch() {
        assert_eq!(sortiert(&["Zoo", "Äpfel", "Apfel", "Ast", "Öl"], Collation::De), ["Äpfel", "Apfel", "Ast", "Öl", "Zoo"]);
        // Telefonbuch: ü = ue, also steht „Müller“ wie „Mueller“ (dann nach der Schreibung) und „Mühle“ (muehle) davor
        assert_eq!(sortiert(&["Müller", "Mueller", "Muffel", "Mühle"], Collation::DeTelefon), ["Mühle", "Müller", "Mueller", "Muffel"]);
        assert_eq!(natural_cmp("Müller", "Mueller", Collation::DeTelefon), Ordering::Equal);
        assert_eq!(natural_cmp("Bär", "Baerbel", Collation::DeTelefon), Ordering::Less);
        assert_eq!(natural_cmp("Bär", "Baz", Collation::De), Ordering::Less);
        assert_eq!(key("Straße", Collation::De), "strasse");
    }

    #[test]
    fn spanisch_schwedisch_franzoesisch() {
        // ñ nach n, vor o
        assert_eq!(sortiert(&["oso", "ñandú", "nube", "nz"], Collation::Es), ["nube", "nz", "ñandú", "oso"]);
        // ohne Spanisch-Regel steht ñ wie n
        assert_eq!(natural_cmp("ñandú", "nz", Collation::En), Ordering::Less);
        // Schwedisch: å ä ö nach z
        assert_eq!(sortiert(&["ö", "z", "a", "ä", "å"], Collation::Sv), ["a", "z", "å", "ä", "ö"]);
        assert_eq!(sortiert(&["école", "zèbre", "eau"], Collation::Fr), ["eau", "école", "zèbre"]);
    }

    #[test]
    fn binaer_und_zahlen() {
        assert_eq!(sortiert(&["b", "B", "a", "ä"], Collation::Binary), ["B", "a", "b", "ä"]);
        assert_eq!(sortiert(&["Teil 10", "Teil 2", "Teil 1"], Collation::De), ["Teil 1", "Teil 2", "Teil 10"]);
        assert_eq!(natural_cmp("", "", Collation::Sv), Ordering::Equal);
    }

    #[test]
    fn kennungen() {
        for c in Collation::ALL {
            assert_eq!(Collation::from_id(c.id()), Some(c));
        }
        assert_eq!(Collation::from_tag("sv-SE"), Collation::Sv);
        assert_eq!(Collation::from_tag("xx"), Collation::En);
    }
}
