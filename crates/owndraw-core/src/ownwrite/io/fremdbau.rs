//! Gemeinsamer Aufbau für die Leser älterer Binärformate (WordPerfect, Works): Die Leser melden Text, Zeichen- und
//! Absatzformat, Absatz- und Seitenumbrüche, Tabellenzellen und -zeilen, Kopf-/Fußzeilen, Fuß-/Endnoten und das
//! Seitenformat; daraus entsteht HTML, das [`super::html::import`] in das Modell übernimmt (Tabulatoren über
//! `tab-stops`, Seitenformat über `@page`, Kopf-/Fußzeilen über `owndraw-header`/`owndraw-footer`).

use crate::ownwrite::TabKind;

fn pt(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Zeichenformat.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Zf {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub dunder: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
    pub small_caps: bool,
    pub caps: bool,
    pub outline: bool,
    pub shadow: bool,
    pub hidden: bool,
    pub font: Option<String>,
    /// Schriftgröße in pt
    pub size: Option<f32>,
    /// Größenfaktor (WordPerfect: „sehr groß“, „klein“ …)
    pub rel: Option<f32>,
    pub color: Option<u32>,
}

impl Zf {
    fn tags(&self) -> (String, String) {
        let mut css = String::new();
        if let Some(f) = &self.font {
            let f: String = f.chars().filter(|c| !matches!(c, '\'' | '"' | ';' | '<' | '>' | '&' | '{' | '}')).collect();
            if !f.trim().is_empty() {
                css.push_str(&format!("font-family:'{}';", f.trim()));
            }
        }
        let size = match (self.size, self.rel) {
            (s, Some(r)) => Some(s.unwrap_or(12.0) * r),
            (s, None) => s,
        };
        if let Some(s) = size.filter(|s| s.is_finite() && *s >= 1.0 && *s <= 1638.0) {
            css.push_str(&format!("font-size:{}pt;", pt(s)));
        }
        if let Some(c) = self.color {
            css.push_str(&format!("color:#{:06x};", c & 0xFF_FFFF));
        }
        if self.small_caps {
            css.push_str("font-variant:small-caps;");
        }
        if self.caps {
            css.push_str("text-transform:uppercase;");
        }
        if self.dunder {
            css.push_str("text-decoration:underline;text-decoration-style:double;");
        }
        let mut o = String::new();
        let mut c = String::new();
        if !css.is_empty() {
            o.push_str(&format!("<span style=\"{css}\">"));
            c.push_str("</span>");
        }
        for (on, t) in [(self.bold, "b"), (self.italic, "i"), (self.under && !self.dunder, "u"), (self.strike, "s"), (self.sup, "sup"), (self.sub && !self.sup, "sub")] {
            if on {
                o.push_str(&format!("<{t}>"));
                c.insert_str(0, &format!("</{t}>"));
            }
        }
        (o, c)
    }
}

/// Ausrichtung eines Absatzes.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Ausr {
    #[default]
    Links,
    Mitte,
    Rechts,
    Block,
}

/// Absatzformat (Längen in pt).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Af {
    pub align: Ausr,
    pub ml: f32,
    pub mr: f32,
    /// Erstzeileneinzug (negativ = hängend)
    pub ti: f32,
    pub sb: f32,
    pub sa: f32,
    /// Zeilenabstand als Faktor (1 = einfach)
    pub lh: Option<f32>,
    /// Tabulatoren: Position ab linkem Seitenrand des Textbereichs (pt), Art, Füllzeichen
    pub tabs: Vec<(f32, TabKind, Option<char>)>,
}

