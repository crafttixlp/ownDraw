//! Feldinhalte berechnen (Seitennummer, Datum, Querverweis, Dokumentinfo …).
//!
//! [`field_text`] liefert den angezeigten Text eines Felds; [`display_text`] den Anzeigetext eines ganzen Absatzes
//! (für Verzeichnisse, Navigator und Textexport). Dazu Datumsformate und kleine Werkzeuge zum Ersetzen von Feldern.

use super::index::cite_text;
use super::layout::Cx;
use super::model::*;
use super::numbering::Numbers;
use super::stats;
use super::table;
use std::cell::Cell as StdCell;

/// Umgebung für die Berechnung eines Felds.
pub struct FieldCx<'a> {
    pub doc: &'a Doc,
    pub nums: &'a Numbers,
    pub cx: &'a Cx,
    /// Position des Felds.
    pub pos: Pos,
    /// Seitennummer (Zahl) und formatierte Seitennummer der Seite, auf der das Feld steht; Seitenzahl gesamt.
    pub page: u32,
    pub page_label: &'a str,
    pub pages: u32,
    /// Formatierte Seitennummer eines Verweisziels (aus dem vorigen Satzdurchlauf; `None` = noch unbekannt).
    pub page_of: &'a dyn Fn(&RefTarget) -> Option<String>,
}

// ---------------------------------------------------------------- Datum und Zeit

const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];
const DAYS: [&str; 7] = ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"];
const DAYS_SHORT: [&str; 7] = ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"];

/// Datumsformate für den Felddialog (TT Tag, MM/MMM/MMMM Monat, JJ/JJJJ Jahr, NN/NNNN Wochentag).
pub const DATE_FORMATS: &[&str] = &["TT.MM.JJJJ", "T. MMMM JJJJ", "NNNN, T. MMMM JJJJ", "NN, TT.MM.JJJJ", "TT.MM.JJ", "JJJJ-MM-TT", "T. MMM JJJJ", "MMMM JJJJ"];
/// Zeitformate für den Felddialog (HH Stunde, MM Minute, SS Sekunde).
pub const TIME_FORMATS: &[&str] = &["HH:MM", "HH:MM:SS", "H:MM", "HH.MM"];

fn parse_date(iso: &str) -> Option<(i32, u32, u32)> {
    let t = iso.trim();
    let t = t.get(..10).unwrap_or(t);
    let mut it = t.split('-');
    let y: i32 = it.next()?.trim().parse().ok()?;
    let m: u32 = it.next()?.trim().parse().ok()?;
    let d: u32 = it.next()?.trim().parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Wochentag (0 = Sonntag).
fn weekday(y: i32, m: u32, d: u32) -> usize {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize % 12] + d as i32).rem_euclid(7)) as usize
}

/// Formatiert ein ISO-Datum „JJJJ-MM-TT“ mit einem Muster wie „TT.MM.JJJJ“ oder „NNNN, T. MMMM JJJJ“.
/// Ungültige Daten kommen unverändert zurück.
pub fn format_date(iso: &str, fmt: &str) -> String {
    let Some((y, m, d)) = parse_date(iso) else { return iso.to_string() };
    let wd = weekday(y, m, d);
    let ch: Vec<char> = fmt.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < ch.len() {
        let c = ch[i];
        if !matches!(c, 'T' | 'M' | 'J' | 'N') {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < ch.len() && ch[j] == c {
            j += 1;
        }
        let n = j - i;
        match c {
            'T' => out.push_str(&if n == 1 { d.to_string() } else { format!("{d:02}") }),
            'M' => out.push_str(&match n {
                1 => m.to_string(),
                2 => format!("{m:02}"),
                3 => MONTHS_SHORT[(m - 1) as usize].to_string(),
                _ => MONTHS[(m - 1) as usize].to_string(),
            }),
            'J' => out.push_str(&if n <= 2 { format!("{:02}", y.rem_euclid(100)) } else { format!("{y:04}") }),
            _ => out.push_str(if n <= 2 { DAYS_SHORT[wd] } else { DAYS[wd] }),
        }
        i = j;
    }
    out
}

fn parse_time(hms: &str) -> Option<(u32, u32, u32)> {
    let t = hms.trim();
    let t = t.split_once('T').map(|x| x.1).unwrap_or(t);
    let mut it = t.split(':');
    let h: u32 = it.next()?.trim().parse().ok()?;
    let m: u32 = it.next()?.trim().parse().ok()?;
    let s: u32 = it.next().map(|x| x.trim().parse().ok()).unwrap_or(Some(0))?;
    (h < 24 && m < 60 && s < 60).then_some((h, m, s))
}

/// Formatiert eine Uhrzeit „HH:MM:SS“ mit einem Muster wie „HH:MM“ (HH/H Stunde, MM/M Minute, SS/S Sekunde).
/// Ungültige Zeiten kommen unverändert zurück.
pub fn format_time(hms: &str, fmt: &str) -> String {
    let Some((h, m, s)) = parse_time(hms) else { return hms.to_string() };
    let ch: Vec<char> = fmt.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < ch.len() {
        let c = ch[i];
        if !matches!(c, 'H' | 'M' | 'S') {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < ch.len() && ch[j] == c {
            j += 1;
        }
        let v = match c {
            'H' => h,
            'M' => m,
            _ => s,
        };
        out.push_str(&if j - i == 1 { v.to_string() } else { format!("{v:02}") });
        i = j;
    }
    out
}

/// Heutiges Datum „JJJJ-MM-TT“ und Uhrzeit „HH:MM:SS“ (UTC) aus der Systemuhr.
fn system_now() -> (String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y:04}-{m:02}-{d:02}"), format!("{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60))
}

