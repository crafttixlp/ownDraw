//! Auswahl-Erweiterungen: Ergänzen-Modus und Blockauswahl (mehrere Bereiche gleichzeitig), Satz löschen,
//! Unicode-Umschalten (Alt+X) und Text per Ziehen verschieben oder kopieren.

use super::ops::Edit;
use super::Writer;
use owndraw_core::ownwrite::edit;
use owndraw_core::ownwrite::layout::Layout;
use owndraw_core::ownwrite::{nav, track, Pos, OBJ};

/// Höchstzahl der Zeilenbereiche einer Blockauswahl.
const MAX_BLOCK: usize = 2000;

/// Aufgezogenes Rechteck einer Blockauswahl (Seitenkoordinaten in Punkt).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub page: usize,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// Zusätzlicher Auswahlzustand neben Schreibmarke und Anker.
#[derive(Clone, Debug, Default)]
pub struct Zusatz {
    /// Weitere ausgewählte Bereiche (Ergänzen-Modus, Blockauswahl).
    pub extra: Vec<(Pos, Pos)>,
    /// Rechteck der Blockauswahl.
    pub block: Option<Block>,
    /// Ziel beim Ziehen von Text (Einfügemarke).
    pub drop: Option<Pos>,
    /// Name des laufenden Befehls (Beschreibung des Rückgängig-Schritts).
    pub label: String,
    /// Zuletzt gewählte Einstellungen für Export und Druck.
    pub xo: super::files::ExportOpts,
    /// Kennwörter, Schreibschutz und Speicherziel dieser Sitzung.
    pub sec: super::files::Sicherheit,
    /// Digitale Signaturen des Dokuments (Prüfergebnis, Zustand).
    pub sig: super::signatur::SigState,
}

/// Verschiebt eine Zielposition, nachdem `a..b` gelöscht wurde (gleiche Story, Absätze verschmelzen).
pub fn shift_after_delete(a: Pos, b: Pos, t: Pos) -> Pos {
    if t.s != a.s || t <= a {
        return t;
    }
    if t.b == b.b {
        Pos::new(t.s, a.b, a.o + t.o.saturating_sub(b.o))
    } else {
        Pos::new(t.s, t.b.saturating_sub(b.b - a.b), t.o)
    }
}

/// Vereinigt sich überlappende oder berührende Bereiche; Ergebnis ist sortiert.
fn merge(mut v: Vec<(Pos, Pos)>) -> Vec<(Pos, Pos)> {
    v.retain(|(a, b)| a != b);
    v.sort();
    let mut out: Vec<(Pos, Pos)> = Vec::new();
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if l.1.s == a.s && a <= l.1 => {
                if b > l.1 {
                    l.1 = b;
                }
            }
            _ => out.push((a, b)),
        }
    }
    out
}

impl Writer {
    /// Ungültig gewordene Zusatzbereiche entfernen (nach jeder Änderung).
    pub(crate) fn multi_fix(&mut self) {
        if self.zu.extra.is_empty() {
            return;
        }
        let ex = std::mem::take(&mut self.zu.extra);
        let mut out = Vec::new();
        for (a, b) in ex {
            if a.s != b.s || !self.d.stories.contains_key(&a.s) {
                continue;
            }
            let (a, b) = (nav::fix_pos(&self.d, self.d.clamp(a)), nav::fix_pos(&self.d, self.d.clamp(b)));
            if a < b {
                out.push((a, b));
            }
        }
        self.zu.extra = out;
        if self.zu.extra.is_empty() {
            self.zu.block = None;
        }
    }

    /// Alle ausgewählten Bereiche (Zusatzbereiche und aktuelle Auswahl), sortiert und ohne Überlappung.
    pub fn multi_ranges(&self) -> Vec<(Pos, Pos)> {
        let mut v = self.zu.extra.clone();
        let (a, b) = self.sel();
        if a != b && a.s == b.s {
            v.push((a, b));
        }
        merge(v)
    }