impl Af {
    fn css(&self) -> String {
        let mut s = String::new();
        match self.align {
            Ausr::Links => {}
            Ausr::Mitte => s.push_str("text-align:center;"),
            Ausr::Rechts => s.push_str("text-align:right;"),
            Ausr::Block => s.push_str("text-align:justify;"),
        }
        let ok = |v: f32| v.is_finite() && v.abs() > 0.01 && v.abs() < 2000.0;
        if ok(self.ml) {
            s.push_str(&format!("margin-left:{}pt;", pt(self.ml)));
        }
        if ok(self.mr) {
            s.push_str(&format!("margin-right:{}pt;", pt(self.mr)));
        }
        if ok(self.ti) {
            s.push_str(&format!("text-indent:{}pt;", pt(self.ti)));
        }
        if ok(self.sb) && self.sb > 0.0 {
            s.push_str(&format!("margin-top:{}pt;", pt(self.sb)));
        }
        if ok(self.sa) && self.sa > 0.0 {
            s.push_str(&format!("margin-bottom:{}pt;", pt(self.sa)));
        }
        if let Some(l) = self.lh.filter(|l| l.is_finite() && *l >= 0.5 && *l <= 10.0 && (*l - 1.0).abs() > 0.01) {
            s.push_str(&format!("line-height:{};", pt(l)));
        }
        let mut tabs = String::new();
        for (p, k, f) in self.tabs.iter().take(64) {
            let p = p - self.ml.max(0.0);
            if !p.is_finite() || p <= 0.0 || p > 5000.0 {
                continue;
            }
            tabs.push_str(match k {
                TabKind::Left => "",
                TabKind::Right => "right ",
                TabKind::Center => "center ",
                TabKind::Decimal => "decimal ",
            });
            tabs.push_str(match f {
                Some('.') => "dotted ",
                Some('-') => "dashed ",
                Some(_) => "lined ",
                None => "",
            });
            tabs.push_str(&format!("{}pt ", pt(p)));
        }
        if !tabs.is_empty() {
            s.push_str(&format!("tab-stops:{};", tabs.trim_end()));
        }
        s
    }
}

/// Seitenformat (pt); `None` = Vorgabe von OwnWrite.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Seite {
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub mt: Option<f32>,
    pub mb: Option<f32>,
    pub ml: Option<f32>,
    pub mr: Option<f32>,
}

impl Seite {
    /// Wert nur übernehmen, wenn er plausibel und noch nicht gesetzt ist.
    pub fn set(slot: &mut Option<f32>, v: f32, lo: f32, hi: f32) {
        if slot.is_none() && v.is_finite() && v >= lo && v <= hi {
            *slot = Some(v);
        }
    }
    fn css(&self) -> String {
        let mut s = String::new();
        if let (Some(w), Some(h)) = (self.w, self.h) {
            s.push_str(&format!("size:{}pt {}pt;", pt(w), pt(h)));
        }
        for (k, v) in [("margin-top", self.mt), ("margin-right", self.mr), ("margin-bottom", self.mb), ("margin-left", self.ml)] {
            if let Some(v) = v {
                s.push_str(&format!("{k}:{}pt;", pt(v)));
            }
        }
        s
    }
}

#[derive(Default)]
struct Zelle {
    html: String,
    cs: u16,
    rs: u16,
}

#[derive(Default)]
struct Tabelle {
    rows: Vec<Vec<Zelle>>,
    widths: Vec<f32>,
}

/// Sammelt Text und Struktur eines Dokuments (oder Teildokuments wie Kopfzeile oder Fußnote).
#[derive(Default)]
pub struct Bau {
    /// aktuelles Zeichen- und Absatzformat
    pub zf: Zf,
    pub af: Af,
    pub seite: Seite,
    html: String,
    para: String,
    open: Zf,
    /// Absatzformat beim ersten Zeichen des laufenden Absatzes
    para_af: Option<Af>,
    page_break: bool,
    table: Option<Tabelle>,
    /// Spaltenbreiten (pt) für die nächste Tabelle
    pub next_widths: Vec<f32>,
    header: Option<String>,
    footer: Option<String>,
    notes: Vec<(bool, usize, String)>,
    n_fn: usize,
    n_en: usize,
    text_chars: usize,
    /// Wurde schon Text im Hauptteil gesehen? (Seitenformat danach gilt nicht mehr als Vorgabe)
    pub begun: bool,
}

const MAX_HTML: usize = 64 << 20;

