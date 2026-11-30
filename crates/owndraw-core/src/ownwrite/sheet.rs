//! Eingebettetes Tabellendokument (OLE-artiges Objekt „Tabellendokument“): Zellraster mit Werten und Formeln,
//! Zahlenformat und Spaltenbreiten. Die Formeln rechnet die Formel-Engine der Textverarbeitungs-Tabellen
//! ([`super::table`]): Das Raster wird dazu in ein verstecktes Hilfsdokument übertragen.

use super::model::{Block, Doc, Pos, BODY};
use super::numfmt::{self, NumFmt};
use super::table::{self, TableOpts};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Obergrenzen (Schutz vor riesigen Eingaben).
pub const MAX_ROWS: usize = 200;
pub const MAX_COLS: usize = 52;

/// Eine Zelle: Eingabe (Text, Zahl oder Formel mit `=`), Zahlenformat, Fett, Hintergrund.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetCell {
    pub v: String,
    #[serde(skip_serializing_if = "is_std")]
    pub fmt: NumFmt,
    #[serde(skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub bg: u32,
}

fn is_std(f: &NumFmt) -> bool {
    f.is_standard()
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// Das Tabellendokument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub cells: Vec<Vec<SheetCell>>,
    /// Spaltenbreiten in pt (fehlende = Standardbreite).
    pub col_w: Vec<f32>,
    /// Zeilenhöhe in pt.
    pub row_h: f32,
    /// Spalten- (A, B, …) und Zeilenköpfe (1, 2, …) zeichnen.
    pub headers: bool,
    /// Gitternetz zeichnen.
    pub grid: bool,
    /// Erste Zeile als Überschrift (fett, getönt).
    pub head_row: bool,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet::new(5, 4)
    }
}

/// Berechnete Anzeige.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Anzeigetext je Zelle.
    pub text: Vec<Vec<String>>,
    /// Zahl/Datum (rechtsbündig)?
    pub right: Vec<Vec<bool>>,
    /// Negative Zahl in Rot?
    pub red: Vec<Vec<bool>>,
    /// Formelfehler?
    pub err: Vec<Vec<bool>>,
}

