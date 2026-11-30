//! Dokumentvorlagen (Brief, Bericht, Lebenslauf …) und Titelseite.
//!
//! Die Vorlagen bestehen ausschließlich aus Formatvorlagen und dem Modell: Absatz-, Zeichen- und Listenvorlagen,
//! Tabellen mit Zell-Stories, Kopf-/Fußzeilen über die Seitenvorlage, Felder (Datum, Seitennummer, Platzhalter).

use super::index::insert_index;
use super::layout::Layout;
use super::model::*;
use super::props::*;
use super::style::*;

const CM: f32 = 28.3465;
/// Akzentfarbe der Vorlagen (dunkles Blau).
const ACCENT: u32 = 0xFF1F4E79;
const GRAY: u32 = 0xFF595959;

/// Vorlagen für neue Dokumente: (Name, Kurzbeschreibung).
pub const TEMPLATES: &[(&str, &str)] = &[
    ("Leeres Dokument", "Leere Seite mit den Standardvorlagen"),
    ("Brief (DIN 5008)", "Geschäftsbrief mit Anschriftenfeld nach DIN 5008"),
    ("Moderner Brief", "Schlichter Brief mit Briefkopf in Akzentfarbe"),
    ("Bericht", "Bericht mit nummerierten Kapiteln, Tabelle, Kopf- und Fußzeile"),
    ("Hausarbeit", "Titelseite, Inhaltsverzeichnis, Kapitel, Fußnote und Literaturverzeichnis"),
    ("Lebenslauf", "Tabellarischer Lebenslauf"),
    ("Protokoll", "Sitzungsprotokoll mit Tagesordnung, Beschlüssen und Aufgaben"),
    ("Rechnung", "Rechnung mit Positionen und berechneter Summe"),
    ("Einladung", "Einladung mit Rahmen und Eckdaten"),
    ("Bewerbung", "Bewerbungsanschreiben nach DIN 5008 mit Anlagenliste"),
    ("Fax", "Faxdeckblatt mit Empfänger, Absender und Vertraulichkeitshinweis"),
    ("Agenda", "Tagesordnung mit Ablauf, Zeiten und Verantwortlichen"),
];

// ---------------------------------------------------------------- Bausteine

fn r(t: &str) -> Run {
    Run::plain(t)
}
fn strong(t: &str) -> Run {
    Run::new(t, Attr { cs: "Stark betont".into(), ..Default::default() })
}
fn fld(f: Field) -> Run {
    Run::inline(Inline::Field(f), Attr::default())
}
fn ph(hint: &str) -> Run {
    fld(Field::Placeholder { hint: hint.into(), kind: Default::default() })
}
fn date_run(today: &str, fmt: &str) -> Run {
    fld(Field::Date { fixed: Some(today.into()), fmt: fmt.into() })
}
/// Name des Autors oder ein Platzhalter.
fn who(author: &str, hint: &str) -> Run {
    if author.trim().is_empty() {
        ph(hint)
    } else {
        r(author.trim())
    }
}
fn pr(style: &str, runs: Vec<Run>) -> Para {
    Para { style: style.into(), runs: if runs.is_empty() { vec![Run::default()] } else { runs }, ..Para::default() }
}
fn tx(style: &str, t: &str) -> Para {
    Para::with_text(style, t)
}
fn sb(mut p: Para, pt: f32) -> Para {
    p.p.space_before = Some(pt);
    p
}
fn sa(mut p: Para, pt: f32) -> Para {
    p.p.space_after = Some(pt);
    p
}
fn al(mut p: Para, a: Align) -> Para {
    p.p.align = Some(a);
    p
}
fn brk(mut p: Para) -> Para {
    p.p.break_before = Some(Break::Page);
    p
}
fn li(mut p: Para, list: &str, level: u8) -> Para {
    p.p.list = Some(list.into());
    p.level = level;
    p
}
fn blank() -> Para {
    Para::new("Standard")
}

fn base(author: &str, today: &str) -> Doc {
    let mut d = Doc::new();
    d.meta.author = author.trim().to_string();
    d.meta.created = today.to_string();
    d.meta.modified = today.to_string();
    d
}

fn pstyle(d: &mut Doc, name: &str, f: &dyn Fn(&mut ParaStyle)) {
    if let Some(s) = d.styles.para.iter_mut().find(|s| s.name == name) {
        f(s);
    }
}

fn add_style(d: &mut Doc, name: &str, parent: &str, next: &str, c: CharProps, p: ParaProps) {
    d.styles.para.retain(|s| s.name != name);
    d.styles.para.push(ParaStyle { name: name.into(), parent: parent.into(), next: next.into(), c, p, cat: StyleCat::Custom, user: true, hidden: false, auto_update: false, conds: Vec::new() });
}

fn page(d: &mut Doc, f: &dyn Fn(&mut PageProps)) {
    if let Some(ps) = d.styles.page_style_mut("Standard") {
        f(&mut ps.p);
    }
}

fn text_w(d: &Doc) -> f32 {
    d.styles.page_or_default("Standard").p.content_w()
}

/// Schrift und Größe der Standardvorlage setzen.
fn base_font(d: &mut Doc, font: &str, size: f32) {
    pstyle(d, "Standard", &|s| {
        s.c.font = Some(font.into());
        s.c.size = Some(size);
    });
}

/// Überschriften in Akzentfarbe mit Linie unter Überschrift 1.
fn accent_headings(d: &mut Doc) {
    pstyle(d, "Überschrift", &|s| s.c.color = Some(ACCENT));
}

/// Kopf- oder Fußzeilen-Story mit rechtem Tabulator am Textrand.
fn hf_story(d: &mut Doc, style: &str, runs: Vec<Run>, line: Option<(bool, u32)>) -> u32 {
    let w = text_w(d);
    let mut p = pr(style, runs);
    p.p.tabs = Some(vec![Tab { pos: w, kind: TabKind::Right, fill: None, dec: None }]);
    if let Some((top, color)) = line {
        let b = Border::solid(0.5, color);
        p.p.borders = Some(if top { Borders { t: b, pad: [0.0, 0.0, 3.0, 0.0], ..Default::default() } } else { Borders { b, pad: [0.0, 0.0, 0.0, 3.0], ..Default::default() } });
    }
    let id = d.id();
    d.stories.insert(id, Story::from_paras(vec![p]));
    id
}

fn set_footer(d: &mut Doc, runs: Vec<Run>, line: bool) {
    let id = hf_story(d, "Fußzeile", runs, line.then_some((true, 0xFF808080)));
    page(d, &|p| p.footer = HeaderFooter { on: true, story: id, ..HeaderFooter::default() });
}

fn set_header(d: &mut Doc, runs: Vec<Run>, line: bool) {
    let id = hf_story(d, "Kopfzeile", runs, line.then_some((false, 0xFF808080)));
    page(d, &|p| p.header = HeaderFooter { on: true, story: id, ..HeaderFooter::default() });
}

/// „Seite x von y“.
fn page_x_of_y() -> Vec<Run> {
    vec![r("Seite "), fld(Field::PageNumber { offset: 0 }), r(" von "), fld(Field::PageCount)]
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Keine Linien.
    Plain,
    /// Gitter, Kopfzeile farbig.
    Grid,
    /// Nur waagerechte Linien.
    Rules,
}

fn c(t: &str) -> Vec<Para> {
    vec![tx("Tabelleninhalt", t)]
}
fn cr(t: &str) -> Vec<Para> {
    vec![al(tx("Tabelleninhalt", t), Align::Right)]
}
fn cruns(runs: Vec<Run>) -> Vec<Para> {
    vec![pr("Tabelleninhalt", runs)]
}
/// Kopfzelle: fett, bei `Grid` weiß auf Akzentfarbe.
fn hc(t: &str, white: bool) -> Vec<Para> {
    let a = Attr { p: CharProps { color: if white { Some(0xFFFFFFFF) } else { None }, ..Default::default() }, ..Default::default() };
    vec![pr("Tabellenüberschrift", vec![Run::new(t, a)])]
}

/// Tabelle aus Zeilen von Zellen (je Zelle eine Liste von Absätzen); die erste Zeile ist auf Wunsch Überschrift.
fn mk_table(d: &mut Doc, widths: &[f32], rows: Vec<Vec<Vec<Para>>>, look: Look, header: bool) -> Table {
    let none = Border::NONE;
    let mut out = Vec::new();
    for (ri, row) in rows.into_iter().enumerate() {
        let mut cells = Vec::new();
        for paras in row {
            let story = d.id();
            d.stories.insert(story, Story::from_paras(paras));
            let head = header && ri == 0;
            let mut p = CellProps { pad: [4.0, 4.0, 3.0, 3.0], ..CellProps::default() };
            match look {
                Look::Plain => {
                    p.l = none;
                    p.r = none;
                    p.t = none;
                    p.b = none;
                }
                Look::Grid => {
                    let line = Border::solid(0.5, 0xFF8EA9DB);
                    (p.l, p.r, p.t, p.b) = (line, line, line, line);
                    if head {
                        p.bg = ACCENT;
                    }
                }
                Look::Rules => {
                    p.l = none;
                    p.r = none;
                    p.t = none;
                    p.b = if head { Border::solid(1.0, ACCENT) } else { Border::solid(0.5, 0xFFBFBFBF) };
                }
            }
            cells.push(Cell { story, p, ..Cell::default() });
        }
        out.push(Row { cells, no_split: true, ..Row::default() });
    }
    Table { p: TableProps { header_rows: header as u8, ..TableProps::default() }, cols: widths.to_vec(), rows: out, ..Table::default() }
}