impl Bau {
    pub fn new() -> Bau {
        Bau::default()
    }

    /// Anzahl der gelesenen sichtbaren Zeichen.
    pub fn chars(&self) -> usize {
        self.text_chars
    }

    fn sync(&mut self) {
        if self.para_af.is_none() {
            self.para_af = Some(self.af.clone());
        }
        if self.open != self.zf {
            let close = self.open.tags().1;
            self.para.push_str(&close);
            self.para.push_str(&self.zf.tags().0);
            self.open = self.zf.clone();
        }
    }

    /// Text im aktuellen Zeichenformat anhängen.
    pub fn text(&mut self, s: &str) {
        if s.is_empty() || self.zf.hidden || self.para.len() > MAX_HTML {
            return;
        }
        self.sync();
        self.begun = true;
        self.text_chars += s.chars().filter(|c| !c.is_whitespace()).count();
        for c in s.chars() {
            match c {
                '&' => self.para.push_str("&amp;"),
                '<' => self.para.push_str("&lt;"),
                '>' => self.para.push_str("&gt;"),
                c if (c as u32) < 0x20 && c != '\t' => {}
                c => self.para.push(c),
            }
        }
    }

    pub fn ch(&mut self, c: char) {
        let mut b = [0u8; 4];
        self.text(c.encode_utf8(&mut b));
    }

    /// Zeilenumbruch im Absatz.
    pub fn br(&mut self) {
        self.sync();
        self.para.push_str("<br>");
    }

    fn close_para(&mut self) -> String {
        let close = self.open.tags().1;
        self.para.push_str(&close);
        self.open = Zf::default();
        let af = self.para_af.take().unwrap_or_else(|| self.af.clone());
        let mut css = af.css();
        if self.page_break && self.table.is_none() {
            css.push_str("page-break-before:always;");
            self.page_break = false;
        }
        let st = if css.is_empty() { String::new() } else { format!(" style=\"{css}\"") };
        let h = format!("<p{st}>{}</p>\n", std::mem::take(&mut self.para));
        h
    }

    fn put(&mut self, h: String) {
        if self.html.len() > MAX_HTML {
            return;
        }
        match self.table.as_mut() {
            Some(t) => {
                if t.rows.is_empty() {
                    t.rows.push(Vec::new());
                }
                let row = t.rows.last_mut().unwrap();
                if row.is_empty() {
                    row.push(Zelle { cs: 1, rs: 1, ..Zelle::default() });
                }
                row.last_mut().unwrap().html.push_str(&h);
            }
            None => self.html.push_str(&h),
        }
    }

    /// Absatzende.
    pub fn par(&mut self) {
        let h = self.close_para();
        self.put(h);
    }

    /// Harter Seitenumbruch: Absatz beenden, der nächste beginnt auf einer neuen Seite.
    pub fn page(&mut self) {
        self.par();
        self.page_break = true;
    }

    /// Der nächste Absatz beginnt auf einer neuen Seite.
    pub fn break_before(&mut self) {
        self.page_break = true;
    }

    /// Laufenden Absatz in die Zelle schreiben (ein leerer entfällt; leere Zellen bekommen beim Ausgeben einen Absatz).
    fn flush_cell(&mut self) {
        if !self.para.is_empty() {
            let h = self.close_para();
            self.put(h);
        } else {
            self.para_af = None;
        }
        self.open = Zf::default();
    }

    /// Tabelle beginnen (Spaltenbreiten in pt, dürfen fehlen).
    pub fn table_start(&mut self) {
        if self.table.is_some() {
            return;
        }
        if !self.para.is_empty() {
            self.par();
        }
        let widths = std::mem::take(&mut self.next_widths);
        self.table = Some(Tabelle { rows: Vec::new(), widths });
    }

    pub fn in_table(&self) -> bool {
        self.table.is_some()
    }