// ---------------------------------------------------------------- Suchen im Dokument

/// Erste Position eines eingebetteten Elements, das `pred` erfüllt (alle Stories).
fn find_inline(doc: &Doc, pred: &dyn Fn(&Inline) -> bool) -> Option<Pos> {
    for (s, st) in &doc.stories {
        for (b, blk) in st.blocks.iter().enumerate() {
            if let Block::Para(p) = blk {
                if let Some((o, _)) = p.inlines().into_iter().find(|(_, i)| pred(i)) {
                    return Some(Pos::new(*s, b, o));
                }
            }
        }
    }
    None
}

/// Absatz mit dieser Kennung (alle Stories).
fn find_para(doc: &Doc, id: u32) -> Option<(u32, usize)> {
    if id == 0 {
        return None;
    }
    for (s, st) in &doc.stories {
        for (b, blk) in st.blocks.iter().enumerate() {
            if blk.as_para().is_some_and(|p| p.id == id) {
                return Some((*s, b));
            }
        }
    }
    None
}

/// Block des Haupttexts, in dem (über Zellen, Rahmen, Noten) die Position letztlich steht.
fn body_block(doc: &Doc, pos: Pos) -> Option<usize> {
    let mut pos = pos;
    for _ in 0..16 {
        if pos.s == BODY {
            return Some(pos.b);
        }
        pos = match doc.owner(pos.s) {
            Owner::Cell { story, b, .. } => Pos::new(story, b, 0),
            Owner::Frame(id) => find_inline(doc, &|i| matches!(i, Inline::Frame(x) if *x == id))?,
            Owner::Note(id) => find_inline(doc, &|i| matches!(i, Inline::Note(x) if *x == id))?,
            _ => return None,
        };
    }
    None
}

// ---------------------------------------------------------------- Anzeigetext

thread_local! {
    static DEPTH: StdCell<u32> = const { StdCell::new(0) };
}

