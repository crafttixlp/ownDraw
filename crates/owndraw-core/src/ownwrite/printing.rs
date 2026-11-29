//! Druckplan: Seitenbereich („1-3,5“), nur gerade/ungerade, umgekehrte Reihenfolge, Exemplare, Seiten pro Blatt
//! (1/2/4/6/9/16) und Broschüre. Der Plan sagt nur, welche Seite wohin kommt; gezeichnet wird in `render.rs`.

use super::edit;
use super::model::*;

/// Obergrenze für die Zahl der Blätter eines Auftrags (Schutz vor Eingabefehlern wie 99 Exemplare × 1000 Seiten).
pub const MAX_SHEETS: usize = 5000;

/// Welche Seiten (nach Seitenzahl, nicht nach Nummernanzeige).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Parity {
    #[default]
    All,
    /// Nur Seiten 1, 3, 5 …
    Odd,
    /// Nur Seiten 2, 4, 6 …
    Even,
}

/// Wie Kommentare gedruckt werden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentPrint {
    #[default]
    None,
    /// Seite verkleinert, Kommentare in einer Randspalte rechts daneben.
    Margin,
    /// Alle Kommentare als Liste auf zusätzlichen Seiten am Ende.
    End,
}

/// Druckplan.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Gewählte Seiten (ab 0, aufsteigend, ohne Doppelte).
    pub pages: Vec<usize>,
    pub parity: Parity,
    /// Exemplare (sortiert: Seite 1–n, dann noch einmal).
    pub copies: u32,
    pub reverse: bool,
    /// 1, 2, 4, 6, 9 oder 16.
    pub per_sheet: u8,
    /// Broschüre: je Blatt zwei Seiten, so gefaltet, dass sie in der richtigen Reihenfolge liegen.
    pub booklet: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { pages: Vec::new(), parity: Parity::All, copies: 1, reverse: false, per_sheet: 1, booklet: false }
    }
}

/// Ein Blatt: Raster aus `cols × rows` Zellen, jede eine Seite (ab 0) oder leer.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub cells: Vec<Option<usize>>,
    pub cols: usize,
    pub rows: usize,
}

/// Seitenzahlen aus Text wie „1-3,5“, „-4“ (bis 4), „7-“ (ab 7), „2;4“ (Trenner Komma, Semikolon, Leerraum).
/// Ergebnis ab 0, aufsteigend, ohne Doppelte; Seiten außerhalb von `1..=total` sind ein Fehler.
pub fn parse_pages(s: &str, total: usize) -> Result<Vec<usize>, String> {
    let mut out: Vec<usize> = Vec::new();
    let num = |t: &str| -> Result<usize, String> { t.trim().parse::<usize>().map_err(|_| format!("„{}“ ist keine Seitenzahl.", t.trim())) };
    for part in s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once(['-', '–']) {
            Some((x, y)) => {
                let x = x.trim();
                let y = y.trim();
                let a = if x.is_empty() { 1 } else { num(x)? };
                let b = if y.is_empty() { total } else { num(y)? };
                (a.min(b), a.max(b))
            }
            None => {
                let n = num(part)?;
                (n, n)
            }
        };
        if a == 0 || b == 0 {
            return Err("Seitenzahlen beginnen bei 1.".into());
        }
        if b > total {
            return Err(format!("Das Dokument hat nur {total} Seite{}.", if total == 1 { "" } else { "n" }));
        }
        out.extend(a - 1..b);
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        return Err("Keine Seiten angegeben.".into());
    }
    Ok(out)
}

/// Raster (Spalten, Zeilen) für `n` Seiten je Blatt.
pub fn grid(n: u8) -> (usize, usize) {
    match n {
        2 => (2, 1),
        4 => (2, 2),
        6 => (3, 2),
        9 => (3, 3),
        16 => (4, 4),
        _ => (1, 1),
    }
}

/// Gedruckte Seiten in Druckreihenfolge für ein Exemplar: Bereich, gerade/ungerade, Umkehrung. Leerer Bereich = alle.
pub fn page_order(total: usize, plan: &Plan) -> Vec<usize> {
    let base: Vec<usize> = if plan.pages.is_empty() { (0..total).collect() } else { plan.pages.iter().copied().filter(|p| *p < total).collect() };
    let mut v: Vec<usize> = base
        .into_iter()
        .filter(|p| match plan.parity {
            Parity::All => true,
            Parity::Odd => p % 2 == 0,
            Parity::Even => p % 2 == 1,
        })
        .collect();
    if plan.reverse && !plan.booklet {
        v.reverse();
    }
    v
}

