//! Demo-Zustände für Bildschirmfotos (`OWNDRAW_DEMO=writer,<Bausteine>`):
//! `wfind` (Suchleiste), `wfull` (Beispiel mit Tabelle, Diagramm, Fußnote, Kommentar, Änderung),
//! `wside=<props|styles|gallery|navigator|page|inspector>` (Seitenleiste), `wcmd=<Befehlsname>` (führt einen Befehl
//! aus, z. B. öffnet `wcmd=Zeichen` den Zeichen-Dialog; mehrfach möglich), `wsel` (ein Wort markiert),
//! `wtable` (Schreibmarke in der Tabelle), `wframe` (Diagramm ausgewählt), `wmarks` (Formatierungszeichen),
//! `wweb` (Weblayout), `wzoom=<Prozent>`.

use super::cmd::CMDS;
use super::{Deck, Writer};
use owndraw_core::doc::Document;
use owndraw_core::ownwrite::notes::{self, HfSlot};
use owndraw_core::ownwrite::style::{LIST_BULLET, LIST_NUMBER};
use owndraw_core::ownwrite::table::{self, TableOpts};
use owndraw_core::ownwrite::{edit, find, frames, nav, track};
use owndraw_core::ownwrite::{Align, Attr, ChartKind, CharProps, Doc, Field, FrameKind, HAlign, Inline, Para, Pos, Run, Story, VPos, Wrap, BODY};

fn run(t: &str, p: CharProps) -> Run {
    Run::new(t, Attr { p, ..Attr::default() })
}

/// Beispiel-Textdokument. `full` = zusätzlich Tabelle, Diagramm mit Umlauf, Fußnote, Kommentar und Änderung.
pub fn sample(full: bool) -> Document {
    let mut d = Doc::new();
    let n = CharProps::default;
    let list = |style: &str, t: &str, l: &str| {
        let mut p = Para::with_text(style, t);
        p.p.list = Some(l.to_string());
        p
    };
    let mut ps = vec![Para::with_text("Titel", "Projektbericht Brückenbau"), Para::with_text("Überschrift 1", "Ausgangslage")];
    let mut p = Para::new("Textkörper");
    p.runs = vec![
        run("Die Fußgängerbrücke über die Ilm wird ", n()),
        run("bis Ende März", CharProps { bold: Some(true), ..n() }),
        run(" erneuert. Dieser Bericht fasst ", n()),
        run("Statik, Kosten und Zeitplan", CharProps { highlight: Some(0xFFFDE68A), ..n() }),
        run(" zusammen und dient als Grundlage für die Sitzung am Donnerstag. Alle Werte sind gerundet; die genauen Zahlen stehen im Anhang.", n()),
    ];
    ps.push(p);
    ps.push(Para::with_text("Überschrift 2", "Ziele"));
    for t in ["Tragfähigkeit von 5 kN/m² nachweisen", "Bauzeit unter sechs Wochen halten", "Kosten im Rahmen von 180 000 € bleiben"] {
        ps.push(list("Textkörper", t, LIST_BULLET));
    }
    ps.push(Para::with_text("Überschrift 2", "Nächste Schritte"));
    for t in ["Angebote einholen", "Gutachten beauftragen", "Termin mit der Stadt vereinbaren"] {
        ps.push(list("Textkörper", t, LIST_NUMBER));
    }
    let mut q = Para::with_text("Zitat", "„Gute Planung spart doppelt so viel Zeit, wie sie kostet.“");
    q.p.align = Some(Align::Center);
    ps.push(q);
    let mut p = Para::new("Textkörper");
    p.runs = vec![
        run("Weitere Informationen gibt es auf ", n()),
        Run::new("owndraw.de", Attr { link: "https://owndraw.de".into(), ..Attr::default() }),
        run(". Die Formel für die Durchbiegung lautet w = 5qL", n()),
        run("4", CharProps { pos: Some(VPos::Sup), ..n() }),
        run("/384EI.", n()),
    ];
    ps.push(p);
    *d.story_mut(BODY) = Story::from_paras(ps);
    // Fußzeile „Seite x von y“, zentriert
    if let Some(s) = notes::ensure_footer(&mut d, "Standard", HfSlot::All) {
        let a = Attr::default();
        let mut p = edit::insert_text(&mut d, Pos::new(s, 0, 0), "Seite ", &a);
        p = edit::insert_inline(&mut d, p, Inline::Field(Field::PageNumber { offset: 0 }), &a);
        p = edit::insert_text(&mut d, p, " von ", &a);
        edit::insert_inline(&mut d, p, Inline::Field(Field::PageCount), &a);
        if let Some(q) = d.para_mut(Pos::new(s, 0, 0)) {
            q.p.align = Some(Align::Center);
        }
    }
    if full {
        sample_full(&mut d);
    }
    d.meta.title = "Projektbericht Brückenbau".into();
    d.meta.author = "Planungsbüro Ilm".into();
    d.repair();
    let mut doc = Document::new_text("Projektbericht Brückenbau");
    doc.text = Some(d.to_json());
    doc
}