/// Schutz gegen Verweisschleifen (Querverweis auf einen Absatz, der den Querverweis enthält).
struct Guard;
impl Guard {
    fn enter() -> Option<Guard> {
        DEPTH.with(|d| {
            if d.get() >= 6 {
                None
            } else {
                d.set(d.get() + 1);
                Some(Guard)
            }
        })
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Text eines eingebetteten Elements; seitenabhängige Felder als „?“.
fn inline_text(doc: &Doc, nums: &Numbers, cx: &Cx, pos: Pos, inl: &Inline) -> String {
    match inl {
        Inline::Field(f) => match f {
            Field::PageNumber { .. } | Field::PageCount | Field::Stat(Stat::Pages) => "?".into(),
            _ => {
                let no_page = |_t: &RefTarget| None::<String>;
                field_text(f, &FieldCx { doc, nums, cx, pos, page: 0, page_label: "?", pages: 0, page_of: &no_page })
            }
        },
        Inline::Note(id) => nums.note(*id),
        Inline::Control(c) => match c.kind {
            ControlKind::Check => if c.value == "1" { "☒" } else { "☐" }.into(),
            ControlKind::Button | ControlKind::Label => c.label.clone(),
            _ => c.value.clone(),
        },
        _ => String::new(),
    }
}

/// Anzeigetext der Zeichen `from..to` eines Absatzes (Felder ausgewertet, gelöschte Änderungen weggelassen).
fn render(doc: &Doc, nums: &Numbers, cx: &Cx, s: u32, b: usize, from: usize, to: usize) -> String {
    let Some(p) = doc.story(s).para(b) else { return String::new() };
    let Some(_g) = Guard::enter() else { return "?".into() };
    let mut out = String::new();
    let mut o = 0;
    for r in &p.runs {
        let n = r.len();
        let (a, e) = (o, o + n);
        o = e;
        if n == 0 || e <= from || a >= to || r.a.del != 0 {
            continue;
        }
        match &r.a.inl {
            None => {
                let skip = from.saturating_sub(a);
                let take = to.min(e) - a - skip.min(to.min(e) - a);
                out.extend(r.t.chars().skip(skip).take(take).map(|c| if c == LINE_BREAK { ' ' } else { c }));
            }
            Some(inl) => out.push_str(&inline_text(doc, nums, cx, Pos::new(s, b, a), inl)),
        }
    }
    out
}

/// Anzeigetext eines Absatzes mit ausgewerteten Feldern (seitenabhängige Felder als „?“), ohne unsichtbare Elemente,
/// Notenzeichen als ihre Nummer; für Verzeichnisse, Navigator und Textexport.
pub fn display_text(doc: &Doc, nums: &Numbers, s: u32, b: usize) -> String {
    let (today, now) = system_now();
    let cx = Cx { today, now, ..Cx::default() };
    render(doc, nums, &cx, s, b, 0, usize::MAX)
}

// ---------------------------------------------------------------- Felder

/// Angezeigter Text eines Felds.
pub fn field_text(f: &Field, fx: &FieldCx) -> String {
    match f {
        Field::PageNumber { offset } => {
            if *offset == 0 {
                fx.page_label.to_string()
            } else {
                (fx.page as i64 + *offset as i64).max(0).to_string()
            }
        }
        Field::PageCount => fx.pages.to_string(),
        Field::Date { fixed, fmt } => format_date(fixed.as_deref().unwrap_or(&fx.cx.today), if fmt.is_empty() { "TT.MM.JJJJ" } else { fmt }),
        Field::Time { fixed, fmt } => format_time(fixed.as_deref().unwrap_or(&fx.cx.now), if fmt.is_empty() { "HH:MM" } else { fmt }),
        Field::Info(i) => {
            let m = &fx.doc.meta;
            match i {
                Info::Title => m.title.clone(),
                Info::Subject => m.subject.clone(),
                Info::Keywords => m.keywords.clone(),
                Info::Description => m.description.clone(),
                Info::Author => m.author.clone(),
                Info::Created => m.created.clone(),
                Info::Modified => m.modified.clone(),
                Info::FileName => fx.cx.file_name.clone(),
            }
        }
        Field::Stat(s) => {
            if *s == Stat::Pages {
                return fx.pages.to_string();
            }
            let st = stats::doc_stats(fx.doc);
            let n = match s {
                Stat::Paras => st.paras,
                Stat::Words => st.words,
                Stat::Chars => st.chars,
                Stat::Tables => st.tables,
                Stat::Images => st.images,
                Stat::Pages => st.pages,
            };
            n.to_string()
        }
        Field::Chapter { level, show } => {
            let b = body_block(fx.doc, fx.pos).unwrap_or(usize::MAX);
            match fx.nums.heading_before(b, *level) {
                None => String::new(),
                Some((_, num, text)) => match show {
                    ChapterShow::Name => text,
                    ChapterShow::Number => num,
                    ChapterShow::Both => {
                        if num.is_empty() {
                            text
                        } else {
                            format!("{num} {text}")
                        }
                    }
                },
            }
        }
        Field::Ref { target, show } => ref_text(target, *show, fx),
        Field::Seq { .. } => fx.nums.seq(fx.pos).to_string(),
        Field::SetVar { value, show, .. } => {
            if *show {
                value.clone()
            } else {
                String::new()
            }
        }
        Field::GetVar { name } => fx.nums.var_before(name, fx.pos).unwrap_or("").to_string(),
        Field::Input { hint, text } => {
            if text.is_empty() {
                hint.clone()
            } else {
                text.clone()
            }
        }
        Field::Placeholder { hint } => format!("<{hint}>"),
        Field::Merge { name } => match fx.cx.merge_row.and_then(|r| fx.doc.merge.as_ref()?.value(r, name)) {
            Some(v) => v.to_string(),
            None => format!("«{name}»"),
        },
        Field::Cite { source } => fx.doc.sources.iter().find(|s| s.id == *source).map(cite_text).unwrap_or_else(|| "(Quelle fehlt)".into()),
        Field::Formula { expr } => table::formula_text(fx.doc, fx.pos, expr),
        Field::Hidden { text, hidden } => {
            if *hidden {
                String::new()
            } else {
                text.clone()
            }
        }
    }
}

/// Offset des ersten Nummernkreis-Felds eines Absatzes.
fn first_seq(doc: &Doc, s: u32, b: usize) -> Option<usize> {
    doc.story(s).para(b)?.inlines().into_iter().find(|(_, i)| matches!(i, Inline::Field(Field::Seq { .. }))).map(|(o, _)| o)
}

/// Text zwischen `Bookmark(name)` bei `pos` und dem zugehörigen `BookmarkEnd`; ohne Ende der ganze Absatz.
fn bookmark_text(fx: &FieldCx, name: &str, pos: Pos) -> String {
    let st = fx.doc.story(pos.s);
    let mut end = None;
    'search: for ib in pos.b..st.blocks.len() {
        if let Some(p) = st.para(ib) {
            for (o, i) in p.inlines() {
                if ib == pos.b && o <= pos.o {
                    continue;
                }
                if matches!(i, Inline::BookmarkEnd(n) if n == name) {
                    end = Some((ib, o));
                    break 'search;
                }
            }
        }
    }
    let Some((eb, eo)) = end else { return render(fx.doc, fx.nums, fx.cx, pos.s, pos.b, 0, usize::MAX).trim().to_string() };
    let parts: Vec<String> = (pos.b..=eb)
        .map(|ib| render(fx.doc, fx.nums, fx.cx, pos.s, ib, if ib == pos.b { pos.o + 1 } else { 0 }, if ib == eb { eo } else { usize::MAX }))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    parts.join(" ")
}

fn ref_text(t: &RefTarget, show: RefShow, fx: &FieldCx) -> String {
    let doc = fx.doc;
    if show == RefShow::Page {
        return (fx.page_of)(t).unwrap_or_else(|| "?".into());
    }
    let pos = match t {
        RefTarget::Para(id) => find_para(doc, *id).map(|(s, b)| Pos::new(s, b, 0)),
        RefTarget::Bookmark(n) => find_inline(doc, &|i| matches!(i, Inline::Bookmark(x) if x == n)),
        RefTarget::Note(id) => find_inline(doc, &|i| matches!(i, Inline::Note(x) if x == id)),
    };
    let Some(pos) = pos else { return "[Verweis fehlt]".into() };
    if show == RefShow::AboveBelow {
        let tr = fx.nums.rank(pos.s, pos.b).unwrap_or(usize::MAX);
        let mr = fx.nums.rank(fx.pos.s, fx.pos.b).unwrap_or(usize::MAX);
        return if (tr, pos.o) < (mr, fx.pos.o) { "oben" } else { "unten" }.into();
    }
    if let RefTarget::Note(id) = t {
        return fx.nums.note(*id);
    }
    let whole = || render(doc, fx.nums, fx.cx, pos.s, pos.b, 0, usize::MAX).trim().to_string();
    match show {
        RefShow::Number => match fx.nums.number(pos.s, pos.b) {
            Some(n) => n.to_string(),
            None => first_seq(doc, pos.s, pos.b).map(|o| fx.nums.seq(Pos::new(pos.s, pos.b, o)).to_string()).unwrap_or_default(),
        },
        RefShow::Text => match t {
            RefTarget::Bookmark(n) => bookmark_text(fx, n, pos),
            _ => whole(),
        },
        RefShow::Label => match first_seq(doc, pos.s, pos.b) {
            Some(o) => render(doc, fx.nums, fx.cx, pos.s, pos.b, 0, o + 1).trim().to_string(),
            None => match t {
                RefTarget::Bookmark(n) => bookmark_text(fx, n, pos),
                _ => whole(),
            },
        },
        _ => whole(),
    }
}

/// Kurzname des Felds für „Feldnamen anzeigen“ und Dialoge („Seitennummer“, „Datum“ …).
pub fn field_name(f: &Field) -> &'static str {
    match f {
        Field::PageNumber { .. } => "Seitennummer",
        Field::PageCount => "Seitenanzahl",
        Field::Date { .. } => "Datum",
        Field::Time { .. } => "Uhrzeit",
        Field::Info(_) => "Dokumentinfo",
        Field::Stat(_) => "Statistik",
        Field::Chapter { .. } => "Kapitel",
        Field::Ref { .. } => "Querverweis",
        Field::Seq { .. } => "Nummernkreis",
        Field::SetVar { .. } => "Variable setzen",
        Field::GetVar { .. } => "Variable anzeigen",
        Field::Input { .. } => "Eingabefeld",
        Field::Placeholder { .. } => "Platzhalter",
        Field::Merge { .. } => "Seriendruckfeld",
        Field::Cite { .. } => "Literaturverweis",
        Field::Formula { .. } => "Formel",
        Field::Hidden { .. } => "Versteckter Text",
    }
}