/// Blätter für die Seitenfolge `order`. Broschüre: je Papierblatt eine Vorder- und eine Rückseite mit je zwei Seiten
/// (Doppelseite, Wenden an der kurzen Kante); fehlende Seiten bleiben leer.
pub fn make_sheets(order: &[usize], per_sheet: u8, booklet: bool) -> Vec<Sheet> {
    if booklet {
        let n = order.len().div_ceil(4) * 4;
        let at = |i: usize| order.get(i).copied();
        let mut v = Vec::new();
        for s in 0..n / 4 {
            v.push(Sheet { cells: vec![at(n - 1 - 2 * s), at(2 * s)], cols: 2, rows: 1 });
            v.push(Sheet { cells: vec![at(2 * s + 1), at(n - 2 - 2 * s)], cols: 2, rows: 1 });
        }
        return v;
    }
    let (cols, rows) = grid(per_sheet);
    let k = cols * rows;
    order
        .chunks(k)
        .map(|c| {
            let mut cells: Vec<Option<usize>> = c.iter().map(|p| Some(*p)).collect();
            cells.resize(k, None);
            Sheet { cells, cols, rows }
        })
        .collect()
}

/// Alle Blätter des Auftrags einschließlich der Exemplare (sortiert; bei Überschreitung von [`MAX_SHEETS`] abgeschnitten).
pub fn sheets(total: usize, plan: &Plan) -> Vec<Sheet> {
    let order = page_order(total, plan);
    let one = make_sheets(&order, plan.per_sheet, plan.booklet);
    let copies = plan.copies.clamp(1, 99) as usize;
    let mut out = Vec::new();
    for _ in 0..copies {
        if out.len() + one.len() > MAX_SHEETS {
            break;
        }
        out.extend(one.iter().cloned());
    }
    if out.is_empty() {
        out = one.into_iter().take(MAX_SHEETS).collect();
    }
    out
}

/// Kopie des Dokuments für den Druck: Platzhalter („<Hier klicken>“) bleiben nur stehen, wenn `placeholders` gesetzt ist.
/// Ausgeblendeten Text steuert der Satz (`Cx::show_hidden`).
pub fn prepare_doc(doc: &Doc, placeholders: bool) -> Doc {
    let mut d = doc.clone();
    if !placeholders {
        super::notes::edit_paras_where(
            &mut d,
            &|p| p.runs.iter().any(|r| matches!(r.a.inl, Some(Inline::Field(Field::Placeholder { .. })))),
            &mut |p| {
                for r in &mut p.runs {
                    if matches!(r.a.inl, Some(Inline::Field(Field::Placeholder { .. }))) {
                        r.a.inl = Some(Inline::Field(Field::Hidden { text: String::new(), hidden: true, cond: String::new() }));
                    }
                }
            },
        );
    }
    d
}

/// Kommentare als Text für die Liste am Ende bzw. die Randspalte: „[1] Autor, Zeit: Text“ samt Antworten.
pub fn comment_lines(doc: &Doc, ids: &[u32]) -> Vec<String> {
    let mut v = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        let Some(c) = doc.comments.iter().find(|c| c.id == *id) else { continue };
        let mut t = format!("[{}] {}: {}", n + 1, if c.author.is_empty() { "Unbekannt" } else { &c.author }, super::richtext::plain(&c.text));
        for r in &c.replies {
            t.push_str(&format!("\n    Antwort von {}: {}", r.author, super::richtext::plain(&r.text)));
        }
        v.push(t);
    }
    v
}