fn sample_full(d: &mut Doc) {
    let a = Attr::default();
    // Kosten-Tabelle mit Summe
    let end = d.end(BODY);
    let p = edit::split_para(d, end);
    edit::set_para_style(d, p, p, "Überschrift 1");
    let p = edit::insert_text(d, p, "Kosten", &a);
    let p = edit::split_para(d, p);
    edit::set_para_style(d, p, p, "Textkörper");
    let c0 = table::insert_table(d, p, 4, 3, &TableOpts { header: true, style: "Elegant".into(), width: 450.0, borders: true });
    let rows = [["Posten", "Menge", "Kosten (€)"], ["Stahlträger", "12", "84000"], ["Belag", "140 m²", "38500"], ["Summe", "", ""]];
    if let Some(t) = nav::cell_of(d, c0.s) {
        for (r, row) in rows.iter().enumerate() {
            for (c, txt) in row.iter().enumerate() {
                if let Some(cp) = nav::cell_start(d, &nav::CellRef { story: t.story, b: t.b, r, c }) {
                    if r == 3 && c == 2 {
                        edit::insert_inline(d, cp, Inline::Field(Field::Formula { expr: "sum(<C2:C3>)".into(), fmt: String::new() }), &a);
                    } else {
                        edit::insert_text(d, cp, txt, &a);
                    }
                }
            }
        }
        frames::add_table_caption(d, t.story, t.b, "Tabelle", "Kostenübersicht", false);
    }
    // Diagramm rechts mit Umlauf, am Absatz „Die Fußgängerbrücke …“
    let id = frames::insert_chart(d, Pos::new(BODY, 2, 0), ChartKind::Bar);
    if let Some(f) = d.frames.get_mut(&id) {
        f.w = 190.0;
        f.h = 130.0;
        f.anchor = owndraw_core::ownwrite::Anchor::Para;
        f.wrap = Wrap::Before;
        f.halign = HAlign::Right;
        f.margin = [10.0, 0.0, 2.0, 6.0];
        if let FrameKind::Chart { title, .. } = &mut f.kind {
            *title = "Kosten je Bauabschnitt".into();
        }
    }
    // Fußnote, Kommentar, Änderung
    if let Some((x, y)) = find::find_all(d, "gerundet", &find::FindOpts::default()).first().copied() {
        let (_, np) = notes::insert_note(d, y, false, "");
        edit::insert_text(d, np, "Rundung auf volle 500 €.", &a);
        notes::add_comment(d, x, y, "Mara", "2026-11-27T09:30:00Z", "Bitte die genauen Zahlen in den Anhang.");
    }
    if let Some((x, y)) = find::find_all(d, "sechs Wochen", &find::FindOpts::default()).first().copied() {
        let rev = track::new_rev(d, "Jonas", "2026-11-27T10:15:00Z");
        let p = track::delete(d, x, y, rev);
        track::insert(d, p, "acht Wochen", &a, rev);
    }
}

impl Writer {
    /// Demo: Befehl nach Name vormerken (läuft im ersten Bild).
    fn demo_cmd(&mut self, name: &str) {
        if let Some(i) = CMDS.iter().find(|i| i.name == name) {
            self.demo_cmds.push(i.cmd);
        }
    }
}

/// Wendet die Bausteine an.
pub fn apply(w: &mut Writer, tokens: &[&str]) {
    for t in tokens {
        let (k, v) = t.split_once('=').unwrap_or((t, ""));
        match k {
            "wfind" => {
                w.find.open = true;
                w.find.q = "Brücke".into();
                w.find_step(1);
            }
            "wside" => {
                w.view.sidebar = true;
                w.view.deck = match v {
                    "styles" => Deck::Styles,
                    "gallery" => Deck::Gallery,
                    "navigator" => Deck::Navigator,
                    "page" => Deck::Page,
                    "inspector" => Deck::Inspector,
                    "access" => Deck::Access,
                    "changes" => Deck::Changes,
                    "design" => Deck::Design,
                    _ => Deck::Props,
                };
                w.demo_side = Some(true);
            }
            "wnoside" => w.demo_side = Some(false),
            "wcmd" => w.demo_cmd(v),
            "wsel" => {
                if let Some((a, b)) = find::find_all(&w.d, "Statik, Kosten und Zeitplan", &find::FindOpts::default()).first().copied() {
                    w.select(a, b);
                }
            }
            "wtable" => {
                let pos = w.d.body().blocks.iter().position(|b| b.is_table());
                if let Some(p) = pos.and_then(|b| nav::cell_start(&w.d, &nav::CellRef { story: BODY, b, r: 1, c: 1 })) {
                    w.set_cur(p, false);
                }
            }
            "wframe" => {
                if let Some(id) = w.d.frames.keys().next().copied() {
                    w.select_frame(id);
                }
            }
            "wmarks" => w.view.marks = true,
            "wweb" => w.view.web = true,
            "wzoom" => {
                if let Ok(z) = v.parse::<f32>() {
                    w.set_zoom(z / 100.0);
                }
            }
            _ => {}
        }
    }
}
