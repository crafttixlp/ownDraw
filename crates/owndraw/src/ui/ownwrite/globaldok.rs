//! Globaldokument, XML-Formulardokument, Makros an Feldern und Rahmen, schwebender Rahmen (Paket R1):
//! Befehle, Dateiauswahl, Übermitteln, Makros auslösen und die Vorschau schwebender Rahmen.

use super::files::{self, Pick, TextFmt};
use super::{custom, Cmd, Deck, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::{FileKind, FileRef};
use owndraw_core::ownwrite::io::{self, Images};
use owndraw_core::ownwrite::master::{self, EntryKind};
use owndraw_core::ownwrite::{lists, xforms, Doc, Field, FrameKind, Inline, MacroRef, Pos, BODY};
use std::sync::Mutex;

/// Wofür die Dateiauswahl dieses Pakets geöffnet wurde.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickR1 {
    /// Globaldokument erzeugen: Speicherort des Globaldokuments (Teile daneben), Gliederungsebene.
    MasterCreate(u8),
    /// Teildokument aus Datei vor Block `at` einfügen.
    MasterInsert(usize),
    /// Neues, leeres Teildokument anlegen und vor Block `at` einfügen.
    MasterNew(usize),
    /// Als normales Dokument (.odt) exportieren.
    MasterExport,
    /// XML-Formular: Instanzdaten der Übermittlung (Modell, Übermittlung) als Datei.
    XFormData(usize, usize),
}

/// Ergebnis einer Übermittlung im Hintergrund: (Meldung, neue Instanz für „replace=instance“: Modell, XML).
static SUBMIT_DONE: Mutex<Vec<(String, Option<(usize, String, String)>)>> = Mutex::new(Vec::new());

/// Befehle, die das Dokument nicht ändern.
pub fn passive(c: Cmd) -> bool {
    matches!(c, Cmd::NewMaster | Cmd::NewXForms | Cmd::MasterCreate | Cmd::MasterExport | Cmd::DeckXForms)
}

pub fn enabled(w: &Writer, c: Cmd) -> Option<bool> {
    Some(match c {
        Cmd::MasterMerge | Cmd::MasterExport | Cmd::MasterUpdate => w.d.set.master || master::sub_count(&w.d) > 0,
        Cmd::MasterCreate => !lists::headings(&w.d).is_empty(),
        Cmd::XFormSubmit => !w.d.xforms.is_empty(),
        _ => return None,
    })
}

pub fn checked(w: &Writer, c: Cmd) -> Option<bool> {
    match c {
        Cmd::DeckXForms => Some(w.view.sidebar && w.view.deck == Deck::XForms),
        _ => None,
    }
}

/// Führt die Befehle des Pakets aus. `true` = erledigt.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    let _ = ctx;
    match c {
        Cmd::NewMaster => files::new_from_doc(sh, master::new_document(), Images::new(), "Globaldokument"),
        Cmd::NewXForms => files::new_from_doc(sh, xforms::new_document(), Images::new(), "XML-Formular"),
        Cmd::MasterCreate => w.dlg = Some(Box::new(MasterCreateDlg { level: 1 })),
        Cmd::MasterMerge => {
            let (ok, errs) = update_subs(w, sh);
            w.prot_ok = true;
            w.apply(sh.now, |d| {
                let m = master::merge(d);
                *d = m;
            });
            sh.toast(&if errs.is_empty() { format!("{ok} Teildokumente zu einem Dokument zusammengeführt.") } else { format!("Zusammengeführt; {} Teildokumente nicht lesbar – ihr letzter Stand bleibt.", errs.len()) });
        }
        Cmd::MasterExport => {
            let name = format!("{}.odt", crate::app::safe_file_name(w.name()));
            sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R1(PickR1::MasterExport)), name, kind: FileKind::Any });
        }
        Cmd::MasterUpdate => {
            let (ok, errs) = update_subs(w, sh);
            sh.toast(&match (ok, errs.first()) {
                (0, None) => "Das Dokument hat keine Teildokumente.".to_string(),
                (n, None) => format!("{n} Teildokumente aktualisiert."),
                (n, Some(e)) => format!("{n} aktualisiert, {} nicht lesbar: {e}", errs.len()),
            });
        }
        Cmd::DeckXForms => w.toggle_deck(Deck::XForms),
        Cmd::XFormSubmit => {
            if w.d.xforms.is_empty() {
                sh.toast("Das Dokument hat kein XML-Formular (Datei ▸ Neu ▸ XML-Formulardokument).");
            } else {
                submit(w, sh, 0, 0);
            }
        }
        Cmd::FloatingFrame => w.dlg = Some(Box::new(super::dialogs::object::props::FramePropsDlg::new_floating(w))),
        _ => return false,
    }
    true
}