// ---------------------------------------------------------------- Felder bearbeiten

/// Index des Runs, der an Zeichenabstand `o` ein eingebettetes Element trägt.
fn inline_run(p: &Para, o: usize) -> Option<usize> {
    let mut rest = o;
    for (i, r) in p.runs.iter().enumerate() {
        let n = r.len();
        if rest < n {
            return r.a.inl.is_some().then_some(i);
        }
        rest -= n;
    }
    None
}

/// Ersetzt das Feld an `pos` durch festen Text (mit den Zeichenattributen des Felds). Steht dort kein Feld, geschieht nichts.
pub fn field_to_text(doc: &mut Doc, pos: Pos, text: &str) {
    let Some(p) = doc.stories.get_mut(&pos.s).and_then(|st| st.para_mut(pos.b)) else { return };
    let Some(i) = inline_run(p, pos.o) else { return };
    if !matches!(p.runs[i].a.inl, Some(Inline::Field(_))) {
        return;
    }
    p.runs[i].t = text.to_string();
    p.runs[i].a.inl = None;
    p.normalize();
}

/// Alle Felder in Lesereihenfolge (Haupttext samt Zellen, Rahmen, Noten; danach Kopf-/Fußzeilen).
pub fn fields_in_order(doc: &Doc) -> Vec<(Pos, Field)> {
    let mut v = Vec::new();
    for (s, b) in doc.reading_order() {
        if let Some(p) = doc.story(s).para(b) {
            for (o, i) in p.inlines() {
                if let Inline::Field(f) = i {
                    v.push((Pos::new(s, b, o), f.clone()));
                }
            }
        }
    }
    v
}

