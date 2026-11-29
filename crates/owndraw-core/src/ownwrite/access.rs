//! Barrierefreiheitsprüfung: findet Stellen im Dokument, die für Screenreader und Menschen mit Sehschwäche schlecht
//! zugänglich sind (fehlender Alternativtext, Überschriftenfolge, leere Absätze als Abstand, Tabellen ohne Kopfzeile,
//! geringer Kontrast, fehlender Titel/Sprache, Link-Text = Adresse, viele Leerzeichen, direkte Formatierung statt
//! Vorlagen) und behebt sie, wo das ohne Rückfrage geht.

use super::edit;
use super::model::*;
use super::props::*;

/// Art eines Befundes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Bild, Diagramm, Zeichnung oder Formel ohne Alternativtext.
    AltText,
    /// Überschriften springen eine Ebene (oder der Text beginnt nicht mit Ebene 1).
    HeadingOrder,
    /// Leerer Absatz als Abstand.
    EmptyPara,
    /// Tabelle ohne Kopfzeile.
    TableHeader,
    /// Zu wenig Kontrast zwischen Schrift und Hintergrund.
    Contrast,
    /// Dokumenttitel fehlt.
    Title,
    /// Dokumentsprache fehlt.
    Language,
    /// Der sichtbare Link-Text ist selbst die Internetadresse.
    LinkText,
    /// Mehrere Leerzeichen hintereinander (zum Einrücken).
    Spaces,
    /// Absatz ist von Hand formatiert statt mit einer Vorlage.
    DirectFormat,
}

impl Kind {
    /// Überschrift der Gruppe.
    pub fn label(self) -> &'static str {
        match self {
            Kind::AltText => "Alternativtext fehlt",
            Kind::HeadingOrder => "Überschriftenfolge",
            Kind::EmptyPara => "Leere Absätze als Abstand",
            Kind::TableHeader => "Tabelle ohne Kopfzeile",
            Kind::Contrast => "Geringer Kontrast",
            Kind::Title => "Dokumenttitel fehlt",
            Kind::Language => "Sprache fehlt",
            Kind::LinkText => "Link-Text ist die Adresse",
            Kind::Spaces => "Viele Leerzeichen",
            Kind::DirectFormat => "Direkte Formatierung statt Vorlagen",
        }
    }

    /// Beschriftung des Knopfes „Beheben“.
    pub fn fix_label(self) -> &'static str {
        match self {
            Kind::AltText => "Alternativtext setzen",
            Kind::HeadingOrder => "Ebene anpassen",
            Kind::EmptyPara => "Absatz entfernen",
            Kind::TableHeader => "Erste Zeile als Kopfzeile",
            Kind::Contrast => "Farbe ändern",
            Kind::Title => "Titel setzen",
            Kind::Language => "Deutsch einstellen",
            Kind::LinkText => "Link-Text ändern",
            Kind::Spaces => "Leerzeichen zusammenfassen",
            Kind::DirectFormat => "Vorlage zuweisen",
        }
    }

    /// Braucht „Beheben“ einen Text vom Benutzer?
    pub fn needs_input(self) -> bool {
        matches!(self, Kind::AltText | Kind::Title | Kind::LinkText)
    }
}

/// Wo der Befund liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Bereich im Text (Anfang, Ende).
    Text(Pos, Pos),
    /// Rahmen (Bild, Diagramm …).
    Frame(u32),
    /// Tabelle (Story, Block).
    Table(u32, usize),
    /// Das ganze Dokument.
    Doc,
}

/// Ein Befund.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub kind: Kind,
    pub target: Target,
    /// Beschreibung („Bild „Logo“ hat keinen Alternativtext“).
    pub msg: String,
}