/// Je Bild: Ergebnisse der Übermittlungen im Hintergrund melden.
pub fn tick(w: &mut Writer, sh: &mut Shared) {
    let done: Vec<_> = match SUBMIT_DONE.lock() {
        Ok(mut g) => std::mem::take(&mut *g),
        Err(_) => return,
    };
    for (msg, repl) in done {
        if let Some((mi, inst, xml)) = repl {
            if let Ok(root) = xforms::XNode::parse(&xml) {
                w.apply(sh.now, |d| {
                    if let Some(m) = d.xforms.get_mut(mi) {
                        let i = m.instances.iter().position(|x| x.id == inst).unwrap_or(0);
                        if let Some(x) = m.instances.get_mut(i) {
                            x.root = root;
                        }
                        m.recalc();
                    }
                    xforms::sync_to_controls(d);
                });
            }
        }
        sh.toast_for(&msg, 4.0);
    }
}

// ---------------------------------------------------------------- Globaldokument

/// Datei einer Verknüpfung; relative Pfade gelten neben der Datei des Dokuments.
pub fn resolve_link(w: &Writer, link: &str) -> FileRef {
    let link = link.trim();
    if link.contains("://") || link.starts_with("content:") || link.starts_with("srv:") {
        return FileRef::Uri(link.to_string());
    }
    let p = std::path::PathBuf::from(link);
    if p.is_relative() {
        if let Some(FileRef::Path(me)) = w.file() {
            if let Some(dir) = me.parent() {
                return FileRef::Path(dir.join(&p));
            }
        }
    }
    FileRef::Path(p)
}

/// Alle Teildokumente neu einlesen: (aktualisiert, Fehler).
pub fn update_subs(w: &mut Writer, sh: &mut Shared) -> (usize, Vec<String>) {
    let secs: Vec<u32> = master::entries(&w.d).into_iter().filter(|e| e.kind == EntryKind::Sub).map(|e| e.sec).collect();
    let (mut ok, mut errs) = (0, Vec::new());
    for id in secs {
        match files::update_section_link(w, sh, id) {
            Ok(()) => ok += 1,
            Err(e) => errs.push(e),
        }
    }
    (ok, errs)
}

/// Erzeugt das Globaldokument aus `w.d`: Teile neben `f` (Desktop) bzw. alles in einem ZIP (`f` endet auf „.zip“).
fn create_master(w: &mut Writer, sh: &mut Shared, level: u8, f: &FileRef) -> Result<String, String> {
    let name = f.display_name();
    let stem = name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| name.clone());
    let stem = stem.trim_end_matches("-Globaldokument").to_string();
    let dir = match f {
        FileRef::Path(p) if !name.to_ascii_lowercase().ends_with(".zip") => p.parent().map(|d| d.to_path_buf()),
        _ => None,
    };
    let link = |i: usize, t: &str| -> String {
        let file = master::part_file(&stem, i, t);
        match &dir {
            Some(d) => d.join(&file).to_string_lossy().into_owned(),
            None => file,
        }
    };
    let Some((m, parts)) = master::split(&w.d, level, &link) else { return Err(format!("Das Dokument hat keine Überschrift bis Ebene {level}.")) };
    let imgs = &w.doc.images.files;
    let master_bytes = io::odt::export_master(&m, imgs)?;
    match dir {
        Some(_) => {
            for p in &parts {
                let b = io::odt::export(&p.doc, imgs)?;
                sh.platform.write_atomic(&FileRef::Path(p.file.clone().into()), &b).map_err(|e| format!("{}: {e}", master::file_name(&p.file)))?;
            }
            sh.platform.write_atomic(f, &master_bytes).map_err(|e| e.to_string())?;
            sh.reqs.push(Req::OpenFile(f.clone()));
            Ok(format!("Globaldokument mit {} Teildokumenten gespeichert und geöffnet.", parts.len()))
        }
        None => {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            let mut put = |n: &str, b: &[u8]| -> Result<(), String> {
                z.start_file(n, opt).map_err(|e| e.to_string())?;
                z.write_all(b).map_err(|e| e.to_string())
            };
            put(&format!("{}.odm", crate::app::safe_file_name(&stem)), &master_bytes)?;
            for p in &parts {
                put(&p.file, &io::odt::export(&p.doc, imgs)?)?;
            }
            let zip = z.finish().map_err(|e| e.to_string())?.into_inner();
            sh.platform.write_atomic(f, &zip).map_err(|e| e.to_string())?;
            Ok(format!("Globaldokument und {} Teildokumente als ZIP gespeichert.", parts.len()))
        }
    }
}