/// Ersetzt das Feld an `pos` durch ein anderes Feld; `false`, wenn dort kein Feld steht.
pub fn set_field(doc: &mut Doc, pos: Pos, f: Field) -> bool {
    let Some(p) = doc.stories.get_mut(&pos.s).and_then(|st| st.para_mut(pos.b)) else { return false };
    let Some(i) = inline_run(p, pos.o) else { return false };
    if !matches!(p.runs[i].a.inl, Some(Inline::Field(_))) {
        return false;
    }
    p.runs[i].a.inl = Some(Inline::Field(f));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::style::LIST_OUTLINE;

    fn cxt() -> Cx {
        Cx { today: "2026-11-28".into(), now: "09:05:03".into(), file_name: "brief".into(), ..Cx::default() }
    }

    /// Wertet das Feld an `pos` aus (Seite 3 = „iii“, 9 Seiten, Seite eines Ziels = „7“).
    fn eval(d: &Doc, pos: Pos, cx: &Cx) -> String {
        let nums = Numbers::new(d);
        let Some(Inline::Field(f)) = d.para(pos).and_then(|p| p.inline_at(pos.o)) else { panic!("kein Feld") };
        let po = |t: &RefTarget| if matches!(t, RefTarget::Para(9999)) { None } else { Some("7".to_string()) };
        field_text(f, &FieldCx { doc: d, nums: &nums, cx, pos, page: 3, page_label: "iii", pages: 9, page_of: &po })
    }

    fn doc_with(paras: Vec<Para>) -> Doc {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(paras));
        d
    }

    fn put(d: &mut Doc, b: usize, o: usize, f: Field) -> Pos {
        d.para_mut(Pos::body(b, 0)).unwrap().insert_inline(o, Inline::Field(f), &Attr::default());
        Pos::body(b, o)
    }

    #[test]
    fn datum_formate_und_wochentag() {
        assert_eq!(format_date("2026-11-28", "TT.MM.JJJJ"), "28.11.2026");
        assert_eq!(format_date("2026-01-05", "T.M.JJ"), "5.1.26");
        assert_eq!(format_date("2026-11-28", "NNNN, T. MMMM JJJJ"), "Samstag, 28. November 2026");
        assert_eq!(format_date("2026-03-01", "NN, T. MMM JJJJ"), "So, 1. Mär 2026");
        assert_eq!(format_date("2000-01-01", "NNNN"), "Samstag");
        assert_eq!(format_date("2024-02-29", "NNNN"), "Donnerstag");
        assert_eq!(format_date("1999-12-31", "NN"), "Fr");
        assert_eq!(format_date("2026-11-28T10:00", "JJJJ-MM-TT"), "2026-11-28");
        assert_eq!(format_date("kein Datum", "TT.MM.JJJJ"), "kein Datum");
        assert_eq!(format_date("2026-13-01", "TT"), "2026-13-01");
        for f in DATE_FORMATS {
            assert!(!format_date("2026-11-28", f).is_empty());
        }
    }

    #[test]
    fn zeit_formate() {
        assert_eq!(format_time("09:05:03", "HH:MM"), "09:05");
        assert_eq!(format_time("09:05:03", "H:MM:SS"), "9:05:03");
        assert_eq!(format_time("23:59", "HH.MM Uhr"), "23.59 Uhr");
        assert_eq!(format_time("25:00:00", "HH:MM"), "25:00:00");
        assert_eq!(format_time("x", "HH"), "x");
        for f in TIME_FORMATS {
            assert!(!format_time("09:05:03", f).is_empty());
        }
    }

    #[test]
    fn felder_seite_datum_info_statistik() {
        let mut d = doc_with(vec![Para::with_text("Standard", "")]);
        let cx = cxt();
        d.meta.title = "Titel".into();
        d.meta.author = "Eva".into();
        let a = put(&mut d, 0, 0, Field::PageNumber { offset: 0 });
        assert_eq!(eval(&d, a, &cx), "iii");
        let a = put(&mut d, 0, 0, Field::PageNumber { offset: 1 });
        assert_eq!(eval(&d, a, &cx), "4");
        let a = put(&mut d, 0, 0, Field::PageNumber { offset: -5 });
        assert_eq!(eval(&d, a, &cx), "0");
        let a = put(&mut d, 0, 0, Field::PageCount);
        assert_eq!(eval(&d, a, &cx), "9");
        let a = put(&mut d, 0, 0, Field::Stat(Stat::Pages));
        assert_eq!(eval(&d, a, &cx), "9");
        let a = put(&mut d, 0, 0, Field::Stat(Stat::Words));
        let _ = eval(&d, a, &cx);
        let a = put(&mut d, 0, 0, Field::Date { fixed: None, fmt: "TT.MM.JJJJ".into() });
        assert_eq!(eval(&d, a, &cx), "28.11.2026");
        let a = put(&mut d, 0, 0, Field::Date { fixed: Some("2020-02-29".into()), fmt: "NNNN, T. MMMM JJJJ".into() });
        assert_eq!(eval(&d, a, &cx), "Samstag, 29. Februar 2020");
        let a = put(&mut d, 0, 0, Field::Time { fixed: None, fmt: "HH:MM".into() });
        assert_eq!(eval(&d, a, &cx), "09:05");
        let a = put(&mut d, 0, 0, Field::Time { fixed: Some("18:30:00".into()), fmt: "HH:MM:SS".into() });
        assert_eq!(eval(&d, a, &cx), "18:30:00");
        for (i, want) in [(Info::Title, "Titel"), (Info::Author, "Eva"), (Info::FileName, "brief"), (Info::Subject, "")] {
            let a = put(&mut d, 0, 0, Field::Info(i));
            assert_eq!(eval(&d, a, &cx), want);
        }
    }

    #[test]
    fn felder_kapitel_variablen_eingabe_formel() {
        let mut d = doc_with(vec![Para::with_text("Überschrift 1", "Einleitung"), Para::with_text("Überschrift 2", "Ziel"), Para::with_text("Standard", ""), Para::with_text("Standard", "")]);
        d.set.outline_list = LIST_OUTLINE.into();
        let cx = cxt();
        let a = put(&mut d, 2, 0, Field::Chapter { level: 1, show: ChapterShow::Name });
        assert_eq!(eval(&d, a, &cx), "Einleitung");
        let a = put(&mut d, 2, 0, Field::Chapter { level: 2, show: ChapterShow::Number });
        assert_eq!(eval(&d, a, &cx), "1.1");
        let a = put(&mut d, 2, 0, Field::Chapter { level: 2, show: ChapterShow::Both });
        assert_eq!(eval(&d, a, &cx), "1.1 Ziel");
        // Kapitel in einer Kopfzeile ohne Zuordnung: kein Absturz
        let h = d.new_story("Kopfzeile");
        d.story_mut(h).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::Chapter { level: 1, show: ChapterShow::Name }), &Attr::default());
        let _ = eval(&d, Pos::new(h, 0, 0), &cx);
        // Variablen
        let _ = put(&mut d, 3, 0, Field::SetVar { name: "k".into(), value: "Wert".into(), show: false });
        let a = put(&mut d, 3, 1, Field::GetVar { name: "k".into() });
        assert_eq!(eval(&d, a, &cx), "Wert");
        let a = put(&mut d, 2, 0, Field::GetVar { name: "k".into() });
        assert_eq!(eval(&d, a, &cx), "");
        let a = put(&mut d, 3, 2, Field::SetVar { name: "k".into(), value: "sichtbar".into(), show: true });
        assert_eq!(eval(&d, a, &cx), "sichtbar");
        // Eingabe, Platzhalter, Hidden
        let a = put(&mut d, 3, 0, Field::Input { hint: "Hinweis".into(), text: String::new() });
        assert_eq!(eval(&d, a, &cx), "Hinweis");
        let a = put(&mut d, 3, 0, Field::Input { hint: "Hinweis".into(), text: "Eingabe".into() });
        assert_eq!(eval(&d, a, &cx), "Eingabe");
        let a = put(&mut d, 3, 0, Field::Placeholder { hint: "Name".into() });
        assert_eq!(eval(&d, a, &cx), "<Name>");
        let a = put(&mut d, 3, 0, Field::Hidden { text: "geheim".into(), hidden: true });
        assert_eq!(eval(&d, a, &cx), "");
        let a = put(&mut d, 3, 0, Field::Hidden { text: "offen".into(), hidden: false });
        assert_eq!(eval(&d, a, &cx), "offen");
        let a = put(&mut d, 3, 0, Field::Formula { expr: "=1+2".into() });
        assert_eq!(eval(&d, a, &cx), table::formula_text(&d, a, "=1+2"));
    }

    #[test]
    fn felder_seriendruck_und_zitat() {
        let mut d = doc_with(vec![Para::with_text("Standard", "")]);
        d.merge = Some(MergeData { head: vec!["Name".into(), "Ort".into()], rows: vec![vec!["Anna".into(), "Köln".into()], vec!["Bob".into(), "Bonn".into()]] });
        d.sources.push(Source { id: 3, key: "Mül20".into(), author: "Anna Müller".into(), year: "2020".into(), title: "T".into(), ..Default::default() });
        d.sources.push(Source { id: 4, author: "Kern, Eva".into(), year: "2021".into(), title: "U".into(), ..Default::default() });
        let mut cx = cxt();
        let a = put(&mut d, 0, 0, Field::Merge { name: "ort".into() });
        assert_eq!(eval(&d, a, &cx), "«ort»");
        cx.merge_row = Some(1);
        assert_eq!(eval(&d, a, &cx), "Bonn");
        cx.merge_row = Some(7);
        assert_eq!(eval(&d, a, &cx), "«ort»");
        let a = put(&mut d, 0, 0, Field::Cite { source: 3 });
        assert_eq!(eval(&d, a, &cx), "[Mül20]");
        let a = put(&mut d, 0, 0, Field::Cite { source: 4 });
        assert_eq!(eval(&d, a, &cx), "(Kern 2021)");
        let a = put(&mut d, 0, 0, Field::Cite { source: 99 });
        assert_eq!(eval(&d, a, &cx), "(Quelle fehlt)");
    }

    /// Dokument mit Überschrift (Kennung 5), Beschriftung (Kennung 6) und Textmarke.
    fn ref_doc() -> Doc {
        let mut d = doc_with(vec![Para::with_text("Standard", "Vorn "), Para::with_text("Überschrift 1", "Ziel Kapitel"), Para::with_text("Abbildung", "Abbildung "), Para::with_text("Standard", "Am Ende ")]);
        d.set.outline_list = LIST_OUTLINE.into();
        d.para_mut(Pos::body(1, 0)).unwrap().id = 5;
        let cap = d.para_mut(Pos::body(2, 0)).unwrap();
        cap.id = 6;
        cap.insert_inline(10, Inline::Field(Field::Seq { cat: "Abbildung".into() }), &Attr::default());
        cap.insert(11, ": Haus", &Attr::default());
        let p = d.para_mut(Pos::body(3, 0)).unwrap();
        p.insert_inline(8, Inline::Bookmark("m".into()), &Attr::default());
        p.insert(9, "markiert", &Attr::default());
        p.insert_inline(17, Inline::BookmarkEnd("m".into()), &Attr::default());
        d
    }

    #[test]
    fn querverweise() {
        let mut d = ref_doc();
        let cx = cxt();
        let r = |t: RefTarget, s: RefShow| Field::Ref { target: t, show: s };
        // Überschrift
        let at = |d: &mut Doc, b: usize, f: Field| put(d, b, 0, f);
        let a = at(&mut d, 0, r(RefTarget::Para(5), RefShow::Page));
        assert_eq!(eval(&d, a, &cx), "7");
        let a = at(&mut d, 0, r(RefTarget::Para(9999), RefShow::Page));
        assert_eq!(eval(&d, a, &cx), "?");
        let a = at(&mut d, 0, r(RefTarget::Para(5), RefShow::Number));
        assert_eq!(eval(&d, a, &cx), "1");
        let a = at(&mut d, 0, r(RefTarget::Para(5), RefShow::Text));
        assert_eq!(eval(&d, a, &cx), "Ziel Kapitel");
        let a = at(&mut d, 0, r(RefTarget::Para(5), RefShow::AboveBelow));
        assert_eq!(eval(&d, a, &cx), "unten");
        // Beschriftung
        let a = at(&mut d, 0, r(RefTarget::Para(6), RefShow::Label));
        assert_eq!(eval(&d, a, &cx), "Abbildung 1");
        let a = at(&mut d, 0, r(RefTarget::Para(6), RefShow::Caption));
        assert_eq!(eval(&d, a, &cx), "Abbildung 1: Haus");
        let a = at(&mut d, 0, r(RefTarget::Para(6), RefShow::Number));
        assert_eq!(eval(&d, a, &cx), "1");
        // Textmarke
        let a = at(&mut d, 0, r(RefTarget::Bookmark("m".into()), RefShow::Text));
        assert_eq!(eval(&d, a, &cx), "markiert");
        let a = at(&mut d, 0, r(RefTarget::Bookmark("m".into()), RefShow::Caption));
        assert_eq!(eval(&d, a, &cx), "Am Ende markiert");
        let a = at(&mut d, 0, r(RefTarget::Bookmark("zz".into()), RefShow::Text));
        assert_eq!(eval(&d, a, &cx), "[Verweis fehlt]");
        // Note
        let st = d.new_story("Fußnote");
        let id = d.id();
        d.notes.insert(id, Note { story: st, ..Default::default() });
        d.para_mut(Pos::body(0, 0)).unwrap().insert_inline(0, Inline::Note(id), &Attr::default());
        let a = at(&mut d, 0, r(RefTarget::Note(id), RefShow::Text));
        assert_eq!(eval(&d, a, &cx), "1");
        // Verweis von weiter unten auf die Überschrift
        let a = at(&mut d, 3, r(RefTarget::Para(5), RefShow::AboveBelow));
        assert_eq!(eval(&d, a, &cx), "oben");
    }

    #[test]
    fn verweisschleife_stuerzt_nicht_ab() {
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        d.para_mut(Pos::body(0, 0)).unwrap().id = 1;
        let a = put(&mut d, 0, 0, Field::Ref { target: RefTarget::Para(1), show: RefShow::Text });
        let s = eval(&d, a, &cxt());
        assert!(s.contains('x'));
    }

    #[test]
    fn anzeigetext_absatz() {
        let mut d = ref_doc();
        let st = d.new_story("Fußnote");
        let id = d.id();
        d.notes.insert(id, Note { story: st, ..Default::default() });
        let p = d.para_mut(Pos::body(0, 0)).unwrap();
        p.insert_inline(5, Inline::Note(id), &Attr::default());
        p.insert_inline(6, Inline::Field(Field::PageNumber { offset: 0 }), &Attr::default());
        p.insert_inline(7, Inline::Bookmark("u".into()), &Attr::default());
        p.insert_inline(8, Inline::IndexMark { entry: "e".into(), key: String::new(), index: String::new(), level: 0 }, &Attr::default());
        p.insert_inline(9, Inline::Field(Field::SetVar { name: "v".into(), value: "1".into(), show: false }), &Attr::default());
        p.insert(10, " Ende", &Attr::default());
        let nums = Numbers::new(&d);
        assert_eq!(display_text(&d, &nums, BODY, 0), "Vorn 1? Ende");
        assert_eq!(display_text(&d, &nums, BODY, 2), "Abbildung 1: Haus");
        assert_eq!(display_text(&d, &nums, BODY, 99), "");
        // gelöschter Text fehlt
        let p = d.para_mut(Pos::body(3, 0)).unwrap();
        p.restyle(0, 3, &mut |a| a.del = 1);
        let nums = Numbers::new(&d);
        assert!(!display_text(&d, &nums, BODY, 3).starts_with("Am "));
    }

    #[test]
    fn felder_ersetzen_und_auflisten() {
        let mut d = doc_with(vec![Para::with_text("Standard", "ab")]);
        let a = put(&mut d, 0, 1, Field::PageCount);
        let b = put(&mut d, 0, 3, Field::Placeholder { hint: "h".into() });
        let all = fields_in_order(&d);
        assert_eq!(all, vec![(a, Field::PageCount), (b, Field::Placeholder { hint: "h".into() })]);
        assert!(set_field(&mut d, a, Field::PageNumber { offset: 2 }));
        assert!(!set_field(&mut d, Pos::body(0, 0), Field::PageCount));
        assert!(!set_field(&mut d, Pos::body(5, 0), Field::PageCount));
        field_to_text(&mut d, b, "Anna");
        field_to_text(&mut d, a, "7");
        field_to_text(&mut d, Pos::body(0, 0), "X");
        field_to_text(&mut d, Pos::new(77, 0, 0), "X");
        assert_eq!(d.para(Pos::body(0, 0)).unwrap().text(), "a7bAnna");
        assert!(fields_in_order(&d).is_empty());
        assert_eq!(field_name(&Field::Merge { name: "x".into() }), "Seriendruckfeld");
    }
}