fn finish(d: &mut Doc, blocks: Vec<Block>) {
    let mut st = Story { blocks };
    st.fix();
    d.stories.insert(BODY, st);
}

fn paras(v: Vec<Para>) -> Vec<Block> {
    v.into_iter().map(Block::para).collect()
}

/// Anschriftenfeld und Rahmen eines Briefs nach DIN 5008 (Seitenränder, Rücksendeangabe, Empfänger, Datum, Betreff, Anrede).
fn din_letter(d: &mut Doc, author: &str, today: &str, subject: Vec<Run>, body: Vec<Para>, tail: Vec<Para>) {
    page(d, &|p| {
        p.ml = 2.5 * CM;
        p.mr = 2.0 * CM;
        p.mt = 1.5 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(d, SERIF, 11.0);
    add_style(d, "Rücksendeangabe", "Standard", "Empfänger", CharProps { size: Some(8.0), underline: Some(LineKind::Single), ..Default::default() }, ParaProps { space_before: Some(34.0), space_after: Some(4.0), ..Default::default() });
    add_style(d, "Betreff", "Standard", "Textkörper", CharProps { bold: Some(true), ..Default::default() }, ParaProps { space_before: Some(22.0), space_after: Some(12.0), keep_next: Some(true), ..Default::default() });
    let mut v = vec![
        al(pr("Absender", vec![who(author, "Absender Name")]), Align::Right),
        al(pr("Absender", vec![ph("Straße Hausnummer")]), Align::Right),
        al(pr("Absender", vec![ph("PLZ Ort")]), Align::Right),
        pr("Rücksendeangabe", vec![who(author, "Absender Name"), r(" · "), ph("Straße Nr."), r(" · "), ph("PLZ Ort")]),
        pr("Empfänger", vec![ph("Firma oder Name des Empfängers")]),
        pr("Empfänger", vec![ph("Ansprechpartner / Abteilung")]),
        pr("Empfänger", vec![ph("Straße Hausnummer")]),
        pr("Empfänger", vec![ph("PLZ Ort")]),
        al(sb(pr("Standard", vec![ph("Ort"), r(", "), date_run(today, "T. MMMM JJJJ")]), 26.0), Align::Right),
        pr("Betreff", subject),
        sa(pr("Textkörper", vec![r("Sehr geehrte "), ph("Frau/Herr Nachname"), r(",")]), 8.0),
    ];
    v.extend(body);
    v.push(sb(tx("Grußformel", "Mit freundlichen Grüßen"), 8.0));
    v.push(sb(pr("Unterschrift", vec![who(author, "Vorname Nachname")]), 38.0));
    v.extend(tail);
    finish(d, paras(v));
}

// ---------------------------------------------------------------- Vorlagen

fn brief(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    din_letter(&mut d, author, today, vec![ph("Betreff")], vec![pr("Textkörper", vec![ph("Einleitung des Briefs")]), pr("Textkörper", vec![ph("Hauptteil")]), pr("Textkörper", vec![ph("Schluss und Bitte um Rückmeldung")])], vec![]);
    d
}

fn bewerbung(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    let body = vec![
        pr("Textkörper", vec![r("mit großem Interesse habe ich Ihre Stellenanzeige für die Position als "), ph("Stellenbezeichnung"), r(" gelesen. Gern möchte ich Sie von meinen Fähigkeiten überzeugen.")]),
        pr("Textkörper", vec![r("Derzeit bin ich "), ph("aktuelle Tätigkeit"), r(". Zu meinen Stärken zählen "), ph("Stärken und Erfahrungen"), r(".")]),
        pr("Textkörper", vec![r("Ich freue mich auf ein persönliches Gespräch. Ein möglicher Eintrittstermin ist "), ph("Datum"), r(".")]),
    ];
    let tail = vec![sb(tx("Standard", "Anlagen"), 18.0), li(tx("Standard", "Lebenslauf"), LIST_BULLET, 0), li(tx("Standard", "Zeugnisse"), LIST_BULLET, 0), li(tx("Standard", "Arbeitsproben und Zertifikate"), LIST_BULLET, 0)];
    din_letter(&mut d, author, today, vec![r("Bewerbung als "), ph("Stellenbezeichnung")], body, tail);
    d
}

fn moderner_brief(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    page(&mut d, &|p| {
        p.ml = 2.5 * CM;
        p.mr = 2.5 * CM;
        p.mt = 2.0 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(&mut d, SANS, 10.5);
    add_style(&mut d, "Briefkopf", "Standard", "Briefkopf Zeile", CharProps { size: Some(24.0), bold: Some(true), color: Some(ACCENT), ..Default::default() }, ParaProps { space_after: Some(2.0), ..Default::default() });
    add_style(&mut d, "Briefkopf Zeile", "Standard", "Standard", CharProps { size: Some(9.0), color: Some(GRAY), ..Default::default() }, ParaProps { space_after: Some(30.0), borders: Some(Borders { b: Border::solid(1.5, ACCENT), pad: [0.0, 0.0, 0.0, 6.0], ..Default::default() }), ..Default::default() });
    add_style(&mut d, "Betreff", "Standard", "Textkörper", CharProps { bold: Some(true), size: Some(12.0), color: Some(ACCENT), ..Default::default() }, ParaProps { space_before: Some(26.0), space_after: Some(12.0), keep_next: Some(true), ..Default::default() });
    let v = vec![
        pr("Briefkopf", vec![who(author, "Vorname Nachname")]),
        pr("Briefkopf Zeile", vec![ph("Straße Hausnummer"), r("  ·  "), ph("PLZ Ort"), r("  ·  "), ph("Telefon"), r("  ·  "), ph("E-Mail")]),
        pr("Empfänger", vec![ph("Name des Empfängers")]),
        pr("Empfänger", vec![ph("Firma")]),
        pr("Empfänger", vec![ph("Straße Hausnummer")]),
        pr("Empfänger", vec![ph("PLZ Ort")]),
        al(sb(pr("Standard", vec![date_run(today, "T. MMMM JJJJ")]), 20.0), Align::Right),
        pr("Betreff", vec![ph("Betreff")]),
        sa(pr("Textkörper", vec![r("Guten Tag "), ph("Frau/Herr Nachname"), r(",")]), 8.0),
        pr("Textkörper", vec![ph("Einleitung")]),
        pr("Textkörper", vec![ph("Hauptteil")]),
        pr("Textkörper", vec![ph("Schluss")]),
        sb(tx("Grußformel", "Freundliche Grüße"), 8.0),
        sb(pr("Unterschrift", vec![who(author, "Vorname Nachname")]), 34.0),
    ];
    finish(&mut d, paras(v));
    set_footer(&mut d, vec![r("\t")].into_iter().chain(page_x_of_y()).collect(), false);
    d
}

fn bericht(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Titel des Berichts".into();
    d.set.outline_list = LIST_OUTLINE.into();
    base_font(&mut d, SANS, 11.0);
    accent_headings(&mut d);
    pstyle(&mut d, "Textkörper", &|s| s.p.align = Some(Align::Left));
    pstyle(&mut d, "Titel", &|s| s.p.align = Some(Align::Left));
    pstyle(&mut d, "Untertitel", &|s| {
        s.p.align = Some(Align::Left);
        s.c.color = Some(GRAY);
    });
    let w = text_w(&d);
    let table = mk_table(
        &mut d,
        &[w * 0.5, w * 0.25, w * 0.25],
        vec![
            vec![hc("Kennzahl", true), hc("Ist", true), hc("Ziel", true)],
            vec![c("Umsatz"), cr("0"), cr("0")],
            vec![c("Kosten"), cr("0"), cr("0")],
            vec![c("Zufriedenheit"), cr("0 %"), cr("0 %")],
        ],
        Look::Grid,
        true,
    );
    let mut caption = pr("Tabelle", vec![r("Tabelle "), fld(Field::Seq { cat: "Tabelle".into() }), r(": Übersicht der Kennzahlen")]);
    caption.p.keep_next = None;
    let mut blocks = paras(vec![
        tx("Titel", "Titel des Berichts"),
        pr("Untertitel", vec![r("Untertitel oder Anlass")]),
        sa(pr("Standard", vec![who(author, "Autor"), r(" · "), date_run(today, "T. MMMM JJJJ")]), 14.0),
        tx("Überschrift 1", "Zusammenfassung"),
        pr("Textkörper", vec![ph("Das Wichtigste in drei bis fünf Sätzen")]),
        tx("Überschrift 1", "Ausgangslage"),
        pr("Textkörper", vec![ph("Anlass, Auftrag und Hintergrund")]),
        tx("Überschrift 1", "Ergebnisse"),
        tx("Überschrift 2", "Kennzahlen"),
        pr("Textkörper", vec![r("Die wichtigsten Kennzahlen im Überblick:")]),
    ]);
    blocks.push(Block::table(table));
    blocks.extend(paras(vec![
        caption,
        tx("Überschrift 2", "Bewertung"),
        pr("Textkörper", vec![ph("Einordnung der Ergebnisse")]),
        tx("Überschrift 1", "Empfehlungen"),
        li(pr("Liste", vec![ph("Erste Empfehlung")]), LIST_BULLET, 0),
        li(pr("Liste", vec![ph("Zweite Empfehlung")]), LIST_BULLET, 0),
        li(pr("Liste", vec![ph("Dritte Empfehlung")]), LIST_BULLET, 0),
        tx("Überschrift 1", "Nächste Schritte"),
        li(pr("Liste", vec![ph("Maßnahme, Verantwortliche, Termin")]), LIST_NUMBER, 0),
    ]));
    finish(&mut d, blocks);
    set_header(&mut d, vec![fld(Field::Info(Info::Title)), r("\t"), date_run(today, "T. MMMM JJJJ")], true);
    set_footer(&mut d, vec![who(author, "Autor"), r("\t")].into_iter().chain(page_x_of_y()).collect(), true);
    d
}

fn hausarbeit(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Titel der Arbeit".into();
    d.set.outline_list = LIST_OUTLINE.into();
    page(&mut d, &|p| {
        p.ml = 3.0 * CM;
        p.mr = 2.5 * CM;
        p.mt = 2.5 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(&mut d, SERIF, 12.0);
    pstyle(&mut d, "Textkörper", &|s| {
        s.p.line_spacing = Some(LineSpacing::Prop(1.5));
        s.p.align = Some(Align::Justify);
        s.p.space_after = Some(6.0);
    });
    pstyle(&mut d, "Überschrift", &|s| s.c.font = Some(SERIF.into()));
    pstyle(&mut d, "Fußnote", &|s| s.p.align = Some(Align::Justify));
    let sid = d.id();
    d.sources.push(Source { id: sid, key: "Mül20".into(), kind: "Buch".into(), author: "Müller, Anna".into(), title: "Titel des Buches".into(), year: "2020".into(), publisher: "Verlag".into(), place: "Berlin".into(), ..Default::default() });
    let src = d.sources[0].id;
    let note_story = d.new_story("Fußnote");
    if let Some(p) = d.story_mut(note_story).para_mut(0) {
        p.insert(0, "Hier steht der Text der Fußnote, zum Beispiel eine Anmerkung oder ein Seitenverweis.", &Attr::default());
    }
    let nid = d.id();
    d.notes.insert(nid, Note { end: false, story: note_story, label: String::new() });
    let intro = pr("Textkörper", vec![r("In dieser Arbeit wird die folgende Fragestellung untersucht: "), ph("Fragestellung"), r(". Der Forschungsstand wird bei "), fld(Field::Cite { source: src }), Run::inline(Inline::Note(nid), Attr { cs: "Fußnotenanker".into(), ..Default::default() }), r(" zusammengefasst.")]);
    let v = vec![
        blank(),
        brk(tx("Überschrift 1", "Einleitung")),
        intro,
        pr("Textkörper", vec![ph("Aufbau der Arbeit")]),
        tx("Überschrift 1", "Hauptteil"),
        tx("Überschrift 2", "Theoretischer Rahmen"),
        pr("Textkörper", vec![ph("Begriffe und Theorie")]),
        tx("Überschrift 2", "Methodik"),
        pr("Textkörper", vec![ph("Vorgehen und Daten")]),
        tx("Überschrift 2", "Ergebnisse"),
        pr("Textkörper", vec![ph("Darstellung der Ergebnisse")]),
        brk(tx("Überschrift 1", "Fazit")),
        pr("Textkörper", vec![ph("Zusammenfassung und Ausblick")]),
        blank(),
    ];
    finish(&mut d, paras(v));
    let (footer_w, id) = (text_w(&d), d.id());
    let mut fp = pr("Fußzeile", vec![r("\t"), fld(Field::PageNumber { offset: 0 })]);
    fp.p.tabs = Some(vec![Tab { pos: footer_w, kind: TabKind::Right, fill: None, dec: None }]);
    d.stories.insert(id, Story::from_paras(vec![fp]));
    page(&mut d, &|p| p.footer = HeaderFooter { on: true, story: id, ..HeaderFooter::default() });
    // Inhaltsverzeichnis zwischen Titelseite und Einleitung: zunächst ohne Seitenzahlen
    let lay = Layout::default();
    let toc = insert_index(&mut d, Pos::body(1, 0), IndexDef { levels: 3, page_numbers: false, ..IndexDef::default() }, &lay);
    if let Some(def) = d.sections.get_mut(&toc).and_then(|s| s.index.as_mut()) {
        def.page_numbers = true;
    }
    // Literaturverzeichnis am Ende
    let end = d.end(BODY);
    insert_index(&mut d, end, IndexDef { kind: IndexKind::Bibliography, title: "Literaturverzeichnis".into(), links: false, page_numbers: false, ..IndexDef::default() }, &lay);
    title_page(&mut d, "Titel der Arbeit", "Untertitel · Seminar · Semester", author, today, true);
    d
}

fn lebenslauf(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    page(&mut d, &|p| {
        p.ml = 2.2 * CM;
        p.mr = 2.2 * CM;
        p.mt = 2.0 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(&mut d, SANS, 10.5);
    accent_headings(&mut d);
    pstyle(&mut d, "Titel", &|s| {
        s.p.align = Some(Align::Left);
        s.c.color = Some(ACCENT);
    });
    pstyle(&mut d, "Überschrift 2", &|s| {
        s.p.borders = Some(Borders { b: Border::solid(0.75, ACCENT), pad: [0.0, 0.0, 0.0, 2.0], ..Default::default() });
        s.p.space_before = Some(14.0);
        s.p.space_after = Some(6.0);
    });
    let w = text_w(&d);
    let widths = [w * 0.26, w * 0.74];
    let entry = |when: &str, what: &str, who_: &str, more: &str| -> Vec<Vec<Para>> { vec![c(when), vec![pr("Tabelleninhalt", vec![strong(what)]), tx("Tabelleninhalt", who_), pr("Tabelleninhalt", vec![ph(more)])]] };
    let work = mk_table(&mut d, &widths, vec![entry("seit 01/2024", "Position", "Firma, Ort", "Aufgaben und Erfolge"), entry("2020 – 2023", "Position", "Firma, Ort", "Aufgaben und Erfolge")], Look::Plain, false);
    let edu = mk_table(&mut d, &widths, vec![entry("2016 – 2020", "Abschluss, Studiengang", "Hochschule, Ort", "Schwerpunkte, Abschlussnote"), entry("2008 – 2016", "Abitur", "Schule, Ort", "Note")], Look::Plain, false);
    let skills = mk_table(&mut d, &widths, vec![vec![c("Sprachen"), cruns(vec![r("Deutsch (Muttersprache), Englisch ("), ph("Niveau"), r(")")])], vec![c("EDV"), cruns(vec![ph("Programme und Kenntnisse")])], vec![c("Interessen"), cruns(vec![ph("Hobbys und Ehrenämter")])]], Look::Plain, false);
    let mut blocks = paras(vec![pr("Titel", vec![who(author, "Vorname Nachname")]), pr("Standard", vec![ph("Straße Hausnummer, PLZ Ort"), r("  ·  "), ph("Telefon"), r("  ·  "), ph("E-Mail")]), sa(pr("Standard", vec![r("Geboren am "), ph("Datum"), r(" in "), ph("Ort")]), 4.0), tx("Überschrift 2", "Berufserfahrung")]);
    blocks.push(Block::table(work));
    blocks.push(Block::para(tx("Überschrift 2", "Ausbildung")));
    blocks.push(Block::table(edu));
    blocks.push(Block::para(tx("Überschrift 2", "Kenntnisse")));
    blocks.push(Block::table(skills));
    blocks.extend(paras(vec![sb(pr("Standard", vec![ph("Ort"), r(", "), date_run(today, "T. MMMM JJJJ")]), 28.0), sb(pr("Unterschrift", vec![who(author, "Vorname Nachname")]), 24.0)]));
    finish(&mut d, blocks);
    d
}

fn protokoll(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Protokoll".into();
    base_font(&mut d, SANS, 10.5);
    accent_headings(&mut d);
    pstyle(&mut d, "Titel", &|s| s.p.align = Some(Align::Left));
    pstyle(&mut d, "Untertitel", &|s| {
        s.p.align = Some(Align::Left);
        s.c.color = Some(GRAY);
    });
    let w = text_w(&d);
    let info = mk_table(
        &mut d,
        &[w * 0.25, w * 0.75],
        vec![
            vec![cruns(vec![strong("Datum")]), cruns(vec![date_run(today, "NNNN, T. MMMM JJJJ")])],
            vec![cruns(vec![strong("Zeit")]), cruns(vec![ph("Beginn"), r(" – "), ph("Ende")])],
            vec![cruns(vec![strong("Ort")]), cruns(vec![ph("Ort / Raum")])],
            vec![cruns(vec![strong("Leitung")]), cruns(vec![ph("Name")])],
            vec![cruns(vec![strong("Protokoll")]), cruns(vec![who(author, "Name")])],
            vec![cruns(vec![strong("Anwesend")]), cruns(vec![ph("Teilnehmende")])],
            vec![cruns(vec![strong("Entschuldigt")]), cruns(vec![ph("Abwesende")])],
        ],
        Look::Rules,
        false,
    );
    let tasks = mk_table(
        &mut d,
        &[w * 0.5, w * 0.28, w * 0.22],
        vec![
            vec![hc("Aufgabe", true), hc("Verantwortlich", true), hc("Bis", true)],
            vec![cruns(vec![ph("Aufgabe")]), cruns(vec![ph("Name")]), cruns(vec![ph("Datum")])],
            vec![cruns(vec![ph("Aufgabe")]), cruns(vec![ph("Name")]), cruns(vec![ph("Datum")])],
            vec![c(""), c(""), c("")],
        ],
        Look::Grid,
        true,
    );
    let mut blocks = paras(vec![tx("Titel", "Protokoll"), pr("Untertitel", vec![ph("Sitzung oder Anlass")])]);
    blocks.push(Block::table(info));
    blocks.extend(paras(vec![
        tx("Überschrift 2", "Tagesordnung"),
        li(pr("Liste", vec![ph("Begrüßung und Feststellung der Beschlussfähigkeit")]), LIST_NUMBER, 0),
        li(pr("Liste", vec![ph("Genehmigung des letzten Protokolls")]), LIST_NUMBER, 0),
        li(pr("Liste", vec![ph("Thema")]), LIST_NUMBER, 0),
        li(pr("Liste", vec![r("Verschiedenes")]), LIST_NUMBER, 0),
        tx("Überschrift 2", "Ergebnisse und Beschlüsse"),
        li(pr("Liste", vec![ph("Beschluss oder Ergebnis")]), LIST_BULLET, 0),
        li(pr("Liste", vec![ph("Beschluss oder Ergebnis")]), LIST_BULLET, 0),
        tx("Überschrift 2", "Aufgaben"),
    ]));
    blocks.push(Block::table(tasks));
    blocks.extend(paras(vec![sb(pr("Standard", vec![strong("Nächster Termin: "), ph("Datum und Ort")]), 14.0)]));
    finish(&mut d, blocks);
    set_footer(&mut d, vec![who(author, "Protokollführung"), r("\t")].into_iter().chain(page_x_of_y()).collect(), true);
    d
}

fn rechnung(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Rechnung".into();
    page(&mut d, &|p| {
        p.ml = 2.5 * CM;
        p.mr = 2.0 * CM;
        p.mt = 2.0 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(&mut d, SANS, 10.0);
    pstyle(&mut d, "Titel", &|s| {
        s.p.align = Some(Align::Left);
        s.c.color = Some(ACCENT);
        s.c.size = Some(24.0);
    });
    let w = text_w(&d);
    let info = mk_table(
        &mut d,
        &[w * 0.3, w * 0.7],
        vec![
            vec![cruns(vec![strong("Rechnungsnummer")]), cruns(vec![ph("Nummer")])],
            vec![cruns(vec![strong("Rechnungsdatum")]), cruns(vec![date_run(today, "TT.MM.JJJJ")])],
            vec![cruns(vec![strong("Kundennummer")]), cruns(vec![ph("Nummer")])],
            vec![cruns(vec![strong("Leistungszeitraum")]), cruns(vec![ph("von – bis")])],
        ],
        Look::Plain,
        false,
    );
    // Spalten: Pos., Beschreibung, Menge, Einzelpreis, Betrag; Zeile 0 = Kopf, 1–2 Positionen, 3–5 Summen
    let f = |e: &str| vec![al(pr("Tabelleninhalt", vec![fld(Field::Formula { expr: e.into(), fmt: String::new() })]), Align::Right)];
    let items = mk_table(
        &mut d,
        &[w * 0.08, w * 0.42, w * 0.12, w * 0.19, w * 0.19],
        vec![
            vec![hc("Pos.", true), hc("Beschreibung", true), hc("Menge", true), hc("Einzelpreis", true), hc("Betrag", true)],
            vec![c("1"), cruns(vec![ph("Leistung oder Artikel")]), cr("1"), cr("0,00"), cr("0,00")],
            vec![c("2"), cruns(vec![ph("Leistung oder Artikel")]), cr("1"), cr("0,00"), cr("0,00")],
            vec![c(""), c(""), c(""), cr("Nettobetrag"), f("=sum(<E2:E3>)")],
            vec![c(""), c(""), c(""), cr("19 % MwSt."), f("=<E4>*0,19")],
            vec![c(""), c(""), c(""), vec![al(pr("Tabelleninhalt", vec![strong("Gesamtbetrag")]), Align::Right)], f("=<E4>+<E5>")],
        ],
        Look::Rules,
        true,
    );
    let mut blocks = paras(vec![
        al(pr("Absender", vec![who(author, "Absender Name"), r(" · "), ph("Straße Nr."), r(" · "), ph("PLZ Ort")]), Align::Right),
        sb(pr("Empfänger", vec![ph("Kunde / Firma")]), 40.0),
        pr("Empfänger", vec![ph("Straße Hausnummer")]),
        pr("Empfänger", vec![ph("PLZ Ort")]),
        sb(tx("Titel", "Rechnung"), 30.0),
    ]);
    blocks.push(Block::table(info));
    blocks.push(Block::para(sb(tx("Standard", ""), 10.0)));
    blocks.push(Block::table(items));
    blocks.extend(paras(vec![
        sb(tx("Standard", "Bitte überweisen Sie den Gesamtbetrag innerhalb von 14 Tagen ohne Abzug."), 16.0),
        pr("Standard", vec![r("Bankverbindung: "), ph("IBAN"), r(", "), ph("Bank")]),
        sb(tx("Standard", "Vielen Dank für Ihren Auftrag!"), 10.0),
    ]));
    finish(&mut d, blocks);
    set_footer(&mut d, vec![who(author, "Absender"), r("\t")].into_iter().chain(page_x_of_y()).collect(), true);
    d
}

fn einladung(author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Einladung".into();
    page(&mut d, &|p| {
        p.ml = 3.0 * CM;
        p.mr = 3.0 * CM;
        p.mt = 3.0 * CM;
        p.mb = 3.0 * CM;
        p.borders = Borders::all(Border::solid(2.0, ACCENT), 14.0);
    });
    base_font(&mut d, SERIF, 13.0);
    accent_headings(&mut d);
    pstyle(&mut d, "Titel", &|s| {
        s.c.size = Some(36.0);
        s.c.color = Some(ACCENT);
    });
    let w = text_w(&d);
    let details = mk_table(
        &mut d,
        &[w * 0.3, w * 0.7],
        vec![
            vec![cruns(vec![strong("Wann")]), cruns(vec![ph("Wochentag, Datum"), r(", "), ph("Uhrzeit")])],
            vec![cruns(vec![strong("Wo")]), cruns(vec![ph("Ort und Adresse")])],
            vec![cruns(vec![strong("Programm")]), cruns(vec![ph("Ablauf in Stichworten")])],
            vec![cruns(vec![strong("Bitte mitbringen")]), cruns(vec![ph("Hinweise")])],
        ],
        Look::Rules,
        false,
    );
    let mut blocks = paras(vec![
        sb(al(tx("Titel", "Einladung"), Align::Center), 40.0),
        pr("Untertitel", vec![r("zu "), ph("Anlass der Feier oder Veranstaltung")]),
        al(sb(pr("Textkörper", vec![r("Liebe "), ph("Anrede"), r(",")]), 40.0), Align::Center),
        al(pr("Textkörper", vec![r("wir laden Sie herzlich ein und freuen uns auf Ihr Kommen.")]), Align::Center),
        blank(),
    ]);
    blocks.push(Block::table(details));
    blocks.extend(paras(vec![
        al(sb(pr("Textkörper", vec![r("Wir bitten um Rückmeldung bis zum "), ph("Datum"), r(" an "), ph("Name, Telefon oder E-Mail"), r(".")]), 30.0), Align::Center),
        al(sb(pr("Textkörper", vec![r("Herzliche Grüße")]), 20.0), Align::Center),
        al(pr("Textkörper", vec![who(author, "Gastgeber")]), Align::Center),
        al(sb(pr("Standard", vec![r("Einladung vom "), date_run(today, "T. MMMM JJJJ")]), 24.0), Align::Center),
    ]));
    finish(&mut d, blocks);
    d
}

/// Neues Dokument aus einer Vorlage (Namen siehe [`TEMPLATES`]); unbekannte Namen ergeben ein leeres Dokument.
/// `author` und `today` („JJJJ-MM-TT“) füllen Dokumenteigenschaften, Unterschrift und Datumsfelder.
pub fn template(name: &str, author: &str, today: &str) -> Doc {
    let mut d = match name {
        "Brief (DIN 5008)" => brief(author, today),
        "Moderner Brief" => moderner_brief(author, today),
        "Bericht" => bericht(author, today),
        "Hausarbeit" => hausarbeit(author, today),
        "Lebenslauf" => lebenslauf(author, today),
        "Protokoll" => protokoll(author, today),
        "Rechnung" => rechnung(author, today),
        "Einladung" => einladung(author, today),
        "Bewerbung" => bewerbung(author, today),
        "Fax" => fax(author, today),
        "Agenda" => agenda(author, today),
        _ => base(author, today),
    };
    d.repair();
    d
}

/// Fügt vorn eine Titelseite ein (Format ▸ Titelseite): Seitenvorlage „Erste Seite“ für die erste Seite; der bisherige
/// Anfang beginnt danach mit Seitenumbruch auf „Standard“ und auf Wunsch mit Seitennummer 1.
pub fn title_page(doc: &mut Doc, title: &str, subtitle: &str, author: &str, date: &str, restart_numbering: bool) {
    // Seitenvorlage „Erste Seite“ mit den Rändern von „Standard“, ohne Kopf-/Fußzeile
    let stdp = doc.styles.page_or_default("Standard").p;
    let mut first = doc.styles.page_style("Erste Seite").cloned().unwrap_or_else(|| PageStyle { name: "Erste Seite".into(), next: "Standard".into(), ..Default::default() });
    first.next = "Standard".into();
    first.p = PageProps { header: HeaderFooter::default(), footer: HeaderFooter::default(), layout: PageLayout::Both, ..stdp };
    match doc.styles.page_style_mut("Erste Seite") {
        Some(ps) => *ps = first,
        None => doc.styles.page.push(first),
    }
    doc.set.first_page_style = "Erste Seite".into();
    if doc.meta.title.is_empty() {
        doc.meta.title = title.to_string();
    }
    if doc.meta.author.is_empty() {
        doc.meta.author = author.to_string();
    }
    // bisheriger Anfang: Seitenumbruch auf „Standard“
    let mut insert_blank = false;
    let body = doc.story_mut(BODY);
    match body.blocks.first_mut() {
        Some(Block::Para(p)) => {
            let p = std::sync::Arc::make_mut(p);
            p.p.break_before = Some(Break::Page);
            p.p.page_style = Some("Standard".into());
            if restart_numbering {
                p.p.page_number = Some(1);
            }
        }
        Some(Block::Table(t)) => {
            if restart_numbering {
                insert_blank = true;
            } else {
                let t = std::sync::Arc::make_mut(t);
                t.p.break_before = Break::Page;
                t.p.page_style = "Standard".into();
            }
        }
        None => {}
    }
    let mut front: Vec<Para> = Vec::new();
    if insert_blank {
        let mut p = Para::default();
        p.p.break_before = Some(Break::Page);
        p.p.page_style = Some("Standard".into());
        p.p.page_number = Some(1);
        front.push(p);
    }
    let mut v = Vec::new();
    v.push(sb(tx("Titel", title), 170.0));
    if !subtitle.trim().is_empty() {
        v.push(tx("Untertitel", subtitle));
    }
    if !author.trim().is_empty() {
        v.push(al(sb(tx("Standard", author), 90.0), Align::Center));
    }
    if !date.trim().is_empty() {
        v.push(al(sb(tx("Standard", date), 6.0), Align::Center));
    }
    let body = doc.story_mut(BODY);
    let n = v.len();
    body.blocks.splice(0..0, v.into_iter().map(Block::para));
    if !front.is_empty() {
        body.blocks.splice(n..n, front.into_iter().map(Block::para));
    }
    body.fix();
}

// ---------------------------------------------------------------- Fax, Agenda, Brief-Assistent, Visitenkarten

/// Wert oder – wenn leer – ein Platzhalter.
fn val(v: &str, hint: &str) -> Run {
    if v.trim().is_empty() {
        ph(hint)
    } else {
        r(v.trim())
    }
}

/// Eingaben des Fax-Assistenten (leer = Platzhalter im Dokument).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaxOpts {
    pub recipient: String,
    pub fax_no: String,
    pub sender: String,
    pub phone: String,
    pub pages: String,
    pub subject: String,
    pub message: String,
}

/// Eingaben des Agenda-Assistenten; `items`: ein Punkt je Zeile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgendaOpts {
    pub title: String,
    pub place: String,
    pub host: String,
    pub from: String,
    pub to: String,
    pub attendees: String,
    pub items: String,
}

fn fax(author: &str, today: &str) -> Doc {
    fax_with(&FaxOpts::default(), author, today)
}

fn agenda(author: &str, today: &str) -> Doc {
    agenda_with(&AgendaOpts::default(), author, today)
}

/// Faxdeckblatt mit den Eingaben des Assistenten.
pub fn fax_with(o: &FaxOpts, author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Fax".into();
    base_font(&mut d, SANS, 11.0);
    accent_headings(&mut d);
    pstyle(&mut d, "Titel", &|s| {
        s.c.size = Some(30.0);
        s.c.color = Some(ACCENT);
        s.p.align = Some(Align::Left);
    });
    let w = text_w(&d);
    let head = mk_table(
        &mut d,
        &[w * 0.2, w * 0.8],
        vec![
            vec![cruns(vec![strong("An")]), cruns(vec![val(&o.recipient, "Empfänger")])],
            vec![cruns(vec![strong("Faxnummer")]), cruns(vec![val(&o.fax_no, "Faxnummer des Empfängers")])],
            vec![cruns(vec![strong("Von")]), cruns(vec![if o.sender.trim().is_empty() { who(author, "Absender") } else { r(o.sender.trim()) }])],
            vec![cruns(vec![strong("Telefon, Fax")]), cruns(vec![val(&o.phone, "Telefon und Faxnummer des Absenders")])],
            vec![cruns(vec![strong("Datum")]), cruns(vec![date_run(today, "T. MMMM JJJJ")])],
            vec![cruns(vec![strong("Seiten")]), cruns(vec![val(&o.pages, "Anzahl der Seiten einschließlich Deckblatt")])],
            vec![cruns(vec![strong("Betreff")]), cruns(vec![val(&o.subject, "Betreff")])],
        ],
        Look::Rules,
        false,
    );
    let mut blocks = paras(vec![sb(tx("Titel", "Fax"), 10.0)]);
    blocks.push(Block::table(head));
    blocks.extend(paras(vec![
        sb(tx("Überschrift 2", "Mitteilung"), 16.0),
        pr("Textkörper", vec![val(&o.message, "Text der Mitteilung")]),
        sb(pr("Standard", vec![strong("Vertraulichkeitshinweis: "), r("Diese Sendung ist nur für den genannten Empfänger bestimmt. Sollte sie Sie irrtümlich erreicht haben, informieren Sie uns bitte und vernichten Sie sie.")]), 40.0),
    ]));
    finish(&mut d, blocks);
    d
}

/// Tagesordnung mit den Eingaben des Assistenten.
pub fn agenda_with(o: &AgendaOpts, author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = "Agenda".into();
    base_font(&mut d, SANS, 11.0);
    accent_headings(&mut d);
    pstyle(&mut d, "Titel", &|s| {
        s.c.color = Some(ACCENT);
        s.p.align = Some(Align::Left);
    });
    pstyle(&mut d, "Untertitel", &|s| {
        s.p.align = Some(Align::Left);
        s.c.color = Some(GRAY);
    });
    let w = text_w(&d);
    let info = mk_table(
        &mut d,
        &[w * 0.2, w * 0.8],
        vec![
            vec![cruns(vec![strong("Datum")]), cruns(vec![date_run(today, "NNNN, T. MMMM JJJJ")])],
            vec![cruns(vec![strong("Zeit")]), cruns(vec![val(&o.from, "Beginn"), r(" – "), val(&o.to, "Ende")])],
            vec![cruns(vec![strong("Ort")]), cruns(vec![val(&o.place, "Ort / Raum")])],
            vec![cruns(vec![strong("Einladung durch")]), cruns(vec![if o.host.trim().is_empty() { who(author, "Name") } else { r(o.host.trim()) }])],
        ],
        Look::Rules,
        false,
    );
    // Punkte: „Zeit; Thema; Verantwortlich; Minuten“ je Zeile (fehlende Teile bleiben Platzhalter)
    let mut rows = vec![vec![hc("Zeit", true), hc("Thema", true), hc("Verantwortlich", true), hc("Dauer", true)]];
    let lines: Vec<&str> = o.items.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        rows.push(vec![cruns(vec![ph("Uhrzeit")]), cruns(vec![r("Begrüßung")]), cruns(vec![ph("Name")]), cruns(vec![ph("Min.")])]);
        rows.push(vec![cruns(vec![ph("Uhrzeit")]), cruns(vec![ph("Thema")]), cruns(vec![ph("Name")]), cruns(vec![ph("Min.")])]);
        rows.push(vec![cruns(vec![ph("Uhrzeit")]), cruns(vec![ph("Thema")]), cruns(vec![ph("Name")]), cruns(vec![ph("Min.")])]);
        rows.push(vec![cruns(vec![ph("Uhrzeit")]), cruns(vec![r("Verschiedenes und nächster Termin")]), cruns(vec![ph("Name")]), cruns(vec![ph("Min.")])]);
    } else {
        for l in lines.iter().take(60) {
            let p: Vec<&str> = l.split(';').map(str::trim).collect();
            let (zeit, thema, wer, min) = if p.len() == 1 { ("", p[0], "", "") } else { (p[0], p.get(1).copied().unwrap_or(""), p.get(2).copied().unwrap_or(""), p.get(3).copied().unwrap_or("")) };
            rows.push(vec![cruns(vec![val(zeit, "Uhrzeit")]), cruns(vec![val(thema, "Thema")]), cruns(vec![val(wer, "Name")]), cruns(vec![val(min, "Min.")])]);
        }
    }
    let items = mk_table(&mut d, &[w * 0.14, w * 0.5, w * 0.2, w * 0.16], rows, Look::Grid, true);
    let mut blocks = paras(vec![tx("Titel", "Agenda"), pr("Untertitel", vec![val(&o.title, "Sitzung oder Veranstaltung")])]);
    blocks.push(Block::table(info));
    blocks.extend(paras(vec![sb(tx("Überschrift 2", "Ablauf"), 12.0)]));
    blocks.push(Block::table(items));
    let att: Vec<&str> = o.attendees.lines().map(str::trim).filter(|l| !l.is_empty()).take(60).collect();
    if !att.is_empty() {
        let mut v = vec![sb(tx("Überschrift 2", "Teilnehmer"), 12.0)];
        v.extend(att.iter().map(|a| li(pr("Liste", vec![r(a)]), LIST_BULLET, 0)));
        blocks.extend(paras(v));
    }
    blocks.extend(paras(vec![sb(tx("Überschrift 2", "Vorbereitung"), 12.0), li(pr("Liste", vec![ph("Unterlagen, die mitzubringen sind")]), LIST_BULLET, 0)]));
    finish(&mut d, blocks);
    set_footer(&mut d, vec![who(author, "Einladende Stelle"), r("\t")].into_iter().chain(page_x_of_y()).collect(), true);
    d
}

/// Eingaben des Brief-Assistenten (alles Text; mehrzeilige Felder mit Zeilenumbruch).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LetterOpts {
    /// Briefkopf (Firma oder Name, groß oben); leer = keiner.
    pub logo: String,
    /// Absender, eine Zeile je Anschriftzeile.
    pub sender: String,
    pub recipient: String,
    pub place: String,
    pub subject: String,
    pub salutation: String,
    pub closing: String,
    pub signature: String,
    /// Fußzeile (z. B. Bankverbindung); leer = keine.
    pub footer: String,
}

impl LetterOpts {
    /// Vorbelegung aus dem Namen des Autors.
    pub fn new(author: &str) -> LetterOpts {
        LetterOpts { salutation: "Sehr geehrte Damen und Herren,".into(), closing: "Mit freundlichen Grüßen".into(), signature: author.trim().to_string(), ..Default::default() }
    }
}

/// Geschäftsbrief nach DIN 5008 aus den Eingaben des Assistenten. Leere Felder werden zu Platzhaltern.
pub fn letter(o: &LetterOpts, author: &str, today: &str) -> Doc {
    let mut d = base(author, today);
    d.meta.title = if o.subject.trim().is_empty() { "Brief".into() } else { o.subject.trim().to_string() };
    page(&mut d, &|p| {
        p.ml = 2.5 * CM;
        p.mr = 2.0 * CM;
        p.mt = 1.5 * CM;
        p.mb = 2.0 * CM;
    });
    base_font(&mut d, SERIF, 11.0);
    add_style(&mut d, "Rücksendeangabe", "Standard", "Empfänger", CharProps { size: Some(8.0), underline: Some(LineKind::Single), ..Default::default() }, ParaProps { space_before: Some(34.0), space_after: Some(4.0), ..Default::default() });
    add_style(&mut d, "Betreff", "Standard", "Textkörper", CharProps { bold: Some(true), ..Default::default() }, ParaProps { space_before: Some(22.0), space_after: Some(12.0), keep_next: Some(true), ..Default::default() });
    let lines = |t: &str| -> Vec<String> { t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect() };
    let or_ph = |t: &str, hint: &str| -> Vec<Run> { if t.trim().is_empty() { vec![ph(hint)] } else { vec![r(t.trim())] } };
    let mut v: Vec<Para> = Vec::new();
    if !o.logo.trim().is_empty() {
        let mut p = pr("Titel", vec![r(o.logo.trim())]);
        p.p.align = Some(Align::Left);
        v.push(p);
    }
    let sender = lines(&o.sender);
    if sender.is_empty() {
        v.push(al(pr("Absender", vec![who(author, "Absender Name")]), Align::Right));
        v.push(al(pr("Absender", vec![ph("Straße Hausnummer")]), Align::Right));
        v.push(al(pr("Absender", vec![ph("PLZ Ort")]), Align::Right));
    } else {
        for l in &sender {
            v.push(al(pr("Absender", vec![r(l)]), Align::Right));
        }
    }
    let one_line = if sender.is_empty() { vec![who(author, "Absender Name"), r(" · "), ph("Straße Nr."), r(" · "), ph("PLZ Ort")] } else { vec![r(&sender.join(" · "))] };
    v.push(pr("Rücksendeangabe", one_line));
    let rec = lines(&o.recipient);
    if rec.is_empty() {
        for h in ["Firma oder Name des Empfängers", "Ansprechpartner / Abteilung", "Straße Hausnummer", "PLZ Ort"] {
            v.push(pr("Empfänger", vec![ph(h)]));
        }
    } else {
        for l in &rec {
            v.push(pr("Empfänger", vec![r(l)]));
        }
    }
    let mut dl = or_ph(&o.place, "Ort");
    dl.push(r(", "));
    dl.push(date_run(today, "T. MMMM JJJJ"));
    v.push(al(sb(pr("Standard", dl), 26.0), Align::Right));
    v.push(pr("Betreff", or_ph(&o.subject, "Betreff")));
    v.push(sa(pr("Textkörper", or_ph(&o.salutation, "Anrede")), 8.0));
    v.push(pr("Textkörper", vec![ph("Brieftext")]));
    v.push(sb(pr("Grußformel", or_ph(&o.closing, "Grußformel")), 8.0));
    v.push(sb(pr("Unterschrift", if o.signature.trim().is_empty() { vec![who(author, "Vorname Nachname")] } else { vec![r(o.signature.trim())] }), 38.0));
    finish(&mut d, paras(v));
    if !o.footer.trim().is_empty() {
        let runs: Vec<Run> = o.footer.lines().map(str::trim).filter(|l| !l.is_empty()).flat_map(|l| [r(l), r("  ")]).collect();
        set_footer(&mut d, runs, true);
    }
    d.repair();
    d
}

/// Kein Etikett: Inhalt der Visitenkarten (eine Zeile je Absatz; die erste ist fett).
pub fn card_text(name: &str, title: &str, company: &str, street: &str, city: &str, phone: &str, email: &str) -> String {
    [name, title, company, street, city, phone, email].iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Bogen mit 2 × 5 Visitenkarten (85 × 55 mm), in jeder Karte derselbe Text; die erste Zeile jeder Karte ist fett.
pub fn business_cards(text: &str) -> Doc {
    let mut d = crate::ownwrite::merge::labels(text, 2, 5);
    let (cw, ch) = (85.0 / 25.4 * 72.0, 55.0 / 25.4 * 72.0);
    let page_w = d.styles.page_or_default("Standard").p.w;
    let ml = ((page_w - 2.0 * cw) / 2.0).max(0.0);
    if let Some(ps) = d.styles.page_style_mut("Standard") {
        ps.p.ml = ml;
        ps.p.mr = 0.0;
        ps.p.mt = 36.0;
    }
    let mut stories = Vec::new();
    if let Some(Block::Table(t)) = d.story_mut(BODY).blocks.first_mut() {
        let t = std::sync::Arc::make_mut(t);
        t.cols = vec![cw; 2];
        for row in t.rows.iter_mut() {
            row.h = RowHeight::Fixed(ch);
            for c in &row.cells {
                stories.push(c.story);
            }
        }
    }
    for s in stories {
        if let Some(p) = d.story_mut(s).para_mut(0) {
            for run in p.runs.iter_mut() {
                run.a.p.bold = Some(true);
            }
        }
    }
    d.repair();
    d
}

/// Etiketten und Visitenkarten abgleichen: Der Inhalt der ersten Zelle der ersten Tabelle kommt in alle anderen
/// Zellen dieser Tabelle. Liefert die Zahl der überschriebenen Zellen (0, wenn es keine Tabelle gibt).
pub fn sync_cells(d: &mut Doc) -> usize {
    let (first, others): (u32, Vec<u32>) = {
        let Some(t) = d.body().blocks.iter().find_map(|b| b.as_table()) else { return 0 };
        let all: Vec<u32> = t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story)).collect();
        match all.split_first() {
            Some((f, rest)) => (*f, rest.to_vec()),
            None => return 0,
        }
    };
    let Some(src) = d.stories.get(&first).cloned() else { return 0 };
    let mut n = 0;
    for s in others {
        if d.stories.contains_key(&s) {
            d.stories.insert(s, src.clone());
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::fields::{display_text, fields_in_order};
    use crate::ownwrite::index::{indexes, update_all};
    use crate::ownwrite::numbering::Numbers;

    const NAMES: [&str; 12] = ["Leeres Dokument", "Brief (DIN 5008)", "Moderner Brief", "Bericht", "Hausarbeit", "Lebenslauf", "Protokoll", "Rechnung", "Einladung", "Bewerbung", "Fax", "Agenda"];

    /// Prüft die Invarianten aus `model.rs` und dass alle Verweise auf Vorlagen und Stories stimmen.
    fn check(d: &Doc, what: &str) {
        for (id, st) in &d.stories {
            assert!(!st.blocks.is_empty(), "{what}: Story {id} leer");
            assert!(st.blocks.last().unwrap().as_para().is_some(), "{what}: Story {id} endet mit Tabelle");
            for w in st.blocks.windows(2) {
                assert!(!(w[0].is_table() && w[1].is_table()), "{what}: zwei Tabellen hintereinander");
            }
            for blk in &st.blocks {
                match blk {
                    Block::Para(p) => {
                        assert!(!p.runs.is_empty(), "{what}: Absatz ohne Run");
                        assert!(d.styles.para_style(&p.style).is_some(), "{what}: Absatzvorlage {} fehlt", p.style);
                        if let Some(l) = &p.p.list {
                            assert!(d.styles.list_style(l).is_some(), "{what}: Liste {l} fehlt");
                        }
                        for run in &p.runs {
                            if run.a.inl.is_some() {
                                assert_eq!(run.t, OBJ.to_string(), "{what}: Element ohne OBJ");
                            }
                            if !run.a.cs.is_empty() {
                                assert!(d.styles.char_style(&run.a.cs).is_some(), "{what}: Zeichenvorlage {} fehlt", run.a.cs);
                            }
                            match &run.a.inl {
                                Some(Inline::Note(n)) => assert!(d.notes.contains_key(n)),
                                Some(Inline::Frame(f)) => assert!(d.frames.contains_key(f)),
                                Some(Inline::Field(Field::Cite { source })) => assert!(d.sources.iter().any(|s| s.id == *source)),
                                _ => {}
                            }
                        }
                        if p.sec != 0 {
                            assert!(d.sections.contains_key(&p.sec), "{what}: Bereich fehlt");
                        }
                    }
                    Block::Table(t) => {
                        assert!(!t.rows.is_empty() && !t.cols.is_empty(), "{what}: leere Tabelle");
                        for row in &t.rows {
                            assert_eq!(row.cells.len(), t.cols.len(), "{what}: Tabelle nicht rechteckig");
                            for c in &row.cells {
                                assert!(d.stories.contains_key(&c.story), "{what}: Zellstory fehlt");
                            }
                        }
                    }
                }
            }
        }
        for n in d.notes.values() {
            assert!(d.stories.contains_key(&n.story));
        }
        for ps in &d.styles.page {
            for hf in [&ps.p.header, &ps.p.footer] {
                for s in [hf.story, hf.story_left, hf.story_first] {
                    assert!(s == 0 || d.stories.contains_key(&s), "{what}: Kopf-/Fußzeilenstory fehlt");
                }
            }
        }
        assert!(d.styles.page_style(&d.set.first_page_style).is_some(), "{what}: erste Seitenvorlage fehlt");
        assert!(!d.clone().gc(), "{what}: verwaiste Stories");
        // alle IDs unterhalb des Zählers
        assert!(d.stories.keys().chain(d.frames.keys()).chain(d.notes.keys()).chain(d.sections.keys()).all(|k| *k <= d.next_id), "{what}: next_id zu klein");
        // Rundreise
        assert_eq!(&Doc::from_json(&d.to_json()), d, "{what}: Rundreise");
    }

    #[test]
    fn alle_vorlagen_laden_und_erfuellen_invarianten() {
        assert_eq!(TEMPLATES.len(), NAMES.len());
        for (i, (name, desc)) in TEMPLATES.iter().enumerate() {
            assert_eq!(*name, NAMES[i]);
            assert!(!desc.is_empty());
            let d = template(name, "Eva Kern", "2026-11-28");
            check(&d, name);
            assert_eq!(d.meta.author, "Eva Kern");
            // Zählungen und Anzeige ohne Absturz
            let nums = Numbers::new(&d);
            for (s, b) in d.reading_order() {
                let _ = display_text(&d, &nums, s, b);
            }
            // ohne Autor ebenfalls
            check(&template(name, "", ""), name);
        }
        let leer = template("Gibt es nicht", "", "2026-11-28");
        assert_eq!(leer.plain_text(), "");
        assert_eq!(leer.body().len(), 1);
    }

    fn all_fields(d: &Doc) -> Vec<Field> {
        fields_in_order(d).into_iter().map(|x| x.1).collect()
    }

    #[test]
    fn briefe_haben_platzhalter_datum_und_anschrift() {
        for name in ["Brief (DIN 5008)", "Moderner Brief", "Bewerbung"] {
            let d = template(name, "Eva Kern", "2026-11-28");
            let f = all_fields(&d);
            assert!(f.iter().filter(|x| matches!(x, Field::Placeholder { .. })).count() >= 8, "{name}");
            assert!(f.iter().any(|x| matches!(x, Field::Date { fixed: Some(t), .. } if t == "2026-11-28")), "{name}");
            let nums = Numbers::new(&d);
            let all: String = (0..d.body().len()).map(|b| display_text(&d, &nums, BODY, b)).collect::<Vec<_>>().join("\n");
            assert!(all.contains("Eva Kern") && all.contains("28. November 2026") && all.contains("<Betreff>") || name == "Bewerbung", "{name}: {all}");
            assert!(all.contains("Grüße"), "{name}");
        }
        let d = template("Bewerbung", "", "2026-01-02");
        let nums = Numbers::new(&d);
        let all: String = (0..d.body().len()).map(|b| display_text(&d, &nums, BODY, b)).collect::<Vec<_>>().join("\n");
        assert!(all.contains("Bewerbung als <Stellenbezeichnung>") && all.contains("Anlagen"));
        assert!(nums.label(BODY, d.body().len() - 2).is_some_and(|l| l.text == "•"));
        let din = template("Brief (DIN 5008)", "Eva", "2026-11-28");
        let ps = din.styles.page_style("Standard").unwrap();
        assert!((ps.p.ml - 70.866).abs() < 0.1);
    }

    #[test]
    fn bericht_hat_kapitel_tabelle_und_kopf_fusszeile() {
        let d = template("Bericht", "Eva Kern", "2026-11-28");
        let nums = Numbers::new(&d);
        let h: Vec<(u8, String, String)> = nums.headings().iter().map(|h| (h.level, h.number.clone(), h.text.clone())).collect();
        assert_eq!(h[0], (1, "1".into(), "Zusammenfassung".into()));
        assert!(h.iter().any(|x| x.1 == "3.1" && x.2 == "Kennzahlen"));
        assert_eq!(d.body().blocks.iter().filter(|b| b.is_table()).count(), 1);
        let std = d.styles.page_style("Standard").unwrap();
        assert!(std.p.header.on && std.p.footer.on);
        let f = all_fields(&d);
        assert!(f.contains(&Field::PageNumber { offset: 0 }) && f.contains(&Field::PageCount));
        assert!(f.contains(&Field::Info(Info::Title)));
        assert!(f.iter().any(|x| matches!(x, Field::Seq { .. })));
        let t = d.body().blocks.iter().find_map(|b| b.as_table()).unwrap();
        assert_eq!(t.p.header_rows, 1);
        assert_eq!(d.set.outline_list, LIST_OUTLINE);
    }

    #[test]
    fn hausarbeit_mit_titelseite_verzeichnis_und_literatur() {
        let d = template("Hausarbeit", "Eva Kern", "2026-11-28");
        assert_eq!(d.set.first_page_style, "Erste Seite");
        let ix = indexes(&d);
        assert_eq!(ix.len(), 2);
        assert_eq!(ix[0].1.kind, IndexKind::Toc);
        assert!(ix[0].1.page_numbers);
        assert_eq!(ix[1].1.kind, IndexKind::Bibliography);
        let body = d.body();
        // Titelseite vorn
        let first = body.para(0).unwrap();
        assert_eq!((first.style.as_str(), first.text().as_str()), ("Titel", "Titel der Arbeit"));
        // der bisherige Anfang beginnt mit Seitenumbruch, Standard und Nummer 1
        let brk_para = body.blocks.iter().filter_map(|b| b.as_para()).find(|p| p.p.page_number == Some(1)).unwrap();
        assert_eq!((brk_para.p.break_before, brk_para.p.page_style.as_deref()), (Some(Break::Page), Some("Standard")));
        // Inhaltsverzeichnis ohne Seitenzahlen bis zum ersten Aktualisieren
        let toc: Vec<String> = body.blocks.iter().filter_map(|b| b.as_para()).filter(|p| p.sec == ix[0].0).map(|p| p.text()).collect();
        assert_eq!(toc[0], "Inhaltsverzeichnis");
        assert!(toc.len() >= 6 && toc.iter().skip(1).all(|t| !t.contains('\t')), "{toc:?}");
        assert!(toc.contains(&"1 Einleitung".to_string()) && toc.contains(&"2.2 Methodik".to_string()));
        let bib: Vec<String> = body.blocks.iter().filter_map(|b| b.as_para()).filter(|p| p.sec == ix[1].0).map(|p| p.text()).collect();
        assert_eq!(bib[1], "[Mül20] Müller, Anna (2020). Titel des Buches. Verlag, Berlin.");
        // erstes Aktualisieren ergänzt Seitenzahlen („?“ ohne Satz)
        let mut d = d;
        assert_eq!(update_all(&mut d, &Layout::default()), 2);
        let toc: Vec<String> = d.body().blocks.iter().filter_map(|b| b.as_para()).filter(|p| p.sec == ix[0].0).map(|p| p.text()).collect();
        assert!(toc.iter().skip(1).all(|t| t.ends_with("\t?")), "{toc:?}");
        check(&d, "Hausarbeit aktualisiert");
        // Fußnote und Zitat
        assert_eq!(d.notes.len(), 1);
        assert!(all_fields(&d).iter().any(|f| matches!(f, Field::Cite { .. })));
        // „Erste Seite“ ohne Fußzeile, „Standard“ mit
        assert!(!d.styles.page_style("Erste Seite").unwrap().p.footer.on);
        assert!(d.styles.page_style("Standard").unwrap().p.footer.on);
    }

    #[test]
    fn lebenslauf_protokoll_rechnung_einladung() {
        let d = template("Lebenslauf", "Eva Kern", "2026-11-28");
        assert_eq!(d.body().blocks.iter().filter(|b| b.is_table()).count(), 3);
        assert_eq!(d.body().para(0).unwrap().style, "Titel");
        let d = template("Protokoll", "Eva Kern", "2026-11-28");
        let nums = Numbers::new(&d);
        let labels: Vec<String> = (0..d.body().len()).filter_map(|b| nums.label(BODY, b).map(|l| l.text.clone())).collect();
        assert_eq!(labels, ["1.", "2.", "3.", "4.", "•", "•"]);
        assert_eq!(d.body().blocks.iter().filter(|b| b.is_table()).count(), 2);
        let d = template("Rechnung", "Eva Kern", "2026-11-28");
        let f = all_fields(&d);
        assert_eq!(f.iter().filter(|x| matches!(x, Field::Formula { .. })).count(), 3);
        let t = d.body().blocks.iter().filter_map(|b| b.as_table()).find(|t| t.ncols() == 5).unwrap();
        assert_eq!((t.nrows(), t.p.header_rows), (6, 1));
        let widths: f32 = t.width();
        assert!((widths - d.styles.page_or_default("Standard").p.content_w()).abs() < 0.5);
        let d = template("Einladung", "Eva Kern", "2026-11-28");
        assert!(d.styles.page_style("Standard").unwrap().p.borders.any());
    }

    #[test]
    fn titelseite_einfuegen() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Anfang"), Para::with_text("Standard", "Mehr")]));
        title_page(&mut d, "Mein Titel", "Untertitel", "Eva Kern", "28.11.2026", true);
        check(&d, "Titelseite");
        let b = d.body();
        let texts: Vec<String> = b.blocks.iter().map(|x| x.as_para().unwrap().text()).collect();
        assert_eq!(texts, ["Mein Titel", "Untertitel", "Eva Kern", "28.11.2026", "Anfang", "Mehr"]);
        assert_eq!(d.set.first_page_style, "Erste Seite");
        let a = b.para(4).unwrap();
        assert_eq!((a.p.break_before, a.p.page_style.as_deref(), a.p.page_number), (Some(Break::Page), Some("Standard"), Some(1)));
        assert_eq!(b.para(5).unwrap().p.break_before, None);
        assert_eq!(d.meta.title, "Mein Titel");
        // ohne Neubeginn und ohne Untertitel/Autor
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Anfang")]));
        title_page(&mut d, "T", "", "", "", false);
        check(&d, "Titelseite 2");
        assert_eq!(d.body().len(), 2);
        assert_eq!(d.body().para(1).unwrap().p.page_number, None);
        // zweimal: Seitenvorlage bleibt gültig
        title_page(&mut d, "T2", "", "", "", true);
        check(&d, "Titelseite 3");
        // Tabelle am Anfang
        let mut d = Doc::new();
        let cell = d.new_story("Tabelleninhalt");
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: cell, ..Default::default() }], ..Default::default() }], ..Default::default() };
        d.story_mut(BODY).blocks.insert(0, Block::table(t));
        title_page(&mut d, "T", "U", "A", "D", false);
        assert_eq!(d.body().table(4).unwrap().p.break_before, Break::Page);
        check(&d, "Titelseite Tabelle");
        let mut d2 = Doc::new();
        let cell = d2.new_story("Tabelleninhalt");
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: cell, ..Default::default() }], ..Default::default() }], ..Default::default() };
        d2.story_mut(BODY).blocks.insert(0, Block::table(t));
        title_page(&mut d2, "T", "U", "A", "D", true);
        check(&d2, "Titelseite Tabelle 2");
        assert_eq!(d2.body().para(4).unwrap().p.page_number, Some(1));
        assert!(d2.body().blocks[5].is_table());
    }

    #[test]
    fn brief_assistent_fuellt_felder_und_platzhalter() {
        let mut o = LetterOpts::new("Eva Kern");
        o.recipient = "Muster GmbH\nHauptstr. 1\n12345 Stadt".into();
        o.subject = "Angebot".into();
        o.footer = "Bank: Beispielbank".into();
        let d = letter(&o, "Eva Kern", "2026-11-29");
        check(&d, "Brief-Assistent");
        let texts: Vec<String> = d.body().blocks.iter().filter_map(|b| b.as_para()).map(|p| p.text()).collect();
        assert!(texts.iter().any(|t| t == "Hauptstr. 1"));
        assert!(texts.iter().any(|t| t == "Angebot"));
        assert!(texts.iter().any(|t| t == "Mit freundlichen Grüßen"));
        assert!(d.styles.page_or_default("Standard").p.footer.on);
        let leer = letter(&LetterOpts::default(), "", "2026-11-29");
        check(&leer, "Brief-Assistent leer");
    }

    #[test]
    fn visitenkarten_zehn_karten_und_abgleich() {
        let text = card_text("Eva Kern", "", "Kern GmbH", "Weg 1", "12345 Stadt", "", "eva@example.org");
        assert_eq!(text.lines().count(), 5);
        let mut d = business_cards(&text);
        check(&d, "Visitenkarten");
        let t = d.body().blocks.iter().find_map(|b| b.as_table()).unwrap();
        assert_eq!((t.rows.len(), t.cols.len()), (5, 2));
        // zweite Karte ändern, abgleichen: wieder alle gleich
        let second = t.rows[0].cells[1].story;
        d.stories.insert(second, Story::from_paras(vec![Para::with_text("Tabelleninhalt", "anders")]));
        assert_eq!(sync_cells(&mut d), 9);
        let t = d.body().blocks.iter().find_map(|b| b.as_table()).unwrap();
        let first = d.story(t.rows[0].cells[0].story).para(0).unwrap().text();
        assert_eq!(d.story(t.rows[4].cells[1].story).para(0).unwrap().text(), first);
        assert_eq!(sync_cells(&mut Doc::new()), 0);
    }

    /// Text aller Stories (Tabellenzellen liegen in eigenen Stories).
    fn all_text(d: &Doc) -> String {
        d.stories.values().map(|s| s.plain()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn fax_und_agenda_mit_eingaben() {
        let o = FaxOpts { recipient: "Frau Beispiel".into(), subject: "Angebot".into(), message: "Anbei das Angebot.".into(), ..Default::default() };
        let d = fax_with(&o, "Max", "2026-03-04");
        check(&d, "Fax mit Eingaben");
        let t = all_text(&d);
        assert!(t.contains("Frau Beispiel") && t.contains("Angebot") && t.contains("Anbei das Angebot."));
        // leere Eingaben: wie die Vorlage
        let mut leer = fax_with(&FaxOpts::default(), "Max", "2026-03-04");
        leer.repair();
        assert_eq!(leer, template("Fax", "Max", "2026-03-04"));
        let a = AgendaOpts { title: "Jahrestreffen".into(), items: "9:00; Begrüßung; Anna; 10\nKaffee\n\n".into(), attendees: "Anna\nBen".into(), ..Default::default() };
        let d = agenda_with(&a, "Max", "2026-03-04");
        check(&d, "Agenda mit Eingaben");
        let t = all_text(&d);
        assert!(t.contains("Jahrestreffen") && t.contains("Begrüßung") && t.contains("Kaffee") && t.contains("Teilnehmer") && t.contains("Ben"));
        let mut leer = agenda_with(&AgendaOpts::default(), "Max", "2026-03-04");
        leer.repair();
        assert_eq!(leer, template("Agenda", "Max", "2026-03-04"));
    }
}