/// Ergebnis der Dateiauswahl.
pub fn apply_pick(w: &mut Writer, sh: &mut Shared, p: PickR1, f: &FileRef) -> Result<String, String> {
    let now = sh.now;
    match p {
        PickR1::MasterCreate(level) => create_master(w, sh, level, f),
        PickR1::MasterInsert(at) => {
            let (src, _) = files::read_any(sh, f)?;
            let link = files::link_of(f);
            w.prot_ok = true;
            w.apply(now, |d| {
                d.set.master = true;
                master::insert_sub(d, at, &link, &src)
            });
            Ok("Teildokument eingefügt".into())
        }
        PickR1::MasterNew(at) => {
            let mut nd = Doc::new();
            nd.meta.title = f.display_name();
            let b = io::odt::export(&nd, &Images::new())?;
            sh.platform.write_atomic(f, &b).map_err(|e| e.to_string())?;
            let link = files::link_of(f);
            w.prot_ok = true;
            w.apply(now, |d| {
                d.set.master = true;
                master::insert_sub(d, at, &link, &nd)
            });
            sh.reqs.push(Req::OpenFile(f.clone()));
            Ok("Neues Teildokument angelegt – nach dem Bearbeiten im Navigator „Aktualisieren“ wählen.".into())
        }
        PickR1::MasterExport => {
            let d = master::merge(&w.d);
            let b = files::encode_doc(&d, &w.doc.images.files, TextFmt::Odt, w.name(), &w.zu.xo, "")?;
            sh.platform.write_atomic(f, &b).map_err(|e| e.to_string())?;
            Ok("Als normales Dokument gespeichert".into())
        }
        PickR1::XFormData(mi, si) => {
            let xml = w.d.xforms.get(mi).ok_or("Das Datenmodell fehlt.")?.submission_xml(si).map_err(|e| e.first().map(|(b, t)| format!("{b}: {t}")).unwrap_or_default())?;
            sh.platform.write_atomic(f, xml.as_bytes()).map_err(|e| e.to_string())?;
            Ok("Formulardaten (XML) gespeichert".into())
        }
    }
}

/// Dialog „Globaldokument erzeugen“: Gliederungsebene wählen, dann Speicherort.
struct MasterCreateDlg {
    level: i32,
}

impl super::Dialog for MasterCreateDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let heads: Vec<String> = lists::headings(&w.d).into_iter().filter(|(_, lv, _)| *lv as i32 <= self.level).map(|(_, _, t)| t).collect();
        let r = super::widgets::Dlg::new("w-master-create", "Globaldokument erzeugen").width(440.0_f32.min(ctx.content_rect().width() - 24.0)).ok("Erzeugen …").ok_enabled(!heads.is_empty()).show(ctx, |ui| {
            super::widgets::row(ui, "Aufteilen nach Überschrift Ebene", |ui| super::widgets::int(ui, &mut self.level, 1..=10));
            super::widgets::hint(ui, &format!("Es entstehen {} Teildokumente (.odt) neben dem Globaldokument (.odm); Text vor der ersten Überschrift bleibt im Globaldokument.", heads.len()));
            for (i, h) in heads.iter().take(12).enumerate() {
                ui.label(format!("{}. {}", i + 1, if h.is_empty() { "(ohne Titel)" } else { h }));
            }
            if heads.len() > 12 {
                ui.label("…");
            }
        });
        match r {
            super::widgets::Done::Ok => {
                let zip = crate::platform::WEB || cfg!(target_os = "android");
                let stem = crate::app::safe_file_name(w.name());
                let name = if zip { format!("{stem}-Globaldokument.zip") } else { format!("{stem}.odm") };
                sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R1(PickR1::MasterCreate(self.level.clamp(1, 10) as u8))), name, kind: FileKind::Any });
                false
            }
            super::widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- XML-Formular