    /// Neue Zeile mit ihrer ersten Zelle beginnen.
    pub fn row(&mut self, cs: u16, rs: u16) {
        if self.table.is_none() {
            self.table_start();
        }
        self.flush_cell();
        if let Some(t) = self.table.as_mut() {
            if t.rows.len() < 10_000 {
                t.rows.push(vec![Zelle { cs: cs.clamp(1, 64), rs: rs.clamp(1, 1000), ..Zelle::default() }]);
            }
        }
    }

    /// Neue Zelle in der laufenden Zeile beginnen.
    pub fn cell(&mut self, cs: u16, rs: u16) {
        if self.table.is_none() {
            self.table_start();
        }
        self.flush_cell();
        if let Some(t) = self.table.as_mut() {
            if t.rows.is_empty() {
                t.rows.push(Vec::new());
            }
            let r = t.rows.last_mut().unwrap();
            if r.len() < 256 {
                r.push(Zelle { cs: cs.clamp(1, 64), rs: rs.clamp(1, 1000), ..Zelle::default() });
            }
        }
    }

    /// Tabelle beenden und ausgeben.
    pub fn table_end(&mut self) {
        if self.table.is_none() {
            return;
        }
        if !self.para.is_empty() {
            self.flush_cell();
        }
        let t = self.table.take().unwrap();
        self.para.clear();
        self.para_af = None;
        let rows: Vec<&Vec<Zelle>> = t.rows.iter().filter(|r| !r.is_empty()).collect();
        if rows.is_empty() {
            return;
        }
        let mut h = String::from("<table border=\"1\" style=\"border-collapse:collapse\">\n");
        if !t.widths.is_empty() {
            h.push_str("<colgroup>");
            for w in t.widths.iter().take(64) {
                h.push_str(&format!("<col width=\"{}\">", (w / 0.75).round().clamp(1.0, 4000.0) as u32));
            }
            h.push_str("</colgroup>\n");
        }
        for r in rows {
            h.push_str("<tr>");
            for (k, c) in r.iter().enumerate() {
                let mut at = String::new();
                if c.cs > 1 {
                    at.push_str(&format!(" colspan=\"{}\"", c.cs));
                }
                if c.rs > 1 {
                    at.push_str(&format!(" rowspan=\"{}\"", c.rs));
                }
                if c.cs <= 1 {
                    if let Some(w) = t.widths.get(r.iter().take(k).map(|c| c.cs as usize).sum::<usize>()) {
                        at.push_str(&format!(" style=\"width:{}pt\"", pt(*w)));
                    }
                }
                let inner = if c.html.is_empty() { "<p></p>".to_string() } else { c.html.clone() };
                h.push_str(&format!("<td{at}>{inner}</td>"));
            }
            h.push_str("</tr>\n");
        }
        h.push_str("</table>\n");
        self.put(h);
    }

    /// Kopfzeile (`footer = false`) bzw. Fußzeile aus einem Teildokument; die erste gewinnt.
    pub fn set_hf(&mut self, footer: bool, sub: Bau) {
        let h = sub.blocks();
        if h.trim().is_empty() {
            return;
        }
        let slot = if footer { &mut self.footer } else { &mut self.header };
        if slot.is_none() {
            *slot = Some(h);
        }
    }

    /// Fuß- (`end = false`) oder Endnote an der aktuellen Stelle.
    pub fn note(&mut self, end: bool, sub: Bau) {
        let n = if end {
            self.n_en += 1;
            self.n_en
        } else {
            self.n_fn += 1;
            self.n_fn
        };
        let k = if end { "en" } else { "fn" };
        self.sync();
        self.para.push_str(&format!("<a href=\"#{k}{n}\"><sup>{n}</sup></a>"));
        self.text_chars += 1;
        let mut h = sub.blocks();
        if h.trim().is_empty() {
            h = "<p></p>".into();
        }
        self.notes.push((end, n, h));
    }

    /// Alle Blöcke als HTML (offene Absätze und Tabellen werden geschlossen).
    pub fn blocks(mut self) -> String {
        self.finish_open();
        self.html
    }