    /// Löscht alle ausgewählten Bereiche (ohne Verlauf); `true`, wenn etwas gelöscht wurde.
    pub(crate) fn delete_multi(&mut self) -> bool {
        let rs = self.multi_ranges();
        self.zu.block = None;
        if rs.is_empty() {
            self.zu.extra.clear();
            return false;
        }
        let rev = self.rev_id();
        for (a, b) in rs.iter().rev() {
            if rev != 0 {
                track::delete(&mut self.d, *a, *b, rev);
            } else {
                edit::delete(&mut self.d, *a, *b);
            }
        }
        let first = rs[0].0;
        self.place(first);
        true
    }

    /// Blockauswahl: je Zeile im Rechteck ein Bereich zwischen den x-Positionen.
    pub fn set_block(&mut self, b: Block) {
        let (xa, xb) = (b.x0.min(b.x1), b.x0.max(b.x1));
        let (ya, yb) = (b.y0.min(b.y1), b.y0.max(b.y1));
        let mut rs: Vec<(Pos, Pos)> = Vec::new();
        {
            let lay = self.layout();
            if let Some(p) = lay.pages.get(b.page) {
                for l in p.lines() {
                    if l.y + l.h < ya || l.y > yb {
                        continue;
                    }
                    let (s, e) = (Layout::pos_in_line(l, xa), Layout::pos_in_line(l, xb));
                    if s != e {
                        rs.push((s, e));
                    }
                    if rs.len() >= MAX_BLOCK {
                        break;
                    }
                }
            }
        }
        self.zu.block = Some(b);
        self.frame = None;
        self.cells = None;
        match rs.first().copied() {
            Some((s, e)) => {
                self.anchor = s;
                self.cur = e;
                self.origin = s;
                self.zu.extra = rs;
            }
            None => self.zu.extra.clear(),
        }
    }

    /// Auswahl und Zusatzbereiche aufheben.
    pub fn clear_multi(&mut self) {
        self.zu.extra.clear();
        self.zu.block = None;
    }

    /// Ergänzen-Modus: die aktuelle Auswahl bleibt erhalten, eine neue beginnt an `p`.
    pub fn add_range_start(&mut self) {
        let (a, b) = self.sel();
        if a != b && a.s == b.s {
            self.zu.extra.push((a, b));
        }
    }