/// Spaltenname: 0 → „A“, 26 → „AA“.
pub fn col_name(c: usize) -> String {
    let mut c = c + 1;
    let mut s = Vec::new();
    while c > 0 {
        s.push(b'A' + ((c - 1) % 26) as u8);
        c = (c - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// Bezeichnung „B3“ → (Zeile 2, Spalte 1).
pub fn parse_ref(s: &str) -> Option<(usize, usize)> {
    let s = s.trim();
    let letters: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let digits = &s[letters.len()..];
    if letters.is_empty() || letters.len() > 2 || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut c = 0usize;
    for ch in letters.chars() {
        c = c * 26 + (ch.to_ascii_uppercase() as u8 - b'A') as usize + 1;
    }
    let r: usize = digits.parse().ok()?;
    if r == 0 || c == 0 {
        return None;
    }
    Some((r - 1, c - 1))
}

impl Sheet {
    /// Leeres Raster.
    pub fn new(rows: usize, cols: usize) -> Sheet {
        let (rows, cols) = (rows.clamp(1, MAX_ROWS), cols.clamp(1, MAX_COLS));
        Sheet { cells: vec![vec![SheetCell::default(); cols]; rows], col_w: Vec::new(), row_h: 18.0, headers: true, grid: true, head_row: false }
    }

    /// Beispielinhalt für ein neu eingefügtes Objekt.
    pub fn sample() -> Sheet {
        let mut s = Sheet::new(5, 4);
        for (c, t) in ["Posten", "Menge", "Preis", "Summe"].iter().enumerate() {
            s.cells[0][c].v = (*t).into();
            s.cells[0][c].bold = true;
        }
        for (r, (n, m, p)) in [("Papier", "10", "2,5"), ("Stifte", "4", "1,2"), ("Mappen", "6", "0,8")].iter().enumerate() {
            let r = r + 1;
            s.cells[r][0].v = (*n).into();
            s.cells[r][1].v = (*m).into();
            s.cells[r][2].v = (*p).into();
            s.cells[r][3].v = format!("=B{0}*C{0}", r + 1);
            s.cells[r][3].fmt = NumFmt::build(numfmt::NumCat::Zahl, 2, false, false, "€");
        }
        s.cells[4][0].v = "Gesamt".into();
        s.cells[4][0].bold = true;
        s.cells[4][3].v = "=SUMME(D2:D4)".into();
        s.cells[4][3].bold = true;
        s.cells[4][3].fmt = NumFmt::build(numfmt::NumCat::Zahl, 2, false, false, "€");
        s.head_row = true;
        s
    }

    pub fn nrows(&self) -> usize {
        self.cells.len()
    }
    pub fn ncols(&self) -> usize {
        self.cells.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// Stellt sicher, dass das Raster rechteckig, nicht leer und innerhalb der Grenzen ist.
    pub fn normalize(&mut self) {
        self.cells.truncate(MAX_ROWS);
        if self.cells.is_empty() {
            self.cells.push(Vec::new());
        }
        let nc = self.ncols().clamp(1, MAX_COLS);
        for r in &mut self.cells {
            r.resize(nc, SheetCell::default());
        }
        self.col_w.truncate(nc);
        if !self.row_h.is_finite() || self.row_h < 6.0 {
            self.row_h = 18.0;
        }
        self.row_h = self.row_h.min(400.0);
        for w in &mut self.col_w {
            *w = if w.is_finite() { w.clamp(8.0, 800.0) } else { 60.0 };
        }
    }

    pub fn get(&self, r: usize, c: usize) -> Option<&SheetCell> {
        self.cells.get(r).and_then(|x| x.get(c))
    }

    /// Eingabe setzen (wächst bei Bedarf).
    pub fn set(&mut self, r: usize, c: usize, input: &str) {
        if r >= MAX_ROWS || c >= MAX_COLS {
            return;
        }
        while self.cells.len() <= r {
            self.cells.push(Vec::new());
        }
        self.normalize();
        let nc = (c + 1).max(self.ncols());
        for row in &mut self.cells {
            row.resize(nc, SheetCell::default());
        }
        self.cells[r][c].v = input.to_string();
    }

    pub fn col_width(&self, c: usize) -> f32 {
        self.col_w.get(c).copied().filter(|w| *w >= 8.0).unwrap_or(64.0)
    }

    /// Natürliche Größe des Rahmens in pt (Breite, Höhe): Spaltenbreiten und Zeilenhöhen samt Köpfen.
    pub fn natural_size(&self) -> (f32, f32) {
        let rh = if self.row_h.is_finite() { self.row_h.clamp(6.0, 400.0) } else { 18.0 };
        let hdr = self.headers;
        let w: f32 = (0..self.ncols()).map(|i| self.col_width(i)).sum::<f32>() + if hdr { 22.0 } else { 0.0 };
        (w.max(20.0), rh * (self.nrows() + usize::from(hdr)) as f32)
    }

    pub fn set_col_width(&mut self, c: usize, w: f32) {
        let nc = self.ncols();
        if c >= nc || !w.is_finite() {
            return;
        }
        while self.col_w.len() < nc {
            self.col_w.push(0.0);
        }
        for i in 0..nc {
            if self.col_w[i] < 8.0 {
                self.col_w[i] = 64.0;
            }
        }
        self.col_w[c] = w.clamp(8.0, 800.0);
    }

    /// Fügt vor (`after` = false) oder hinter Zeile `r` eine leere Zeile ein.
    pub fn insert_row(&mut self, r: usize, after: bool) {
        if self.nrows() >= MAX_ROWS {
            return;
        }
        let nc = self.ncols();
        let at = (if after { r + 1 } else { r }).min(self.cells.len());
        self.cells.insert(at, vec![SheetCell::default(); nc]);
        self.shift_refs(Some(at), None, 1);
    }

    pub fn insert_col(&mut self, c: usize, after: bool) {
        if self.ncols() >= MAX_COLS {
            return;
        }
        let at = (if after { c + 1 } else { c }).min(self.ncols());
        for r in &mut self.cells {
            r.insert(at.min(r.len()), SheetCell::default());
        }
        if self.col_w.len() >= at {
            self.col_w.insert(at, 64.0);
        }
        self.shift_refs(None, Some(at), 1);
    }

    pub fn delete_row(&mut self, r: usize) {
        if self.nrows() <= 1 || r >= self.nrows() {
            return;
        }
        self.cells.remove(r);
        self.shift_refs(Some(r), None, -1);
    }

    pub fn delete_col(&mut self, c: usize) {
        if self.ncols() <= 1 || c >= self.ncols() {
            return;
        }
        for r in &mut self.cells {
            if c < r.len() {
                r.remove(c);
            }
        }
        if c < self.col_w.len() {
            self.col_w.remove(c);
        }
        self.shift_refs(None, Some(c), -1);
    }

    /// Passt Bezüge in Formeln an, wenn Zeilen/Spalten eingefügt (+1) oder gelöscht (−1) wurden. Bezüge auf gelöschte
    /// Zeilen/Spalten werden zu `#BEZUG`.
    fn shift_refs(&mut self, row: Option<usize>, col: Option<usize>, d: i32) {
        for r in &mut self.cells {
            for cell in r {
                if cell.v.starts_with('=') {
                    cell.v = shift_formula(&cell.v, row, col, d);
                }
            }
        }
    }

    /// Anzeige aller Zellen (mit Zwischenspeicher).
    pub fn shown(&self) -> Rc<Shown> {
        thread_local! {
            static CACHE: RefCell<HashMap<String, Rc<Shown>>> = RefCell::new(HashMap::new());
        }
        let key = serde_json::to_string(&self.cells).unwrap_or_default();
        if let Some(s) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
            return s;
        }
        let s = Rc::new(self.compute());
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 64 {
                c.clear();
            }
            c.insert(key, s.clone());
        });
        s
    }

    /// Rechnet das Raster durch.
    pub fn compute(&self) -> Shown {
        let (nr, nc) = (self.nrows().clamp(1, MAX_ROWS), self.ncols().clamp(1, MAX_COLS));
        let mut out = Shown { text: vec![vec![String::new(); nc]; nr], right: vec![vec![false; nc]; nr], red: vec![vec![false; nc]; nr], err: vec![vec![false; nc]; nr] };
        let mut d = Doc::new();
        table::insert_table(&mut d, Pos::new(BODY, 0, 0), nr, nc, &TableOpts { header: false, style: String::new(), width: 100.0 * nc as f32, borders: false });
        let Some(b) = d.body().blocks.iter().position(Block::is_table) else { return out };
        // Zellen füllen
        let mut stories = vec![vec![0u32; nc]; nr];
        for (r, row) in stories.iter_mut().enumerate() {
            for (c, st) in row.iter_mut().enumerate() {
                *st = d.table(BODY, b).and_then(|t| t.cell(r, c)).map(|x| x.story).unwrap_or(0);
            }
        }
        for r in 0..nr {
            for c in 0..nc {
                let Some(sc) = self.get(r, c) else { continue };
                let story = stories[r][c];
                let v = sc.v.trim();
                if v.is_empty() {
                    continue;
                }
                if v.starts_with('=') {
                    if let Some(x) = d.table_mut(BODY, b).and_then(|t| t.cell_mut(r, c)) {
                        x.p.formula = v.to_string();
                        x.p.numfmt = sc.fmt.clone();
                    }
                    out.right[r][c] = true;
                    continue;
                }
                let rec = if sc.fmt.is_standard() { numfmt::recognize(v).map(|x| (x.v, x.fmt)) } else { numfmt::parse_for(v, &sc.fmt).map(|x| (x, sc.fmt.clone())) };
                match rec {
                    Some((val, fmt)) => {
                        let shown = numfmt::show(val, &fmt);
                        if let Some(x) = d.table_mut(BODY, b).and_then(|t| t.cell_mut(r, c)) {
                            x.p.val = Some(val);
                            x.p.numfmt = fmt.clone();
                        }
                        table::set_cell_text(&mut d, story, &shown.text, false);
                        out.text[r][c] = shown.text;
                        out.right[r][c] = fmt.right_aligned();
                        out.red[r][c] = shown.red;
                    }
                    None => {
                        table::set_cell_text(&mut d, story, v, false);
                        out.text[r][c] = v.to_string();
                    }
                }
            }
        }
        table::recalc_all(&mut d);
        for r in 0..nr {
            for c in 0..nc {
                if self.get(r, c).is_some_and(|x| x.v.trim().starts_with('=')) {
                    let t = d.story(stories[r][c]).plain();
                    out.err[r][c] = t.starts_with("#FEHLER");
                    out.red[r][c] = out.red[r][c] || out.err[r][c];
                    out.text[r][c] = t;
                }
            }
        }
        out
    }

    /// Als Text: Zeilen mit Zeilenumbruch, Zellen durch Tabulator (angezeigte Werte).
    pub fn to_tsv(&self) -> String {
        let s = self.shown();
        s.text.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n")
    }

    /// Aus Text mit Tabulatoren (oder `;`) übernehmen.
    pub fn from_tsv(text: &str) -> Sheet {
        let rows: Vec<&str> = text.lines().take(MAX_ROWS).collect();
        let sep = if rows.iter().any(|l| l.contains('\t')) { '\t' } else if rows.iter().any(|l| l.contains(';')) { ';' } else { '\t' };
        let mut s = Sheet::new(rows.len().max(1), 1);
        s.cells.clear();
        for l in &rows {
            s.cells.push(l.split(sep).take(MAX_COLS).map(|v| SheetCell { v: v.trim().to_string(), ..Default::default() }).collect());
        }
        s.normalize();
        s
    }
}

/// Verschiebt Zeilen-/Spaltenbezüge einer Formel.
fn shift_formula(f: &str, row: Option<usize>, col: Option<usize>, d: i32) -> String {
    let ch: Vec<char> = f.chars().collect();
    let mut out = String::with_capacity(f.len() + 8);
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c.is_ascii_alphabetic() && (i == 0 || !(ch[i - 1].is_alphanumeric() || ch[i - 1] == '_')) {
            let st = i;
            while i < ch.len() && ch[i].is_ascii_alphabetic() {
                i += 1;
            }
            let ds = i;
            while i < ch.len() && ch[i].is_ascii_digit() {
                i += 1;
            }
            let w: String = ch[st..i].iter().collect();
            let call = ch.get(i) == Some(&'(');
            match (parse_ref(&w), call, i > ds) {
                (Some((r, cc)), false, true) if !ch.get(i).is_some_and(|x| x.is_alphanumeric() || *x == '_') => {
                    let (mut nr, mut nc) = (Some(r), Some(cc));
                    if let Some(at) = row {
                        nr = if d > 0 { Some(if r >= at { r + 1 } else { r }) } else if r == at { None } else { Some(if r > at { r - 1 } else { r }) };
                    }
                    if let Some(at) = col {
                        nc = if d > 0 { Some(if cc >= at { cc + 1 } else { cc }) } else if cc == at { None } else { Some(if cc > at { cc - 1 } else { cc }) };
                    }
                    match (nr, nc) {
                        (Some(r), Some(c)) => out.push_str(&format!("{}{}", col_name(c), r + 1)),
                        _ => out.push_str("#BEZUG"),
                    }
                }
                _ => out.push_str(&w),
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn natuerliche_groesse_folgt_dem_raster() {
        let mut s = Sheet::new(3, 2);
        let (w0, h0) = s.natural_size();
        assert_eq!(w0, 22.0 + 128.0);
        assert_eq!(h0, 18.0 * 4.0);
        s.headers = false;
        s.insert_row(0, false);
        let (w1, h1) = s.natural_size();
        assert_eq!(w1, 128.0);
        assert_eq!(h1, 18.0 * 4.0);
    }

    use super::*;

    #[test]
    fn spaltennamen_und_bezuege() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(parse_ref("B3"), Some((2, 1)));
        assert_eq!(parse_ref("3B"), None);
        assert_eq!(parse_ref("A0"), None);
    }

    #[test]
    fn formeln_werden_berechnet() {
        let s = Sheet::sample();
        let sh = s.compute();
        assert!(sh.text[1][3].starts_with("25,00"), "{}", sh.text[1][3]);
        // 25 + 4,8 + 4,8 = 34,6
        assert!(sh.text[4][3].starts_with("34,6"), "{}", sh.text[4][3]);
        assert!(sh.right[1][1]);
        assert!(!sh.err[4][3]);
    }

    #[test]
    fn formelfehler_und_zahlformat() {
        let mut s = Sheet::new(2, 2);
        s.set(0, 0, "1234,5");
        s.set(0, 1, "=A1*2");
        s.set(1, 0, "=unsinn(");
        let sh = s.compute();
        assert_eq!(sh.text[0][1], "2469");
        assert!(sh.err[1][0]);
        s.cells[0][0].fmt = NumFmt::build(numfmt::NumCat::Zahl, 2, true, false, "€");
        assert_eq!(s.compute().text[0][0], "1.234,50");
    }

    #[test]
    fn zeilen_und_spalten_einfuegen_loeschen() {
        let mut s = Sheet::new(3, 3);
        s.set(0, 0, "5");
        s.set(2, 2, "=A1+1");
        s.insert_row(0, false);
        assert_eq!(s.cells[3][2].v, "=A2+1");
        s.insert_col(0, false);
        assert_eq!(s.cells[3][3].v, "=B2+1");
        s.delete_row(1);
        assert!(s.cells[2][3].v.contains("#BEZUG"));
        s.delete_col(0);
        assert_eq!(s.ncols(), 3);
        for _ in 0..10 {
            s.delete_row(0);
            s.delete_col(0);
        }
        assert!(s.nrows() >= 1 && s.ncols() >= 1);
    }

    #[test]
    fn text_hin_und_zurueck() {
        let s = Sheet::from_tsv("a\tb\n1\t2\n");
        assert_eq!((s.nrows(), s.ncols()), (2, 2));
        assert_eq!(s.to_tsv(), "a\tb\n1\t2");
        let leer = Sheet::from_tsv("");
        assert!(leer.nrows() >= 1);
    }

    #[test]
    fn grosse_eingaben_werden_begrenzt() {
        let mut s = Sheet::new(1, 1);
        s.set(10_000, 10_000, "x");
        assert_eq!(s.nrows(), 1);
        s.set(MAX_ROWS - 1, MAX_COLS - 1, "x");
        assert_eq!((s.nrows(), s.ncols()), (MAX_ROWS, MAX_COLS));
        let _ = s.compute();
    }
}