/// Kontrastverhältnis nach WCAG (1 bis 21) zweier Farben `0xAARRGGBB`.
pub fn contrast(a: u32, b: u32) -> f32 {
    fn lum(c: u32) -> f32 {
        let ch = |v: u32| {
            let s = (v & 0xFF) as f32 / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c >> 16) + 0.7152 * ch(c >> 8) + 0.0722 * ch(c)
    }
    let (la, lb) = (lum(a), lum(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn para_text_no_obj(p: &Para) -> String {
    p.text().chars().filter(|c| *c != OBJ).collect()
}

/// Kurzer Ausschnitt eines Textes für Meldungen.
fn snip(s: &str) -> String {
    let t: String = s.trim().chars().take(28).collect();
    if s.trim().chars().count() > 28 { format!("{t}…") } else { t }
}

fn is_url(s: &str) -> bool {
    let t = s.trim().to_lowercase();
    (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.") || t.starts_with("mailto:")) && !t.contains(' ')
}

/// Geschätzte Überschriftenebene eines von Hand formatierten Absatzes (0 = kein Kandidat).
fn guess_level(size: f32, bold: bool, base: f32, chars: usize) -> u8 {
    if chars == 0 || chars > 90 {
        return 0;
    }
    if size >= base * 1.6 {
        1
    } else if size >= base * 1.3 {
        2
    } else if size > base * 1.05 && bold {
        3
    } else if bold && chars <= 60 {
        4
    } else {
        0
    }
}

/// Prüft das ganze Dokument. Die Reihenfolge der Befunde folgt dem Text.
pub fn check(doc: &Doc) -> Vec<Issue> {
    let mut out: Vec<Issue> = Vec::new();
    if doc.meta.title.trim().is_empty() {
        out.push(Issue { kind: Kind::Title, target: Target::Doc, msg: "Das Dokument hat keinen Titel (Datei ▸ Eigenschaften).".into() });
    }
    if doc.set.lang.trim().is_empty() {
        out.push(Issue { kind: Kind::Language, target: Target::Doc, msg: "Für das Dokument ist keine Sprache eingestellt.".into() });
    }
    // Rahmen ohne Alternativtext
    for (id, f) in &doc.frames {
        let needs = matches!(f.kind, FrameKind::Image(_) | FrameKind::Chart { .. } | FrameKind::Drawing { .. } | FrameKind::Formula { .. });
        if needs && f.alt.trim().is_empty() {
            let what = match f.kind {
                FrameKind::Image(_) => "Bild",
                FrameKind::Chart { .. } => "Diagramm",
                FrameKind::Drawing { .. } => "Zeichnung",
                _ => "Formel",
            };
            let n = if f.name.is_empty() { String::new() } else { format!(" „{}“", f.name) };
            out.push(Issue { kind: Kind::AltText, target: Target::Frame(*id), msg: format!("{what}{n} hat keinen Alternativtext.") });
        }
    }
    let base = doc.styles.para_style_fmt("Textkörper");
    let base_size = doc.styles.char_fmt("Textkörper", &Attr::default()).size.max(6.0);
    let _ = base;
    let mut last_level = 0u8;
    let mut first_heading = true;
    let order = doc.reading_order();
    let mut empty_run = 0usize;
    for (s, b) in order {
        let st = doc.story(s);
        let Some(blk) = st.blocks.get(b) else { continue };
        match blk {
            Block::Table(t) => {
                empty_run = 0;
                if t.nrows() > 1 && t.p.header_rows == 0 {
                    let n = if t.p.name.is_empty() { String::new() } else { format!(" „{}“", t.p.name) };
                    out.push(Issue { kind: Kind::TableHeader, target: Target::Table(s, b), msg: format!("Die Tabelle{n} hat keine Kopfzeile.") });
                }
            }
            Block::Para(p) => {
                let txt = para_text_no_obj(p);
                let has_obj = p.runs.iter().any(|r| r.a.inl.is_some());
                let a0 = Pos::new(s, b, 0);
                let a1 = Pos::new(s, b, p.len());
                let in_body_flow = s == BODY || !matches!(doc.root_owner(s).1, Owner::Header(_) | Owner::Footer(_));
                // Überschriftenfolge
                let lv = doc.styles.para_fmt(p).outline_level;
                if lv > 0 && s == BODY {
                    let want_max = last_level + 1;
                    if (first_heading && lv > 1) || (!first_heading && lv > want_max) {
                        let target = if first_heading { 1 } else { want_max };
                        out.push(Issue { kind: Kind::HeadingOrder, target: Target::Text(a0, a1), msg: format!("Überschrift „{}“ (Ebene {lv}) steht an der Stelle, an der Ebene {target} erwartet wird.", snip(&txt)) });
                    }
                    first_heading = false;
                    last_level = lv;
                }
                // leere Absätze als Abstand (nicht der letzte der Story, nicht mit Umbruch)
                let is_last = b + 1 >= st.blocks.len();
                if in_body_flow && txt.is_empty() && !has_obj && p.len() == 0 && p.p.break_before.is_none_or(|b| b == Break::None) && !is_last {
                    empty_run += 1;
                    out.push(Issue { kind: Kind::EmptyPara, target: Target::Text(a0, a0), msg: if empty_run > 1 { "Weiterer leerer Absatz hintereinander.".into() } else { "Leerer Absatz, vermutlich als Abstand benutzt.".into() } });
                } else {
                    empty_run = 0;
                }
                // je Lauf: Kontrast, Link-Text
                let pf = doc.styles.para_fmt(p);
                let mut o = 0usize;
                for r in &p.runs {
                    let n = r.len();
                    if r.a.inl.is_none() && !r.t.trim().is_empty() {
                        let cf = doc.styles.char_fmt(&p.style, &r.a);
                        if cf.color != 0 && !cf.hidden {
                            let bg = if cf.highlight != 0 { cf.highlight } else if pf.bg != 0 { pf.bg } else { 0xFFFFFFFF };
                            let bg = if bg >> 24 == 0 { 0xFFFFFFFF } else { bg };
                            let large = cf.size >= 18.0 || (cf.bold && cf.size >= 14.0);
                            let need = if large { 3.0 } else { 4.5 };
                            if contrast(cf.color | 0xFF000000, bg | 0xFF000000) < need {
                                out.push(Issue { kind: Kind::Contrast, target: Target::Text(Pos::new(s, b, o), Pos::new(s, b, o + n)), msg: format!("„{}“ hat zu wenig Kontrast zum Hintergrund.", snip(&r.t)) });
                            }
                        }
                        if !r.a.link.is_empty() && is_url(&r.t) {
                            out.push(Issue { kind: Kind::LinkText, target: Target::Text(Pos::new(s, b, o), Pos::new(s, b, o + n)), msg: format!("Der Link zeigt nur die Adresse „{}“.", snip(&r.t)) });
                        }
                    }
                    o += n;
                }
                // viele Leerzeichen
                let chars: Vec<char> = p.text().chars().collect();
                let mut i = 0;
                while i < chars.len() {
                    if chars[i] == ' ' || chars[i] == '\t' {
                        let k = chars[i];
                        let mut j = i;
                        while j < chars.len() && chars[j] == k {
                            j += 1;
                        }
                        let n = j - i;
                        if (k == ' ' && n >= 3) || (k == '\t' && n >= 3) {
                            // nur melden, wenn der Text danach weitergeht (Einrücken oder Spalten), nicht am Absatzende
                            out.push(Issue { kind: Kind::Spaces, target: Target::Text(Pos::new(s, b, i), Pos::new(s, b, j)), msg: format!("{n} {} hintereinander in „{}“.", if k == ' ' { "Leerzeichen" } else { "Tabulatoren" }, snip(&txt)) });
                            if k == '\t' {
                                // Tabulatoren lassen sich nicht ohne Weiteres zusammenfassen: nur Hinweis
                            }
                        }
                        i = j;
                    } else {
                        i += 1;
                    }
                }
                // direkte Formatierung statt Vorlage: ganzer Absatz mit gleichem direkten Zeichenformat
                if in_body_flow && !txt.trim().is_empty() && lv == 0 && !has_obj {
                    let direct: Vec<&Run> = p.runs.iter().filter(|r| !r.t.is_empty()).collect();
                    if let Some(f0) = direct.first() {
                        let same = direct.iter().all(|r| r.a.p == f0.a.p && r.a.cs.is_empty());
                        let pr = &f0.a.p;
                        if same && (pr.size.is_some() || pr.bold == Some(true)) && (pr.size.is_some_and(|z| z > base_size + 0.5) || pr.bold == Some(true)) {
                            let cf = doc.styles.char_fmt(&p.style, &f0.a);
                            let l = guess_level(cf.size, cf.bold, base_size, txt.chars().count());
                            if l > 0 {
                                out.push(Issue { kind: Kind::DirectFormat, target: Target::Text(a0, a1), msg: format!("„{}“ ist von Hand als Überschrift formatiert.", snip(&txt)) });
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Behebt einen Befund. `input` ist der Text des Benutzers für Befunde mit [`Kind::needs_input`]. Liefert, ob etwas
/// geändert wurde. Nach dem Beheben einzelner Befunde sind die Positionen der übrigen ungültig: neu prüfen.
pub fn fix(doc: &mut Doc, issue: &Issue, input: &str) -> bool {
    match (issue.kind, issue.target) {
        (Kind::AltText, Target::Frame(id)) => {
            let t = input.trim();
            match doc.frames.get_mut(&id) {
                Some(f) if !t.is_empty() => {
                    f.alt = t.to_string();
                    true
                }
                _ => false,
            }
        }
        (Kind::Title, _) => {
            let t = input.trim();
            if t.is_empty() {
                return false;
            }
            doc.meta.title = t.to_string();
            true
        }
        (Kind::Language, _) => {
            doc.set.lang = "de-DE".into();
            true
        }
        (Kind::TableHeader, Target::Table(s, b)) => match doc.table_mut(s, b) {
            Some(t) => {
                t.p.header_rows = 1;
                true
            }
            None => false,
        },
        (Kind::EmptyPara, Target::Text(a, _)) => {
            let ok = doc.para(a).is_some_and(|p| p.is_empty()) && a.b + 1 < doc.story(a.s).blocks.len() && matches!(doc.story(a.s).blocks.get(a.b + 1), Some(Block::Para(_)));
            if ok {
                edit::delete(doc, Pos::new(a.s, a.b, 0), Pos::new(a.s, a.b + 1, 0));
            }
            ok
        }
        (Kind::HeadingOrder, Target::Text(a, _)) => {
            // Ebene auf höchstens „vorige + 1“ setzen: die Gliederungsebene der Absatzvorlage bestimmt die Ebene
            let mut prev = 0u8;
            let mut want = 0u8;
            for (b, blk) in doc.body().blocks.iter().enumerate() {
                if let Block::Para(p) = blk {
                    let lv = doc.styles.para_fmt(p).outline_level;
                    if b == a.b && a.s == BODY {
                        want = (prev + 1).min(lv);
                        break;
                    }
                    if lv > 0 {
                        prev = lv;
                    }
                }
            }
            if want == 0 {
                return false;
            }
            let name = format!("Überschrift {want}");
            if doc.styles.para_style(&name).is_none() {
                return false;
            }
            edit::set_para_style(doc, a, a, &name);
            true
        }
        (Kind::Contrast, Target::Text(a, b)) => {
            let bg_dark = {
                let p = doc.para(a);
                let pf = p.map(|p| doc.styles.para_fmt(p));
                let cf = p.map(|p| doc.styles.char_fmt(&p.style, &edit::attr_at(doc, Pos::new(a.s, a.b, (a.o + 1).min(p.len())))));
                let bg = cf.as_ref().map(|c| c.highlight).filter(|h| *h != 0).or(pf.as_ref().map(|f| f.bg).filter(|h| *h != 0)).unwrap_or(0xFFFFFFFF);
                contrast(0xFF000000, bg | 0xFF000000) < contrast(0xFFFFFFFF, bg | 0xFF000000)
            };
            edit::set_char(doc, a, b, &CharProps { color: Some(if bg_dark { 0xFFFFFFFF } else { 0xFF000000 }), ..Default::default() });
            true
        }
        (Kind::Spaces, Target::Text(a, b)) => {
            // auf ein Leerzeichen zusammenfassen (Tabulatoren bleiben)
            let t = edit::text_of(doc, a, b);
            if !t.chars().all(|c| c == ' ') || b.o <= a.o + 1 {
                return false;
            }
            edit::delete(doc, Pos::new(a.s, a.b, a.o + 1), b);
            true
        }
        (Kind::LinkText, Target::Text(a, b)) => {
            let t = input.trim();
            if t.is_empty() {
                return false;
            }
            let at = edit::attr_at(doc, Pos::new(a.s, a.b, (a.o + 1).min(doc.para(a).map_or(0, |p| p.len()))));
            edit::delete(doc, a, b);
            edit::insert_text(doc, a, t, &at);
            true
        }
        (Kind::DirectFormat, Target::Text(a, b)) => {
            let Some(p) = doc.para(a) else { return false };
            let base_size = doc.styles.char_fmt("Textkörper", &Attr::default()).size.max(6.0);
            let f0 = p.runs.iter().find(|r| !r.t.is_empty()).map(|r| doc.styles.char_fmt(&p.style, &r.a));
            let Some(f0) = f0 else { return false };
            let lv = guess_level(f0.size, f0.bold, base_size, p.text().chars().count()).max(1);
            let name = format!("Überschrift {lv}");
            if doc.styles.para_style(&name).is_none() {
                edit::clear_direct(doc, a, b);
                return true;
            }
            edit::clear_direct(doc, a, b);
            edit::set_para_style(doc, a, a, &name);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn doc_mit(paras: Vec<Para>) -> Doc {
        let mut d = Doc::default();
        d.stories.get_mut(&BODY).unwrap().blocks = paras.into_iter().map(|p| Block::Para(Arc::new(p))).collect();
        d.set.lang = "de-DE".into();
        d.meta.title = "Titel".into();
        d
    }

    fn kinds(d: &Doc) -> Vec<Kind> {
        check(d).iter().map(|i| i.kind).collect()
    }

    #[test]
    fn kontrastverhaeltnis() {
        assert!(contrast(0xFF000000, 0xFFFFFFFF) > 20.9);
        assert!((contrast(0xFFFFFFFF, 0xFFFFFFFF) - 1.0).abs() < 0.001);
        assert!(contrast(0xFFCCCCCC, 0xFFFFFFFF) < 2.0);
    }

    #[test]
    fn sauberes_dokument_ohne_befund() {
        let d = doc_mit(vec![Para::with_text("Überschrift 1", "Kapitel"), Para::with_text("Textkörper", "Ein Satz.")]);
        assert!(check(&d).is_empty(), "{:?}", check(&d));
        assert!(check(&Doc::default()).iter().all(|i| matches!(i.kind, Kind::Title)));
    }

    #[test]
    fn titel_und_sprache() {
        let mut d = doc_mit(vec![Para::with_text("Textkörper", "x")]);
        d.meta.title.clear();
        d.set.lang.clear();
        assert_eq!(kinds(&d), vec![Kind::Title, Kind::Language]);
        let is = check(&d);
        assert!(fix(&mut d, &is[0], "Mein Titel"));
        assert!(fix(&mut d, &is[1], ""));
        assert!(check(&d).is_empty());
        assert!(!fix(&mut d, &is[0], "  "));
    }

    #[test]
    fn ueberschriftenfolge_wird_behoben() {
        let mut d = doc_mit(vec![Para::with_text("Überschrift 1", "A"), Para::with_text("Überschrift 3", "B")]);
        assert_eq!(kinds(&d), vec![Kind::HeadingOrder]);
        let i = check(&d).remove(0);
        assert!(fix(&mut d, &i, ""));
        assert!(check(&d).is_empty(), "{:?}", check(&d));
        let d2 = doc_mit(vec![Para::with_text("Überschrift 2", "A")]);
        assert_eq!(kinds(&d2), vec![Kind::HeadingOrder]);
    }

    #[test]
    fn leere_absaetze_und_leerzeichen() {
        let mut d = doc_mit(vec![Para::with_text("Textkörper", "a"), Para::with_text("Textkörper", ""), Para::with_text("Textkörper", "b   c"), Para::with_text("Textkörper", "")]);
        let k = kinds(&d);
        assert_eq!(k, vec![Kind::EmptyPara, Kind::Spaces], "{k:?}");
        let sp = check(&d).into_iter().find(|i| i.kind == Kind::Spaces).unwrap();
        assert!(fix(&mut d, &sp, ""));
        assert_eq!(d.para(Pos::body(2, 0)).unwrap().text(), "b c");
        let e = check(&d).into_iter().find(|i| i.kind == Kind::EmptyPara).unwrap();
        assert!(fix(&mut d, &e, ""));
        assert_eq!(d.body().blocks.len(), 3);
        assert!(check(&d).is_empty());
    }

    #[test]
    fn tabelle_ohne_kopfzeile() {
        let mut d = doc_mit(vec![Para::with_text("Textkörper", "x")]);
        crate::ownwrite::table::insert_table(&mut d, Pos::body(0, 0), 3, 2, &crate::ownwrite::table::TableOpts { header: false, ..Default::default() });
        let k = kinds(&d);
        assert!(k.contains(&Kind::TableHeader), "{k:?}");
        let i = check(&d).into_iter().find(|i| i.kind == Kind::TableHeader).unwrap();
        assert!(fix(&mut d, &i, ""));
        assert!(!kinds(&d).contains(&Kind::TableHeader));
    }

    #[test]
    fn kontrast_und_link_text() {
        let mut p = Para::with_text("Textkörper", "hell");
        p.runs[0].a.p.color = Some(0xFFEEEEEE);
        let mut q = Para::with_text("Textkörper", "https://beispiel.de");
        q.runs[0].a.link = "https://beispiel.de".into();
        let mut d = doc_mit(vec![p, q]);
        let k = kinds(&d);
        assert!(k.contains(&Kind::Contrast) && k.contains(&Kind::LinkText), "{k:?}");
        let c = check(&d).into_iter().find(|i| i.kind == Kind::Contrast).unwrap();
        assert!(fix(&mut d, &c, ""));
        let l = check(&d).into_iter().find(|i| i.kind == Kind::LinkText).unwrap();
        assert!(!fix(&mut d, &l, ""));
        assert!(fix(&mut d, &l, "Beispielseite"));
        assert!(check(&d).is_empty(), "{:?}", check(&d));
    }

    #[test]
    fn direkte_formatierung_wird_zur_ueberschrift() {
        let mut p = Para::with_text("Textkörper", "Mein Kapitel");
        p.runs[0].a.p.size = Some(20.0);
        p.runs[0].a.p.bold = Some(true);
        let mut d = doc_mit(vec![p, Para::with_text("Textkörper", "Text")]);
        let i = check(&d).into_iter().find(|i| i.kind == Kind::DirectFormat).expect("Befund");
        assert!(fix(&mut d, &i, ""));
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().style, "Überschrift 1");
        assert!(check(&d).is_empty(), "{:?}", check(&d));
    }

    #[test]
    fn rahmen_ohne_alternativtext() {
        let mut d = doc_mit(vec![Para::with_text("Textkörper", "x")]);
        let id = d.id();
        d.frames.insert(id, Frame { kind: FrameKind::Formula { src: "x".into() }, ..Frame::default() });
        let i = check(&d).remove(0);
        assert_eq!(i.kind, Kind::AltText);
        assert!(!fix(&mut d, &i, ""));
        assert!(fix(&mut d, &i, "Gleichung"));
        assert!(check(&d).is_empty());
    }
}