    /// Strg+Umschalt+Entf (`forward`) bzw. Strg+Umschalt+Rücktaste: bis zum Satzende bzw. Satzanfang löschen.
    pub fn delete_sentence(&mut self, forward: bool, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Delete, now);
        if self.has_sel() {
            self.delete_sel();
            self.changed(now);
            return;
        }
        let cur = self.cur;
        let len = self.d.para(cur).map(|p| p.len()).unwrap_or(0);
        let (a, b) = if forward {
            let (_, e) = nav::sentence_at(&self.d, cur);
            if e <= cur && cur.o < len {
                (cur, nav::sentence_at(&self.d, Pos::new(cur.s, cur.b, cur.o + 1)).1)
            } else {
                (cur, e)
            }
        } else {
            let (s, _) = nav::sentence_at(&self.d, cur);
            if s >= cur && cur.o > 0 {
                (nav::sentence_at(&self.d, Pos::new(cur.s, cur.b, cur.o - 1)).0, cur)
            } else {
                (s, cur)
            }
        };
        if a < b {
            let rev = self.rev_id();
            let p = if rev != 0 { track::delete(&mut self.d, a, b, rev) } else { edit::delete(&mut self.d, a, b) };
            self.place(if rev != 0 && !forward { a } else { p });
        } else if forward {
            if !self.d.set.track {
                let p = edit::delete_forward(&mut self.d, cur);
                self.place(p);
            }
        } else {
            let p = edit::backspace(&mut self.d, cur);
            self.place(p);
        }
        self.changed(now);
    }

    /// Alt+X: Unicode-Hexzahl vor der Schreibmarke in das Zeichen umwandeln, sonst das Zeichen davor in seine Hexzahl.
    pub fn unicode_toggle(&mut self, now: f64) {
        if self.read_only() {
            return;
        }
        let Some(p) = self.d.para(self.cur) else { return };
        let t: Vec<char> = p.text().chars().collect();
        let o = self.cur.o.min(t.len());
        let mut run = 0;
        while run < 6 && run < o && t[o - 1 - run].is_ascii_hexdigit() {
            run += 1;
        }
        let mut found: Option<(usize, char)> = None;
        for n in (1..=run).rev() {
            let s: String = t[o - n..o].iter().collect();
            if let Some(c) = u32::from_str_radix(&s, 16).ok().and_then(char::from_u32).filter(|c| !c.is_control() && *c != OBJ) {
                found = Some((n, c));
                break;
            }
        }
        let (n, text) = match found {
            Some((n, c)) => {
                // „U+“ davor mit ersetzen
                let pre = if o >= n + 2 && t[o - n - 2].eq_ignore_ascii_case(&'u') && t[o - n - 1] == '+' { 2 } else { 0 };
                (n + pre, c.to_string())
            }
            None => {
                let Some(c) = o.checked_sub(1).map(|i| t[i]).filter(|c| *c != OBJ) else { return };
                (1, format!("{:04X}", c as u32))
            }
        };
        self.begin(Edit::Other, now);
        let a = self.type_attr();
        let from = Pos::new(self.cur.s, self.cur.b, o - n);
        let to = Pos::new(self.cur.s, self.cur.b, o);
        let rev = self.rev_id();
        let q = if rev != 0 { track::delete(&mut self.d, from, to, rev) } else { edit::delete(&mut self.d, from, to) };
        let q = if rev != 0 { to.max(q) } else { q };
        let e = if rev != 0 { track::insert(&mut self.d, q, &text, &a, rev) } else { edit::insert_text(&mut self.d, q, &text, &a) };
        self.place(e);
        self.pend = None;
        self.changed(now);
    }

    /// Ausgewählten Text an `t` verschieben (oder mit `copy` kopieren); danach ist der eingefügte Text ausgewählt.
    pub fn move_text(&mut self, t: Pos, copy: bool, now: f64) -> bool {
        if self.read_only() || !self.has_text_sel() {
            return false;
        }
        let (a, b) = self.sel();
        let t = nav::fix_pos(&self.d, self.d.clamp(t));
        if a.s == t.s && t >= a && t <= b {
            return false;
        }
        self.begin(Edit::Other, now);
        let frag = edit::copy(&self.d, a, b);
        let text = edit::text_of(&self.d, a, b);
        let attr = self.type_attr();
        let rev = self.rev_id();
        let mut at = t;
        if !copy {
            if rev != 0 {
                track::delete(&mut self.d, a, b, rev);
            } else {
                edit::delete(&mut self.d, a, b);
                at = shift_after_delete(a, b, t);
            }
        }
        let end = if rev != 0 { track::insert(&mut self.d, at, &text, &attr, rev) } else { edit::insert_fragment(&mut self.d, at, &frag) };
        self.place(end);
        self.anchor = at;
        self.origin = at;
        self.changed(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::BODY;

    fn schreiber(text: &str) -> Writer {
        let mut w = Writer::open(super::super::demo::sample(false), None);
        w.place(nav::story_start(&w.d, BODY));
        w.type_text(text, 0.0);
        w
    }

    fn absatz(w: &Writer) -> String {
        w.d.para(Pos::new(BODY, 0, 0)).map(|p| p.text()).unwrap_or_default()
    }

    #[test]
    fn verschieben_nach_loeschen_passt_ziel_an() {
        let a = Pos::new(0, 1, 2);
        let b = Pos::new(0, 1, 5);
        assert_eq!(shift_after_delete(a, b, Pos::new(0, 1, 9)), Pos::new(0, 1, 6));
        assert_eq!(shift_after_delete(a, b, Pos::new(0, 3, 4)), Pos::new(0, 3, 4));
        assert_eq!(shift_after_delete(a, Pos::new(0, 2, 1), Pos::new(0, 4, 4)), Pos::new(0, 3, 4));
        assert_eq!(shift_after_delete(a, b, Pos::new(0, 0, 4)), Pos::new(0, 0, 4));
    }

    #[test]
    fn mehrere_bereiche_werden_vereinigt() {
        let p = |o| Pos::new(0, 0, o);
        let m = merge(vec![(p(5), p(8)), (p(1), p(3)), (p(2), p(4)), (p(8), p(9)), (p(6), p(6))]);
        assert_eq!(m, vec![(p(1), p(4)), (p(5), p(9))]);
    }

    #[test]
    fn ergaenzen_loescht_alle_bereiche() {
        let mut w = schreiber("Eins Zwei Drei ");
        w.zu.extra.push((Pos::new(BODY, 0, 0), Pos::new(BODY, 0, 5)));
        w.anchor = Pos::new(BODY, 0, 10);
        w.cur = Pos::new(BODY, 0, 14);
        assert_eq!(w.ranges().len(), 2);
        assert!(w.delete_sel());
        assert!(absatz(&w).starts_with("Zwei "), "{}", absatz(&w));
        assert!(w.zu.extra.is_empty());
    }

    #[test]
    fn satz_bis_zum_ende_und_anfang_loeschen() {
        let mut w = schreiber("Eins. Zwei. Drei. ");
        w.place(Pos::new(BODY, 0, 8));
        w.delete_sentence(true, 1.0);
        assert!(absatz(&w).starts_with("Eins. Zw"), "{}", absatz(&w));
        assert!(!absatz(&w).starts_with("Eins. Zwei"));
        let mut w = schreiber("Eins. Zwei. Drei. ");
        w.place(Pos::new(BODY, 0, 9));
        w.delete_sentence(false, 1.0);
        assert!(absatz(&w).starts_with("Eins. i. Drei"), "{}", absatz(&w));
    }

    #[test]
    fn unicode_umschalten_in_beide_richtungen() {
        let mut w = schreiber("x 20AC");
        w.unicode_toggle(1.0);
        assert!(absatz(&w).starts_with("x €"), "{}", absatz(&w));
        w.unicode_toggle(2.0);
        assert!(absatz(&w).starts_with("x 20AC"), "{}", absatz(&w));
        let mut w = schreiber("ä");
        w.unicode_toggle(1.0);
        assert!(absatz(&w).starts_with("00E4"));
        w.unicode_toggle(2.0);
        assert!(absatz(&w).starts_with("ä"));
        let mut w = schreiber("U+2603");
        w.unicode_toggle(1.0);
        assert!(absatz(&w).starts_with('☃'), "{}", absatz(&w));
    }

    #[test]
    fn text_ziehen_verschiebt_und_kopiert() {
        let mut w = schreiber("Eins Zwei Drei ");
        w.anchor = Pos::new(BODY, 0, 0);
        w.cur = Pos::new(BODY, 0, 5);
        assert!(w.move_text(Pos::new(BODY, 0, 15), false, 1.0));
        assert!(absatz(&w).starts_with("Zwei Drei Eins "), "{}", absatz(&w));
        assert_eq!(edit::text_of(&w.d, w.sel().0, w.sel().1), "Eins ");
        // Kopieren lässt das Original stehen
        let mut w = schreiber("Eins Zwei ");
        w.anchor = Pos::new(BODY, 0, 0);
        w.cur = Pos::new(BODY, 0, 5);
        assert!(w.move_text(Pos::new(BODY, 0, 10), true, 1.0));
        assert!(absatz(&w).starts_with("Eins Zwei Eins "), "{}", absatz(&w));
        // Ziel innerhalb der Auswahl: nichts
        w.anchor = Pos::new(BODY, 0, 0);
        w.cur = Pos::new(BODY, 0, 5);
        assert!(!w.move_text(Pos::new(BODY, 0, 3), false, 2.0));
    }

    #[test]
    fn blockauswahl_hat_je_zeile_einen_bereich() {
        let mut w = schreiber("Eins Zwei Drei ");
        let (x0, x1, y0, y1) = {
            let lay = w.layout();
            let l = lay.pages[0].lines().find(|l| l.root == 0 && l.xs.len() > 3).expect("Zeile");
            (l.xs[0], l.xs[l.xs.len() - 1], l.y, l.y + l.h)
        };
        w.set_block(Block { page: 0, x0, y0, x1, y1 });
        assert!(!w.zu.extra.is_empty());
        assert!(w.zu.block.is_some());
        w.clear_multi();
        assert!(w.zu.extra.is_empty());
    }
}