    fn finish_open(&mut self) {
        if self.table.is_some() {
            self.table_end();
        }
        if !self.para.is_empty() {
            self.par();
        }
    }

    /// Ganzes HTML-Dokument.
    pub fn html(mut self) -> String {
        self.finish_open();
        // Tabulatoren und mehrfache Leerzeichen bleiben erhalten
        let mut h = String::from("<html><head><style>p{white-space:pre-wrap}");
        let css = self.seite.css();
        if !css.is_empty() {
            h.push_str(&format!("@page{{{css}}}"));
        }
        h.push_str("</style>");
        h.push_str("</head><body>\n");
        if let Some(x) = &self.header {
            h.push_str(&format!("<header class=\"owndraw-header\">\n{x}</header>\n"));
        }
        h.push_str(&self.html);
        for end in [false, true] {
            let list: Vec<&(bool, usize, String)> = self.notes.iter().filter(|n| n.0 == end).collect();
            if list.is_empty() {
                continue;
            }
            let (cls, k) = if end { ("endnotes", "en") } else { ("footnotes", "fn") };
            h.push_str(&format!("<section class=\"{cls}\">\n<ol>\n"));
            for (_, n, inner) in list {
                h.push_str(&format!("<li id=\"{k}{n}\">{inner}</li>\n"));
            }
            h.push_str("</ol>\n</section>\n");
        }
        if let Some(x) = &self.footer {
            h.push_str(&format!("<footer class=\"owndraw-footer\">\n{x}</footer>\n"));
        }
        h.push_str("</body></html>");
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, check, para_with, run_with};
    use crate::ownwrite::model::Block;

    #[test]
    fn aufbau_formate_tabelle_noten_kopfzeile() {
        let mut b = Bau::new();
        b.seite.w = Some(612.0);
        b.seite.h = Some(792.0);
        b.seite.ml = Some(90.0);
        b.af.align = Ausr::Mitte;
        b.af.tabs = vec![(144.0, TabKind::Right, Some('.'))];
        b.text("Mitte");
        b.zf.bold = true;
        b.zf.font = Some("Arial".into());
        b.zf.size = Some(18.0);
        b.text(" fett");
        b.zf = Zf::default();
        b.page();
        b.af = Af { lh: Some(2.0), ml: 36.0, ..Af::default() };
        b.text("Doppelt");
        let mut n = Bau::new();
        n.text("Notentext");
        b.note(false, n);
        b.par();
        b.table_start();
        b.row(1, 1);
        b.text("A1");
        b.cell(1, 1);
        b.text("B1");
        b.row(2, 1);
        b.text("AB2");
        b.table_end();
        let mut k = Bau::new();
        k.text("Kopf");
        b.set_hf(false, k);
        let (d, _) = crate::ownwrite::io::html::import(&b.html());
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Mitte") && t.contains("A1") && t.contains("AB2"), "{t}");
        let p = para_with(&d, "Mitte").unwrap();
        assert_eq!(p.p.align, Some(crate::ownwrite::Align::Center));
        let tabs = p.p.tabs.clone().unwrap();
        assert_eq!((tabs[0].kind, tabs[0].fill), (TabKind::Right, Some('.')));
        assert!((tabs[0].pos - 144.0).abs() < 0.5);
        let r = run_with(&d, "fett").unwrap();
        assert_eq!(r.a.p.bold, Some(true));
        assert_eq!(r.a.p.size, Some(18.0));
        let q = para_with(&d, "Doppelt").unwrap();
        assert_eq!(q.p.break_before, Some(crate::ownwrite::Break::Page));
        assert_eq!(d.notes.len(), 1);
        let tab = d.body().blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).unwrap();
        assert_eq!(tab.rows.len(), 2);
        assert_eq!(tab.rows[1].cells[0].cs, 2);
        let ps = &d.styles.page_or_default("Standard").p;
        assert!((ps.w - 612.0).abs() < 0.5 && (ps.ml - 90.0).abs() < 0.5);
        assert!(ps.header.on && d.story(ps.header.story).plain().contains("Kopf"));
    }
}