/// Übermittlung `si` des Modells `mi`: prüfen, dann an die Adresse senden (wo möglich) oder als Datei speichern.
pub fn submit(w: &mut Writer, sh: &mut Shared, mi: usize, si: usize) {
    w.apply(sh.now, |d| {
        xforms::sync_from_controls(d);
    });
    let Some(m) = w.d.xforms.get(mi) else { return };
    let xml = match m.submission_xml(si) {
        Ok(x) => x,
        Err(e) => {
            let (b, t) = e.first().cloned().unwrap_or_default();
            sh.toast_for(&format!("Nicht übermittelt – {b}: {t}{}", if e.len() > 1 { format!(" (und {} weitere)", e.len() - 1) } else { String::new() }), 5.0);
            return;
        }
    };
    let sub = m.subs.get(si).cloned().unwrap_or_default();
    let action = sub.action.trim().to_string();
    let web = action.starts_with("http://") || action.starts_with("https://");
    if web && crate::net::CAN_POST_URL && !sub.method.eq_ignore_ascii_case("get") {
        let method: &'static str = if sub.method.eq_ignore_ascii_case("put") { "PUT" } else { "POST" };
        let inst = if sub.instance.is_empty() { m.instances.first().map(|i| i.id.clone()).unwrap_or_default() } else { sub.instance.clone() };
        let replace = sub.replace.eq_ignore_ascii_case("instance");
        crate::net::post_url(&action, method, "application/xml", xml.into_bytes(), move |r| {
            let entry = match r {
                Ok(resp) if resp.ok() => {
                    let body = String::from_utf8_lossy(&resp.body).into_owned();
                    let repl = (replace && body.trim_start().starts_with('<')).then(|| (mi, inst, body));
                    (format!("Formular übermittelt (Antwort {}).", resp.status), repl)
                }
                Ok(resp) => (format!("Übermitteln fehlgeschlagen: Antwort {}.", resp.status), None),
                Err(e) => (format!("Übermitteln fehlgeschlagen: {e}"), None),
            };
            if let Ok(mut g) = SUBMIT_DONE.lock() {
                g.push(entry);
            }
        });
        sh.toast(&format!("Formular wird an {action} gesendet …"));
        return;
    }
    let file = if web || action.is_empty() { "daten.xml".to_string() } else { master::file_name(&action) };
    let file = if file.to_ascii_lowercase().ends_with(".xml") { file } else { format!("{file}.xml") };
    if web {
        sh.toast("Senden an Adressen geht hier nicht – die Daten werden als Datei gespeichert.");
    }
    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R1(PickR1::XFormData(mi, si))), name: crate::app::safe_file_name(&file), kind: FileKind::Any });
}

// ---------------------------------------------------------------- Makros

/// Führt ein Makro aus: die gleichnamige Befehlsfolge aus Extras ▸ Makros, sonst die im Dokument gespeicherte Kopie.
/// Rückgabe: Anzahl ausgeführter Befehle.
pub fn run_macro(w: &mut Writer, m: &MacroRef, sh: &mut Shared, ctx: &egui::Context) -> usize {
    let names = w.opts.custom.macro_by(m.name.trim()).map(|x| x.cmds.clone()).unwrap_or_else(|| m.cmds.clone());
    let cmds = custom::resolve(&names);
    if cmds.is_empty() {
        sh.toast(&format!("Das Makro „{}“ gibt es nicht (mehr).", m.name.trim()));
        return 0;
    }
    custom::play(w, &cmds, sh, ctx)
}

/// Makrofeld an `pos` (oder direkt davor) ausführen. `true` = es war ein Makrofeld.
pub fn field_click(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, pos: Pos) -> bool {
    let p = w.d.clamp(pos);
    let hit = [Some(p.o), p.o.checked_sub(1)].into_iter().flatten().find_map(|o| match w.d.para(Pos { o, ..p }).and_then(|q| q.inline_at(o)) {
        Some(Inline::Field(Field::Macro { name, cmds, .. })) => Some(MacroRef { name: name.clone(), cmds: cmds.clone() }),
        _ => None,
    });
    let Some(m) = hit else { return false };
    run_macro(w, &m, sh, ctx);
    true
}

