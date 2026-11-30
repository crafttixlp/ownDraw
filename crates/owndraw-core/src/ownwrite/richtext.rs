//! Einfacher Rich-Text für Kommentare: Der Text bleibt ein `String`, Auszeichnungen stehen als Marken darin
//! (`[b]fett[/b]`, `[i]kursiv[/i]`, `[u]unterstrichen[/u]`). Alte Kommentare ohne Marken sind unverändert gültig.

/// Textstück mit einheitlicher Auszeichnung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

const TAGS: [(&str, &str, u8); 3] = [("[b]", "[/b]", 0), ("[i]", "[/i]", 1), ("[u]", "[/u]", 2)];

/// Zerlegt Text mit Marken in Stücke; unbekannte oder unpaarige Marken bleiben als Text stehen.
pub fn parse(s: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut st = [false; 3];
    let mut cur = String::new();
    let mut i = 0;
    let flush = |cur: &mut String, st: &[bool; 3], out: &mut Vec<Span>| {
        if !cur.is_empty() {
            out.push(Span { text: std::mem::take(cur), bold: st[0], italic: st[1], underline: st[2] });
        }
    };
    'outer: while i < s.len() {
        let rest = &s[i..];
        for (open, close, k) in TAGS {
            let k = k as usize;
            if !st[k] && rest.starts_with(open) && rest[open.len()..].contains(close) {
                flush(&mut cur, &st, &mut out);
                st[k] = true;
                i += open.len();
                continue 'outer;
            }
            if st[k] && rest.starts_with(close) {
                flush(&mut cur, &st, &mut out);
                st[k] = false;
                i += close.len();
                continue 'outer;
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        cur.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut cur, &st, &mut out);
    out
}

/// Text ohne Marken.
pub fn plain(s: &str) -> String {
    parse(s).into_iter().map(|p| p.text).collect()
}

/// Gibt es Marken?
pub fn has_marks(s: &str) -> bool {
    parse(s).iter().any(|p| p.bold || p.italic || p.underline)
}

/// Setzt Stücke wieder zu Text mit Marken zusammen (gleiche Nachbarn werden vereint).
pub fn join(spans: &[Span]) -> String {
    let mut o = String::new();
    for p in spans.iter().filter(|p| !p.text.is_empty()) {
        let tags: [(bool, &str, &str); 3] = [(p.bold, "[b]", "[/b]"), (p.italic, "[i]", "[/i]"), (p.underline, "[u]", "[/u]")];
        for (on, a, _) in tags {
            if on {
                o.push_str(a);
            }
        }
        o.push_str(&p.text);
        for (on, _, b) in tags.iter().rev() {
            if *on {
                o.push_str(b);
            }
        }
    }
    o
}

/// Schaltet fett (`kind` 0), kursiv (1) oder unterstrichen (2) für die Zeichen `a..b` (Zählung im Text ohne Marken) um:
/// Ist schon alles so ausgezeichnet, wird es entfernt, sonst gesetzt. Liefert den neuen Text mit Marken.
pub fn toggle(s: &str, a: usize, b: usize, kind: u8) -> String {
    let spans = parse(s);
    let chars: Vec<(char, [bool; 3])> = spans.iter().flat_map(|p| p.text.chars().map(move |c| (c, [p.bold, p.italic, p.underline]))).collect();
    let (a, b) = (a.min(b).min(chars.len()), a.max(b).min(chars.len()));
    if a == b || kind > 2 {
        return s.to_string();
    }
    let all = chars[a..b].iter().all(|(_, f)| f[kind as usize]);
    let mut out: Vec<Span> = Vec::new();
    for (i, (c, f)) in chars.iter().enumerate() {
        let mut f = *f;
        if i >= a && i < b {
            f[kind as usize] = !all;
        }
        match out.last_mut() {
            Some(l) if [l.bold, l.italic, l.underline] == f => l.text.push(*c),
            _ => out.push(Span { text: c.to_string(), bold: f[0], italic: f[1], underline: f[2] }),
        }
    }
    join(&out)
}

/// Zeichenstelle `i` im Text mit Marken → Stelle im Text ohne Marken (Marken zählen nicht mit).
pub fn plain_index(s: &str, i: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let i = i.min(chars.len());
    let mut n = 0;
    let mut k = 0;
    while k < i {
        let rest: String = chars[k..chars.len().min(k + 4)].iter().collect();
        let tag = TAGS.iter().flat_map(|(o, c, _)| [*o, *c]).find(|t| rest.starts_with(t));
        match tag {
            Some(t) if k + t.chars().count() <= i => k += t.chars().count(),
            Some(_) => break,
            None => {
                n += 1;
                k += 1;
            }
        }
    }
    n
}

/// Auszeichnung je Zeichen für Bearbeitungsfenster: Bit 0 fett, Bit 1 kursiv, Bit 2 unterstrichen.
pub const FETT: u8 = 1;
pub const KURSIV: u8 = 2;
pub const UNTERSTRICHEN: u8 = 4;

/// Zerlegt Text mit Marken in den reinen Text und die Auszeichnung je Zeichen.
pub fn to_chars(s: &str) -> (String, Vec<u8>) {
    let mut text = String::new();
    let mut fm = Vec::new();
    for p in parse(s) {
        let f = (p.bold as u8) | ((p.italic as u8) << 1) | ((p.underline as u8) << 2);
        for ch in p.text.chars() {
            text.push(ch);
            fm.push(f);
        }
    }
    (text, fm)
}

/// Setzt reinen Text und Auszeichnung je Zeichen wieder zu Text mit Marken zusammen.
pub fn from_chars(text: &str, fm: &[u8]) -> String {
    let mut spans: Vec<Span> = Vec::new();
    for (i, ch) in text.chars().enumerate() {
        // Zeilenumbrüche tragen keine Auszeichnung, damit Marken nie über Zeilen reichen
        let f = if ch == '\n' { 0 } else { fm.get(i).copied().unwrap_or(0) };
        let (b, it, u) = (f & FETT != 0, f & KURSIV != 0, f & UNTERSTRICHEN != 0);
        match spans.last_mut() {
            Some(l) if l.bold == b && l.italic == it && l.underline == u => l.text.push(ch),
            _ => spans.push(Span { text: ch.to_string(), bold: b, italic: it, underline: u }),
        }
    }
    join(&spans)
}

/// Passt die Auszeichnung an eine Textänderung an (gemeinsamer Anfang und Ende bleiben, eingefügter Text erbt die
/// Auszeichnung des Zeichens davor).
pub fn adjust(old: &str, new: &str, fm: &[u8]) -> Vec<u8> {
    let o: Vec<char> = old.chars().collect();
    let n: Vec<char> = new.chars().collect();
    let mut pre = 0;
    while pre < o.len() && pre < n.len() && o[pre] == n[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < o.len() - pre && suf < n.len() - pre && o[o.len() - 1 - suf] == n[n.len() - 1 - suf] {
        suf += 1;
    }
    let get = |i: usize| fm.get(i).copied().unwrap_or(0);
    let inherit = if pre > 0 { get(pre - 1) } else { get(0) };
    let mut out = Vec::with_capacity(n.len());
    out.extend((0..pre).map(get));
    out.extend(std::iter::repeat(inherit).take(n.len() - pre - suf));
    out.extend((0..suf).map(|k| get(o.len() - suf + k)));
    out
}

/// Schaltet ein Auszeichnungsbit für die Zeichen `a..b` um: Ist schon alles so ausgezeichnet, wird es entfernt.
pub fn toggle_chars(fm: &mut [u8], a: usize, b: usize, bit: u8) {
    let (a, b) = (a.min(b).min(fm.len()), a.max(b).min(fm.len()));
    if a == b {
        return;
    }
    let all = fm[a..b].iter().all(|f| f & bit != 0);
    for f in &mut fm[a..b] {
        if all {
            *f &= !bit;
        } else {
            *f |= bit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stelle_ohne_marken() {
        let t = "a [b]fett[/b] x";
        assert_eq!(plain_index(t, 0), 0);
        assert_eq!(plain_index(t, 2), 2);
        assert_eq!(plain_index(t, 5), 2);
        assert_eq!(plain_index(t, 9), 6);
        assert_eq!(plain_index(t, 99), plain(t).chars().count());
    }

    #[test]
    fn marken_lesen_und_entfernen() {
        let p = parse("a [b]fett[/b] und [i]kursiv [u]beides[/u][/i]!");
        assert_eq!(plain("a [b]fett[/b] und [i]kursiv [u]beides[/u][/i]!"), "a fett und kursiv beides!");
        assert!(p.iter().any(|x| x.bold && x.text == "fett"));
        assert!(p.iter().any(|x| x.italic && x.underline && x.text == "beides"));
        // unpaarig bleibt Text
        assert_eq!(plain("[b]offen"), "[b]offen");
        assert_eq!(plain("kein [x]Tag"), "kein [x]Tag");
        assert_eq!(plain(""), "");
        assert!(!has_marks("nichts"));
    }

    #[test]
    fn umschalten_und_rundreise() {
        let t = toggle("Hallo Welt", 0, 5, 0);
        assert_eq!(t, "[b]Hallo[/b] Welt");
        assert_eq!(plain(&t), "Hallo Welt");
        assert_eq!(toggle(&t, 0, 5, 0), "Hallo Welt");
        let t2 = toggle(&t, 2, 8, 1);
        assert_eq!(plain(&t2), "Hallo Welt");
        assert!(parse(&t2).iter().any(|x| x.bold && x.italic));
        // Bereich außerhalb / leer: unverändert, kein Absturz
        assert_eq!(toggle("abc", 5, 9, 0), "abc");
        assert_eq!(toggle("abc", 1, 1, 0), "abc");
        assert_eq!(toggle("äö", 0, 1, 2), "[u]ä[/u]ö");
    }

    #[test]
    fn zeichenweise_auszeichnung() {
        let (t, mut fm) = to_chars("ab [b]cd[/b] e");
        assert_eq!(t, "ab cd e");
        assert_eq!(fm.iter().filter(|f| **f == FETT).count(), 2);
        toggle_chars(&mut fm, 0, 2, KURSIV);
        assert_eq!(from_chars(&t, &fm), "[i]ab[/i] [b]cd[/b] e");
        // Einfügen erbt die Auszeichnung des Zeichens davor
        let neu = "ab cXd e";
        let fm2 = adjust(&t, neu, &fm);
        assert_eq!(fm2.len(), neu.chars().count());
        assert_eq!(fm2[4], FETT);
        // Löschen und beliebige Eingaben stürzen nicht ab
        assert_eq!(adjust("abc", "", &[1, 1, 1]), Vec::<u8>::new());
        assert_eq!(adjust("", "xy", &[]).len(), 2);
        let mut leer: Vec<u8> = Vec::new();
        toggle_chars(&mut leer, 3, 9, FETT);
    }
}