/// Zeichen der Auswahl „nur Auswahl“: Seitenmenge, auf die die Auswahl `a..b` fällt, hängt vom Satz ab – darum hier nur
/// der Text, der gedruckt werden soll (leer = nichts ausgewählt).
pub fn selection_text(doc: &Doc, a: Pos, b: Pos) -> String {
    if a == b {
        return String::new();
    }
    edit::text_of(doc, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seitenbereich_lesen() {
        assert_eq!(parse_pages("1-3,5", 10).unwrap(), vec![0, 1, 2, 4]);
        assert_eq!(parse_pages(" 5 ; 2-3 7", 10).unwrap(), vec![1, 2, 4, 6]);
        assert_eq!(parse_pages("-3", 10).unwrap(), vec![0, 1, 2]);
        assert_eq!(parse_pages("8-", 10).unwrap(), vec![7, 8, 9]);
        assert_eq!(parse_pages("4-2", 10).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_pages("2,2,1-2", 10).unwrap(), vec![0, 1]);
        assert!(parse_pages("0", 10).is_err());
        assert!(parse_pages("11", 10).is_err());
        assert!(parse_pages("a", 10).is_err());
        assert!(parse_pages("", 10).is_err());
        assert!(parse_pages("1-", 0).is_err());
        assert!(parse_pages("99999999999999999999999", 10).is_err());
    }

    #[test]
    fn reihenfolge_gerade_ungerade_umgekehrt() {
        let p = Plan::default();
        assert_eq!(page_order(5, &p), vec![0, 1, 2, 3, 4]);
        assert_eq!(page_order(5, &Plan { parity: Parity::Odd, ..Plan::default() }), vec![0, 2, 4]);
        assert_eq!(page_order(5, &Plan { parity: Parity::Even, ..Plan::default() }), vec![1, 3]);
        assert_eq!(page_order(5, &Plan { reverse: true, ..Plan::default() }), vec![4, 3, 2, 1, 0]);
        assert_eq!(page_order(5, &Plan { pages: vec![1, 2, 3, 40], ..Plan::default() }), vec![1, 2, 3]);
        assert_eq!(page_order(0, &p), Vec::<usize>::new());
    }

    #[test]
    fn blaetter_je_seite_und_exemplare() {
        let s = sheets(5, &Plan { per_sheet: 2, ..Plan::default() });
        assert_eq!(s.len(), 3);
        assert_eq!(s[2].cells, vec![Some(4), None]);
        let s = sheets(5, &Plan { per_sheet: 4, copies: 2, ..Plan::default() });
        assert_eq!(s.len(), 4);
        assert_eq!((s[0].cols, s[0].rows), (2, 2));
        let s = sheets(3, &Plan { per_sheet: 6, ..Plan::default() });
        assert_eq!(s[0].cells.len(), 6);
        assert_eq!((s[0].cols, s[0].rows), (3, 2));
        assert_eq!(sheets(0, &Plan::default()).len(), 0);
        // Schutz gegen riesige Aufträge
        let s = sheets(2000, &Plan { copies: 99, ..Plan::default() });
        assert!(s.len() <= MAX_SHEETS && !s.is_empty());
        // unbekannte Zahl je Blatt = 1
        assert_eq!(sheets(2, &Plan { per_sheet: 7, ..Plan::default() }).len(), 2);
    }

    #[test]
    fn broschuere_acht_seiten() {
        let order: Vec<usize> = (0..8).collect();
        let s = make_sheets(&order, 1, true);
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].cells, vec![Some(7), Some(0)]);
        assert_eq!(s[1].cells, vec![Some(1), Some(6)]);
        assert_eq!(s[2].cells, vec![Some(5), Some(2)]);
        assert_eq!(s[3].cells, vec![Some(3), Some(4)]);
        // 5 Seiten: aufgefüllt auf 8
        let s = make_sheets(&(0..5).collect::<Vec<_>>(), 1, true);
        assert_eq!(s[0].cells, vec![None, Some(0)]);
        assert_eq!(s[1].cells, vec![Some(1), None]);
        assert_eq!(s.len(), 4);
        assert!(make_sheets(&[], 1, true).is_empty());
    }

    #[test]
    fn platzhalter_nicht_drucken() {
        let mut d = Doc::default();
        let at = Pos::body(0, 0);
        edit::insert_inline(&mut d, at, Inline::Field(Field::Placeholder { hint: "Name".into(), kind: Default::default() }), &Attr::default());
        let kept = prepare_doc(&d, true);
        assert!(matches!(kept.body().para(0).unwrap().runs.iter().find_map(|r| r.a.inl.clone()), Some(Inline::Field(Field::Placeholder { .. }))));
        let gone = prepare_doc(&d, false);
        assert!(matches!(gone.body().para(0).unwrap().runs.iter().find_map(|r| r.a.inl.clone()), Some(Inline::Field(Field::Hidden { hidden: true, .. }))));
    }
}