/// Klick-Makro des Rahmens ausführen. `true` = der Rahmen hat eins.
pub fn frame_click(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, fid: u32) -> bool {
    let Some(m) = w.d.frames.get(&fid).map(|f| f.events.click.clone()).filter(|m| !m.is_empty()) else { return false };
    run_macro(w, &m, sh, ctx);
    true
}

/// Maus über bzw. verlässt Rahmen (nur im Lesemodus).
pub fn frame_hover(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, fid: Option<u32>) {
    let key = egui::Id::unique("w-macro-hover");
    let old: Option<u32> = ctx.data(|d| d.get_temp::<Option<u32>>(key)).flatten();
    if old == fid {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, fid));
    if let Some(m) = old.and_then(|o| w.d.frames.get(&o)).map(|f| f.events.out.clone()).filter(|m| !m.is_empty()) {
        run_macro(w, &m, sh, ctx);
    }
    if let Some(m) = fid.and_then(|o| w.d.frames.get(&o)).map(|f| f.events.over.clone()).filter(|m| !m.is_empty()) {
        run_macro(w, &m, sh, ctx);
    }
}

/// Beim Öffnen: „Objekt geladen“-Makros der Rahmen. Öffnet ein Makro ein Fenster, wird es gleich wieder geschlossen
/// (beim Öffnen erscheinen keine Dialoge).
pub fn fire_load(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context) {
    let ms: Vec<MacroRef> = w.d.frames.values().map(|f| f.events.load.clone()).filter(|m| !m.is_empty()).collect();
    if ms.is_empty() {
        return;
    }
    let had = w.dlg.is_some();
    for m in ms.iter().take(16) {
        run_macro(w, m, sh, ctx);
    }
    if !had {
        w.dlg = None;
    }
}

// ---------------------------------------------------------------- Schwebender Rahmen

/// Liest den Anfang der Datei eines schwebenden Rahmens als Vorschau (nur Dateien, keine Webadressen).
pub fn floating_preview(w: &mut Writer, sh: &mut Shared, id: u32) {
    let Some(FrameKind::Floating { src, .. }) = w.d.frames.get(&id).map(|f| &f.kind) else { return };
    let src = src.trim().to_string();
    let text = if src.is_empty() || src.starts_with("http://") || src.starts_with("https://") {
        String::new()
    } else {
        let f = resolve_link(w, &src);
        match files::read_any(sh, &f) {
            Ok((d, _)) => preview_text(&d),
            Err(_) => String::new(),
        }
    };
    w.apply(sh.now, |d| {
        if let Some(FrameKind::Floating { preview, .. }) = d.frames.get_mut(&id).map(|f| &mut f.kind) {
            *preview = text;
        }
    });
}

/// Die ersten Absätze eines Dokuments als Text (höchstens 20 Zeilen à 200 Zeichen).
pub fn preview_text(d: &Doc) -> String {
    d.story(BODY).blocks.iter().filter_map(|b| b.as_para()).map(|p| p.text().chars().filter(|c| *c != owndraw_core::ownwrite::OBJ).take(200).collect::<String>()).filter(|t| !t.trim().is_empty()).take(20).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vorschau_text_und_verknuepfung() {
        let mut d = Doc::new();
        if let Some(p) = d.para_mut(Pos::new(BODY, 0, 0)) {
            p.runs = vec![owndraw_core::ownwrite::Run::new("Hallo Welt", Default::default())];
        }
        assert_eq!(preview_text(&d), "Hallo Welt");
        let w = Writer::open(owndraw_core::doc::Document::default(), Some(FileRef::Path("/tmp/x/haupt.odm".into())));
        assert_eq!(resolve_link(&w, "teil.odt"), FileRef::Path("/tmp/x/teil.odt".into()));
        assert_eq!(resolve_link(&w, "/a/b.odt"), FileRef::Path("/a/b.odt".into()));
        assert!(matches!(resolve_link(&w, "srv:12"), FileRef::Uri(_)));
    }
}
