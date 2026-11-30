//! Dateien: Öffnen fremder Formate, Einfügen, Speichern unter, Export, Drucken, Teilen, Dokumentvorlagen.

use super::{Cmd, Edit, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::{FileKind, FileRef};
use crate::session;
use owndraw_core::doc::Document;
use owndraw_core::export::formats::Fmt;
use owndraw_core::ownwrite::edit::{self, Fragment};
use owndraw_core::ownwrite::io::textenc::{Encoding, Eol};
use owndraw_core::ownwrite::io::{self, web, Images};
use owndraw_core::ownwrite::pdfout::PdfExport;
use owndraw_core::ownwrite::printing::{self, CommentPrint, Plan};
use owndraw_core::ownwrite::{abstracts, layout};
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{nav, notes, render, track, Doc, FrameKind, Pos, BODY};

/// Dateiformate von OwnWrite (neben dem eigenen `.owndraw`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextFmt {
    Odt,
    Docx,
    Pdf,
    Rtf,
    Html,
    Md,
    Txt,
    /// Aktuelle Seite als Bild.
    Png,
    /// Aktuelle Seite als JPEG.
    Jpg,
    /// Aktuelle Seite als SVG.
    Svg,
    /// OpenDocument-Vorlage.
    Ott,
    /// Flaches OpenDocument (eine XML-Datei).
    Fodt,
    /// Word-Vorlage.
    Dotx,
    Xhtml,
    Epub,
    DocBook,
}

impl TextFmt {
    /// Formate für „Speichern unter“ und „Exportieren“.
    pub const ALL: [TextFmt; 16] = [
        TextFmt::Odt,
        TextFmt::Docx,
        TextFmt::Pdf,
        TextFmt::Rtf,
        TextFmt::Html,
        TextFmt::Md,
        TextFmt::Txt,
        TextFmt::Png,
        TextFmt::Jpg,
        TextFmt::Svg,
        TextFmt::Ott,
        TextFmt::Fodt,
        TextFmt::Dotx,
        TextFmt::Xhtml,
        TextFmt::Epub,
        TextFmt::DocBook,
    ];
    /// Formate, die geöffnet und eingefügt werden können.
    pub const IMPORT: [TextFmt; 6] = [TextFmt::Odt, TextFmt::Docx, TextFmt::Rtf, TextFmt::Html, TextFmt::Md, TextFmt::Txt];

    pub fn ext(self) -> &'static str {
        match self {
            TextFmt::Odt => "odt",
            TextFmt::Docx => "docx",
            TextFmt::Pdf => "pdf",
            TextFmt::Rtf => "rtf",
            TextFmt::Html => "html",
            TextFmt::Md => "md",
            TextFmt::Txt => "txt",
            TextFmt::Png => "png",
            TextFmt::Jpg => "jpg",
            TextFmt::Svg => "svg",
            TextFmt::Ott => "ott",
            TextFmt::Fodt => "fodt",
            TextFmt::Dotx => "dotx",
            TextFmt::Xhtml => "xhtml",
            TextFmt::Epub => "epub",
            TextFmt::DocBook => "xml",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TextFmt::Odt => "OpenDocument-Text (.odt)",
            TextFmt::Docx => "Word-Dokument (.docx)",
            TextFmt::Pdf => "PDF (.pdf)",
            TextFmt::Rtf => "Rich Text (.rtf)",
            TextFmt::Html => "Webseite (.html)",
            TextFmt::Md => "Markdown (.md)",
            TextFmt::Txt => "Reiner Text (.txt)",
            TextFmt::Png => "Bild der aktuellen Seite (.png)",
            TextFmt::Jpg => "Bild der aktuellen Seite (.jpg)",
            TextFmt::Svg => "Vektorbild der aktuellen Seite (.svg)",
            TextFmt::Ott => "OpenDocument-Vorlage (.ott)",
            TextFmt::Fodt => "Flaches OpenDocument (.fodt)",
            TextFmt::Dotx => "Word-Vorlage (.dotx)",
            TextFmt::Xhtml => "XHTML (.xhtml)",
            TextFmt::Epub => "E-Book (EPUB 3, .epub)",
            TextFmt::DocBook => "DocBook-XML (.xml)",
        }
    }

    /// Wofür das Format gut ist (eine Zeile für die Auswahl).
    pub fn hint(self) -> &'static str {
        match self {
            TextFmt::Odt => "OpenDocument-Format. Behält fast alles.",
            TextFmt::Docx => "Für Microsoft Word und Google Docs.",
            TextFmt::Pdf => "Zum Weitergeben und Drucken. Sieht überall gleich aus.",
            TextFmt::Rtf => "Für ältere Textprogramme.",
            TextFmt::Html => "Als Webseite in einer Datei.",
            TextFmt::Md => "Schlichter Text mit Auszeichnung, z. B. für Wikis.",
            TextFmt::Txt => "Nur der Text, ohne Formate.",
            TextFmt::Png => "Die Seite, auf der die Schreibmarke steht, als Bild.",
            TextFmt::Jpg => "Die Seite, auf der die Schreibmarke steht, als JPEG (kleiner, mit einstellbarer Qualität).",
            TextFmt::Svg => "Die Seite, auf der die Schreibmarke steht, als Vektorgrafik.",
            TextFmt::Ott => "Als Vorlage für neue OpenDocument-Texte.",
            TextFmt::Fodt => "Alles in einer lesbaren XML-Datei, gut für Versionsverwaltung.",
            TextFmt::Dotx => "Als Vorlage für neue Word-Dokumente.",
            TextFmt::Xhtml => "Webseite als strenges XML in einer Datei.",
            TextFmt::Epub => "Für E-Book-Leser; Überschriften werden zum Inhaltsverzeichnis.",
            TextFmt::DocBook => "Technische Dokumentation als DocBook-XML.",
        }
    }

    pub fn from_ext(e: &str) -> Option<TextFmt> {
        match e.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
            "odt" | "ott" | "fodt" => Some(TextFmt::Odt),
            "docx" | "dotx" | "docm" => Some(TextFmt::Docx),
            "rtf" => Some(TextFmt::Rtf),
            "html" | "htm" | "xhtml" => Some(TextFmt::Html),
            "md" | "markdown" => Some(TextFmt::Md),
            "txt" | "text" | "log" | "csv" => Some(TextFmt::Txt),
            "pdf" => Some(TextFmt::Pdf),
            "png" => Some(TextFmt::Png),
            _ => None,
        }
    }

    /// Vom Administrator ausgeschaltet?
    pub fn locked(self) -> bool {
        use owndraw_core::features as f;
        match self {
            TextFmt::Docx | TextFmt::Dotx => crate::locks::locked(f::OFFICE_WORD),
            TextFmt::Pdf | TextFmt::Png | TextFmt::Jpg | TextFmt::Svg => false,
            _ => crate::locks::locked(f::OFFICE_FORMATS),
        }
    }

    fn kind(self) -> FileKind {
        match self {
            TextFmt::Pdf => FileKind::Export(Fmt::Pdf),
            TextFmt::Docx => FileKind::Export(Fmt::Docx),
            TextFmt::Png => FileKind::Png,
            TextFmt::Jpg => FileKind::Export(Fmt::Jpeg),
            TextFmt::Svg => FileKind::Export(Fmt::Svg),
            TextFmt::Html => FileKind::Export(Fmt::Html),
            _ => FileKind::Any,
        }
    }
}

/// Wofür der System-Dialog „Datei wählen“ geöffnet wurde.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    /// Speichern in einem fremden Format.
    Export(TextFmt),
    /// Alle Serienbriefe als ein PDF.
    MergePdf,
    /// Serienbriefe als E-Mails (.eml) in einem ZIP.
    MergeMail,
    /// Text aus Datei an der Schreibmarke einfügen.
    Insert,
    /// Bild einfügen.
    Image,
    /// Ausgewähltes Bild ersetzen bzw. speichern.
    ReplaceImage(u32),
    SaveImage(u32),
    /// Mit dieser (älteren) Fassung vergleichen.
    Compare,
    /// Formatvorlagen aus einem Dokument übernehmen.
    LoadStyles,
    /// Datenquelle für Serienbriefe (CSV).
    MergeData,
    /// Weitere Datenquelle (CSV oder vCard) neben den vorhandenen.
    DataAdd,
    /// Adressbuch (vCard oder CSV) als aktive Datenquelle.
    AddressBook,
    /// Bild für das Steuerelement `Writer::ctl_pick`.
    ControlImage,
    /// Datei für die Dateiauswahl `Writer::ctl_pick`.
    ControlFile,
    /// Formulardaten (CSV oder JSON) speichern.
    FormData,
    /// Bild für eine Bildfläche (Flächen-Editor).
    FillImage,
    /// Bild zu einem eigenen Thema der Galerie hinzufügen (Nummer des Themas).
    GalleryImage(usize),
    /// Bild verknüpfen (Verknüpfung mit der Datei, Bild des Objekts ersetzen).
    LinkImage(u32),
    /// Bild als Aufzählungszeichen (Dialog „Aufzählung und Nummerierung“).
    BulletImage,
    /// Dokument zusammenführen: dessen Änderungen übernehmen.
    MergeDoc,
    /// HTML-Dokument aus Kapiteln (ZIP), Gliederungsebene der Dateiteilung.
    HtmlDocs(u8),
    /// Datei, mit der der Bereich verknüpft wird.
    SectionLink(u32),
    /// Konkordanzdatei für den Verzeichnisdialog.
    Concordance,
    /// Anderes Dokument als Ausgangsdokument des Serienbriefs (ersetzt den Text, die Datenquelle bleibt).
    MergeBase,
}

/// Zuletzt gewählte Einstellungen für Export und Druck.
#[derive(Clone, Debug)]
pub struct ExportOpts {
    pub pdf: PdfExport,
    /// Seitenbereich für PDF („1-3,5“), leer = alle.
    pub pdf_range: String,
    pub enc: Encoding,
    pub eol: Eol,
    /// JPEG-Qualität der Seitenbilder (1–100).
    pub jpg: u8,
}

impl Default for ExportOpts {
    fn default() -> Self {
        ExportOpts { pdf: PdfExport::default(), pdf_range: String::new(), enc: Encoding::Utf8, eol: Eol::Lf, jpg: 85 }
    }
}

/// Auftrag an den Druck (aus dem Druckdialog).
#[derive(Clone, Debug, Default)]
pub struct PrintJob {
    pub plan: Plan,
    pub comments: CommentPrint,
    /// Ausgeblendeten Text mitdrucken.
    pub hidden: bool,
    /// Platzhalter-Felder mitdrucken.
    pub placeholders: bool,
    /// Endfassung: alle Änderungen angenommen, ohne Markierungen (Vorgabe aus den Optionen).
    pub final_draft: bool,
}

/// Datei-Befehle. `true` = erledigt.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    let open = |sh: &mut Shared, p: Pick, kinds: Vec<FileKind>| sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(p), kinds });
    match c {
        Cmd::NewDoc => {
            // Standardvorlage aus „Vorlagen verwalten“ öffnet direkt
            let name = w.opts.default_template.clone();
            let doc = if name.is_empty() {
                None
            } else if let Some(d) = user_template(sh, &name) {
                Some(d)
            } else if owndraw_core::ownwrite::templates::TEMPLATES.iter().any(|(n, _)| *n == name) {
                let today = crate::session::rfc3339_now();
                Some(owndraw_core::ownwrite::templates::template(&name, &w.author, today.get(..10).unwrap_or("2026-01-01")))
            } else {
                None
            };
            match doc {
                Some(d) => new_from_doc(sh, d, Images::new(), &name),
                None => sh.reqs.push(Req::NewDialog),
            }
        }
        Cmd::Open => sh.reqs.push(Req::PickOpen { purpose: PickPurpose::OpenDoc, kinds: super::open_kinds() }),
        Cmd::Save => {
            w.flush(sh);
            if w.autosave.error().is_none() {
                sh.toast(if w.doc.meta.read_only { "Schreibgeschützt – bitte „Kopie speichern …“ benutzen." } else { "Gespeichert" });
            }
        }
        Cmd::SaveCopy => sh.reqs.push(Req::PickSave { purpose: PickPurpose::SaveCopy, name: format!("{} (Kopie).owndraw", crate::app::safe_file_name(w.name())), kind: FileKind::Owndraw }),
        Cmd::ExportDocx => pick_export(w, sh, TextFmt::Docx),
        Cmd::ExportOdt => pick_export(w, sh, TextFmt::Odt),
        Cmd::PrintPreview => {
            w.view.preview = !w.view.preview;
            if w.view.preview {
                w.view.page_view = w.view.page_view.max(1);
            }
        }
        Cmd::Share => {
            let name = format!("{}.pdf", crate::app::safe_file_name(w.name()));
            match export_bytes(w, TextFmt::Pdf).and_then(|b| sh.platform.share_file(&name, "application/pdf", &b)) {
                Ok(()) => {}
                Err(e) => sh.toast_for(&e, 4.0),
            }
        }
        Cmd::Image => open(sh, Pick::Image, vec![FileKind::Image]),
        Cmd::InsertFile => open(sh, Pick::Insert, vec![FileKind::Any]),
        Cmd::ReplaceImage => match w.sel_image() {
            Some(id) => open(sh, Pick::ReplaceImage(id), vec![FileKind::Image]),
            None => return true,
        },
        Cmd::SaveImage => {
            let Some(id) = w.sel_image() else { return true };
            let name = w.d.frames.get(&id).map(|f| if f.name.is_empty() { "Bild".to_string() } else { f.name.clone() }).unwrap_or_default();
            sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::SaveImage(id)), name: format!("{}.png", crate::app::safe_file_name(&name)), kind: FileKind::Png });
        }
        Cmd::LoadStyles | Cmd::LoadStylesFile => open(sh, Pick::LoadStyles, vec![FileKind::Any]),
        Cmd::Compare => open(sh, Pick::Compare, vec![FileKind::Any]),
        Cmd::MergeDoc => open(sh, Pick::MergeDoc, vec![FileKind::Any]),
        Cmd::Reload => reload(w, sh),
        Cmd::LinkImage => match w.sel_image() {
            Some(id) => open(sh, Pick::LinkImage(id), vec![FileKind::Image]),
            None => sh.toast("Wähle zuerst ein Bild aus."),
        },
        Cmd::UnlinkImage => match w.sel_image() {
            Some(id) => {
                w.apply(sh.now, |d| {
                    if let Some(FrameKind::Image(im)) = d.frames.get_mut(&id).map(|fr| &mut fr.kind) {
                        im.src.clear();
                    }
                });
                sh.toast("Das Bild ist jetzt nur noch im Dokument gespeichert.");
            }
            None => sh.toast("Wähle zuerst ein Bild aus."),
        },
        Cmd::UpdateImageLinks => {
            let (ok, bad) = update_links(w, sh);
            sh.toast(&match (ok, bad) {
                (0, 0) => "Keine verknüpften Bilder im Dokument.".to_string(),
                (n, 0) => format!("{n} verknüpfte Bilder aktualisiert."),
                (n, b) => format!("{n} aktualisiert, {b} nicht lesbar (Datei fehlt?). Das eingebettete Bild bleibt erhalten."),
            });
        }
        Cmd::OpenRecent(n) => match w.recent_docs.get(n.max(0) as usize) {
            Some((_, f)) => sh.reqs.push(Req::OpenFile(f.clone())),
            None => sh.toast("Dieses Dokument ist nicht mehr in der Liste."),
        },
        Cmd::PreviewBrowser => preview_browser(w, sh),
        Cmd::OutlineClip => {
            let t = abstracts::outline_text(&w.d, 10);
            if t.trim().is_empty() {
                sh.toast("Das Dokument hat keine Überschriften.");
            } else {
                ctx.copy_text(t);
                sh.toast("Gliederung in die Zwischenablage kopiert");
            }
        }
        _ => return false,
    }
    true
}

/// Fragt nach dem Speicherort für ein fremdes Format.
pub fn pick_export(w: &Writer, sh: &mut Shared, f: TextFmt) {
    if f.locked() {
        sh.toast(crate::locks::HINT);
        return;
    }
    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::Export(f)), name: format!("{}.{}", crate::app::safe_file_name(w.name()), f.ext()), kind: f.kind() });
}

/// Fragt nach dem Speicherort für das Serienbrief-PDF.
pub fn pick_merge_pdf(w: &Writer, sh: &mut Shared) {
    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::MergePdf), name: format!("{} (Serienbrief).pdf", crate::app::safe_file_name(w.name())), kind: FileKind::Export(Fmt::Pdf) });
}

/// Je Datensatz mit Adresse eine .eml-Datei (Name, Inhalt). Der Text ist der Serienbrief dieses Datensatzes als Nur-Text.
pub fn merge_mails(w: &Writer, to_field: &str, subject: &str, from: &str, range: Option<(usize, usize)>) -> Vec<(String, String)> {
    use owndraw_core::ownwrite::mailout;
    let Some(data) = w.d.merge.as_ref() else { return Vec::new() };
    let Some(ti) = data.head.iter().position(|h| h.eq_ignore_ascii_case(to_field)) else { return Vec::new() };
    let (a, b) = range.map(|(a, b)| (a.max(1) - 1, b.min(data.rows.len()))).unwrap_or((0, data.rows.len()));
    let mut out = Vec::new();
    for i in a..b.max(a) {
        let to = data.rows.get(i).and_then(|r| r.get(ti)).map(|s| s.trim().to_string()).unwrap_or_default();
        // ausgeschlossene Empfänger bekommen keine E-Mail
        if to.is_empty() || data.skip.contains(&i) {
            continue;
        }
        let mut d = w.d.clone();
        if let Some(m) = d.merge.as_mut() {
            m.rows = vec![m.rows[i].clone()];
            m.skip.clear();
        }
        let text = mailout::doc_text(&owndraw_core::ownwrite::merge::merge_all(&d));
        out.push((format!("{:03} {}.eml", i + 1, mailout::safe_name(&to)), mailout::eml(from, &to, subject, &text)));
    }
    out
}

/// Fragt nach dem Speicherort für die E-Mails (ZIP).
pub fn pick_merge_mail(w: &mut Writer, sh: &mut Shared, job: (String, String, String, Option<(usize, usize)>)) {
    w.mail_job = Some(job);
    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::MergeMail), name: format!("{} (E-Mails).zip", crate::app::safe_file_name(w.name())), kind: FileKind::Any });
}

/// Fragt nach einer weiteren Datenquelle (CSV oder vCard) bzw. nach einem Adressbuch.
pub fn pick_data_source(sh: &mut Shared, address_book: bool) {
    let p = if address_book { Pick::AddressBook } else { Pick::DataAdd };
    sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(p), kinds: vec![FileKind::Any] });
}

/// Liest eine Datenquelle: vCard (.vcf) oder CSV, Name = Dateiname ohne Endung.
pub fn read_source(name: &str, bytes: &[u8]) -> owndraw_core::ownwrite::MergeData {
    let text = io::text::decode_text(bytes);
    let ext = ext_of(name);
    let mut data = if ext == "vcf" || text.trim_start().to_uppercase().starts_with("BEGIN:VCARD") {
        owndraw_core::ownwrite::merge::from_vcard(&text)
    } else {
        owndraw_core::ownwrite::MergeData::from_csv(&text)
    };
    data.name = match name.rsplit_once('.') {
        Some((n, _)) if !n.is_empty() => n.to_string(),
        _ => name.to_string(),
    };
    data
}

/// Liest eine Datei als Datenquelle; `book`: wird die aktive, sonst eine weitere.
fn add_source(w: &mut Writer, sh: &mut Shared, f: &FileRef, book: bool) -> Result<String, String> {
    let now = sh.now;
    let b = sh.platform.read(f).map_err(|e| e.to_string())?;
    let data = read_source(&f.display_name(), &b);
    if data.head.is_empty() {
        return Err("Die Datei enthält keine Daten.".to_string());
    }
    let (rows, cols) = (data.rows.len(), data.head.len());
    w.apply(now, |d| {
        if book || d.merge.is_none() {
            if let Some(old) = d.merge.replace(data) {
                if !old.head.is_empty() {
                    d.data_sources.push(old);
                }
            }
        } else {
            d.data_sources.push(data);
        }
    });
    Ok(format!("Datenquelle geladen: {rows} Datensätze, {cols} Felder"))
}

/// Fragt nach der Datenquelle (CSV) für Serienbriefe.
pub fn pick_merge_data(sh: &mut Shared) {
    sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::MergeData), kinds: vec![FileKind::Any] });
}

/// Erzeugt das PDF für einen Druckauftrag (Seitenbereich, Anordnung, Kommentare, versteckter Text, Platzhalter).
pub fn print_pdf_bytes(w: &mut Writer, job: &PrintJob) -> Vec<u8> {
    // Immer der Seitensatz (auch im Weblayout); Objekte mit „Nicht drucken“ behalten ihren Platz, werden aber nicht gezeichnet
    let mut cx = owndraw_core::ownwrite::Cx { print: true, ..w.cx() };
    cx.show_hidden = job.hidden;
    let mut d = printing::prepare_doc(&w.d, job.placeholders);
    if job.final_draft {
        track::accept(&mut d, track::Which::All);
    }
    let lay = layout::layout(&d, &cx);
    let o = PdfExport { bookmarks: false, links: true, ..PdfExport::default() };
    owndraw_core::ownwrite::pdfout::render_pdf(&d, &lay, w.name(), &w.doc.images.files, &o, Some(&job.plan), job.comments)
}

/// Druckt mit den Einstellungen des Druckdialogs.
pub fn print_job(w: &mut Writer, sh: &mut Shared, job: &PrintJob) {
    let name = format!("{}.pdf", crate::app::safe_file_name(w.name()));
    let pdf = print_pdf_bytes(w, job);
    match sh.platform.print_pdf(&name, &pdf) {
        Ok(m) => {
            // „Gedruckt am“ für das Dokumentinfo-Feld merken
            w.d.meta.printed = session::rfc3339_now().chars().take(10).collect();
            w.touch(sh.now);
            sh.toast(&m)
        }
        Err(e) => sh.toast_for(&e, 4.0),
    }
}

/// „Neu laden“: das Dokument aus der Datei lesen und die jetzige Fassung ersetzen (Rückgängig bringt sie zurück).
fn reload(w: &mut Writer, sh: &mut Shared) {
    let Some(f) = w.file().cloned() else {
        sh.toast("Das Dokument ist noch nicht gespeichert – es gibt nichts neu zu laden.");
        return;
    };
    match read_any(sh, &f) {
        Ok((d, imgs)) => {
            let now = sh.now;
            w.begin(Edit::Other, now);
            w.d = d;
            w.doc.images.files = imgs;
            let p = nav::story_start(&w.d, BODY);
            w.place(p);
            w.changed(now);
            sh.toast("Neu geladen");
        }
        Err(e) => sh.toast_for(&format!("Neu laden fehlgeschlagen: {e}"), 4.5),
    }
}

/// Vorschau im Webbrowser: HTML-Seite ablegen und öffnen (im Browser-Betrieb als Download).
fn preview_browser(w: &mut Writer, sh: &mut Shared) {
    let name = format!("{}.html", crate::app::safe_file_name(w.name()));
    let bytes = io::html::export(&w.d, &w.doc.images.files, w.name()).into_bytes();
    if crate::platform::WEB {
        match sh.platform.share_file(&name, "text/html", &bytes) {
            Ok(()) => {}
            Err(e) => sh.toast_for(&e, 4.0),
        }
        return;
    }
    let dir = sh.platform.cache_dir().join("vorschau");
    let p = dir.join(&name);
    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&p, &bytes)) {
        Ok(()) => {
            sh.platform.open_url(&p.display().to_string());
            sh.toast("Vorschau im Webbrowser geöffnet");
        }
        Err(e) => sh.toast_for(&format!("Vorschau fehlgeschlagen: {e}"), 4.0),
    }
}

/// Dokument als Anhang einer E-Mail senden (Teilen-Dialog des Systems, sonst Mailprogramm mit Anhang oder `mailto:`).
pub fn send_mail(w: &mut Writer, sh: &mut Shared, f: TextFmt, to: &str, subject: &str) {
    if f.locked() {
        sh.toast(crate::locks::HINT);
        return;
    }
    let bytes = match export_bytes(w, f) {
        Ok(b) => b,
        Err(e) => {
            sh.toast_for(&e, 4.0);
            return;
        }
    };
    let name = format!("{}.{}", crate::app::safe_file_name(w.name()), f.ext());
    let mime = match f {
        TextFmt::Pdf => "application/pdf",
        TextFmt::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        _ => "application/vnd.oasis.opendocument.text",
    };
    if sh.platform.share_file(&name, mime, &bytes).is_ok() {
        return;
    }
    let dir = sh.platform.cache_dir().join("senden");
    let p = dir.join(&name);
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&p, &bytes)) {
        sh.toast_for(&format!("Senden fehlgeschlagen: {e}"), 4.0);
        return;
    }
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    {
        let mut cmd = std::process::Command::new("xdg-email");
        cmd.arg("--subject").arg(subject).arg("--attach").arg(&p);
        if !to.trim().is_empty() {
            cmd.arg(to.trim());
        }
        if cmd.spawn().is_ok() {
            sh.toast("E-Mail mit Anhang wird vorbereitet");
            return;
        }
    }
    sh.platform.open_url(&mailto_url(to, subject, &format!("Der Anhang liegt hier: {}", p.display())));
    sh.toast_for(&format!("Mailprogramm geöffnet – bitte die Datei „{}“ selbst anhängen.", p.display()), 6.0);
}

/// `mailto:`-Adresse mit Prozent-Kodierung.
pub fn mailto_url(to: &str, subject: &str, body: &str) -> String {
    fn enc(s: &str) -> String {
        let mut o = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                o.push(b as char);
            } else {
                o.push_str(&format!("%{b:02X}"));
            }
        }
        o
    }
    format!("mailto:{}?subject={}&body={}", enc(to.trim()).replace("%40", "@"), enc(subject), enc(body))
}

/// Dokument in einem fremden Format (Einstellungen: `w.zu.xo`).
pub fn export_bytes(w: &mut Writer, f: TextFmt) -> Result<Vec<u8>, String> {
    let name = w.name().to_string();
    let page = w.cur_page();
    let lay = w.print_layout();
    let xo = w.zu.xo.clone();
    let imgs = &w.doc.images.files;
    match f {
        TextFmt::Odt => io::odt::export(&w.d, imgs),
        TextFmt::Ott => io::odt::export_template(&w.d, imgs),
        TextFmt::Fodt => io::odt::export_flat(&w.d, imgs),
        TextFmt::Docx => io::docx::export(&w.d, imgs),
        TextFmt::Dotx => io::docx::export_template(&w.d, imgs),
        TextFmt::Rtf => Ok(io::rtf::export(&w.d, imgs)),
        TextFmt::Html => Ok(io::html::export(&w.d, imgs, &name).into_bytes()),
        TextFmt::Xhtml => Ok(web::export_xhtml(&w.d, imgs, &name).into_bytes()),
        TextFmt::Epub => web::export_epub(&w.d, imgs, &name),
        TextFmt::DocBook => Ok(web::export_docbook(&w.d, imgs).into_bytes()),
        TextFmt::Md => Ok(io::text::export_markdown(&w.d, imgs).into_bytes()),
        TextFmt::Txt => Ok(io::textenc::export(&w.d, xo.enc, xo.eol)),
        TextFmt::Pdf => {
            let pages = if xo.pdf_range.trim().is_empty() { Vec::new() } else { printing::parse_pages(&xo.pdf_range, lay.pages.len())? };
            let plan = Plan { pages, ..Plan::default() };
            Ok(owndraw_core::ownwrite::pdfout::render_pdf(&w.d, &lay, &name, imgs, &xo.pdf, Some(&plan), CommentPrint::None))
        }
        TextFmt::Png => render::page_png(&w.d, &lay, page, 2.0, imgs).ok_or_else(|| "Die Seite konnte nicht gezeichnet werden".to_string()),
        TextFmt::Jpg => render::page_jpg(&w.d, &lay, page, 2.0, imgs, xo.jpg).ok_or_else(|| "Die Seite konnte nicht gezeichnet werden".to_string()),
        TextFmt::Svg => {
            if page >= lay.pages.len() {
                return Err("Die Seite konnte nicht gezeichnet werden".to_string());
            }
            Ok(render::svg_page(&w.d, &lay, page, imgs).into_bytes())
        }
    }
}

/// Liest ein fremdes Format (`ext` ohne Punkt).
pub fn import_bytes(bytes: &[u8], ext: &str) -> Result<(Doc, Images), String> {
    match TextFmt::from_ext(ext) {
        Some(TextFmt::Odt) => io::odt::import(bytes),
        Some(TextFmt::Docx) => io::docx::import(bytes),
        Some(TextFmt::Rtf) => io::rtf::import(bytes),
        Some(TextFmt::Html) => Ok(io::html::import(&io::text::decode_text(bytes))),
        Some(TextFmt::Md) => Ok((io::text::import_markdown(&io::text::decode_text(bytes)), Images::new())),
        Some(TextFmt::Txt) => Ok((io::text::import_text(&io::text::decode_text(bytes)), Images::new())),
        _ => Err(format!("Das Format „.{ext}“ kann nicht geöffnet werden (geht: odt, docx, rtf, html, md, txt).")),
    }
}

/// Endung eines Dateinamens (klein).
pub fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Textdokument aus einer fremden Datei (Öffnen von der Startseite).
pub fn doc_from_bytes(bytes: &[u8], name: &str, ext: &str) -> Result<Document, String> {
    let (d, imgs) = import_bytes(bytes, ext)?;
    Ok(document(d, imgs, name))
}

/// Hüllt ein Textdokument in eine `.owndraw`-Datei-Hülle.
pub fn document(mut d: Doc, imgs: Images, name: &str) -> Document {
    d.repair();
    let mut doc = Document::new_text(name);
    for (file, bytes) in imgs {
        doc.images.files.entry(file).or_insert(bytes);
    }
    doc.text = Some(d.to_json());
    doc
}

/// Neues Dokument aus einer Vorlage oder einem erzeugten Dokument (Umschlag, Etiketten) in einem neuen Fenster-Schritt:
/// Die App fragt nach dem Speicherort und öffnet es.
pub fn new_from_doc(sh: &mut Shared, d: Doc, imgs: Images, name: &str) {
    sh.reqs.push(Req::NewText(Box::new(document(d, imgs, name))));
}

/// Bilder eines fremden Dokuments in dieses übernehmen und die Verweise im Ausschnitt anpassen.
fn adopt_images(w: &mut Writer, frag: &mut Fragment, imgs: Images) {
    for f in frag.frames.values_mut() {
        if let FrameKind::Image(im) = &mut f.kind {
            if let Some(bytes) = imgs.get(&im.file) {
                let ext = ext_of(&im.file);
                im.file = w.doc.images.add(bytes.clone(), if ext.is_empty() { "png" } else { &ext });
            }
        }
    }
}

/// Fügt ein ganzes Dokument an der Schreibmarke ein (fehlende Formatvorlagen kommen mit).
pub fn insert_doc(w: &mut Writer, other: Doc, imgs: Images, now: f64) {
    let (a, b) = (Pos::new(BODY, 0, 0), other.end(BODY));
    let mut frag = edit::copy(&other, a, b);
    adopt_images(w, &mut frag, imgs);
    w.begin(Edit::Other, now);
    styleops::load_styles(&mut w.d, &other, &[StyleKind::Para, StyleKind::Char, StyleKind::List, StyleKind::Frame, StyleKind::Table], false);
    w.delete_sel();
    let p = edit::insert_fragment(&mut w.d, w.cur, &frag);
    w.set_cur(p, false);
    w.changed(now);
}

/// Ersetzt den ganzen Inhalt durch `other` (Ausgangsdokument des Serienbriefs); die Datenquelle des Serienbriefs bleibt.
/// Ein Rückgängig-Schritt.
pub fn replace_base(w: &mut Writer, other: Doc, imgs: Images, now: f64) {
    let mut nd = other;
    for fr in nd.frames.values_mut() {
        if let FrameKind::Image(im) = &mut fr.kind {
            if let Some(bytes) = imgs.get(&im.file) {
                let ext = ext_of(&im.file);
                im.file = w.doc.images.add(bytes.clone(), if ext.is_empty() { "png" } else { &ext });
            }
        }
    }
    w.begin(Edit::Other, now);
    nd.merge = w.d.merge.take();
    nd.repair();
    w.d = nd;
    let p = owndraw_core::ownwrite::nav::story_start(&w.d, owndraw_core::ownwrite::BODY);
    w.set_cur(p, false);
    w.changed(now);
}

/// Liest ein Textdokument beliebigen Formats (auch `.owndraw`).
fn read_any(sh: &Shared, f: &FileRef) -> Result<(Doc, Images), String> {
    let name = f.display_name();
    let ext = ext_of(&name);
    let bytes = sh.platform.read(f).map_err(|e| format!("Datei konnte nicht gelesen werden: {e}"))?;
    if ext == "owndraw" {
        let mut doc = owndraw_core::doc::read_owndraw(&bytes).map_err(|e| format!("Datei konnte nicht gelesen werden: {e}"))?;
        let Some(v) = doc.text.take() else { return Err("Das ist kein Textdokument.".into()) };
        return Ok((Doc::from_json(&v), std::mem::take(&mut doc.images.files)));
    }
    import_bytes(&bytes, &ext)
}

/// Verknüpfung eines Bereichs als Text: Pfad oder Adresse der Datei.
fn link_of(f: &FileRef) -> String {
    match f {
        FileRef::Path(p) => p.to_string_lossy().into_owned(),
        FileRef::Uri(u) => u.clone(),
    }
}

/// Liest die mit dem Bereich verknüpfte Datei neu ein („Aktualisieren“). Bilder der Datei werden nicht übernommen.
pub fn update_section_link(w: &mut Writer, sh: &mut Shared, id: u32) -> Result<(), String> {
    let link = w.d.sections.get(&id).map(|s| s.link.trim().to_string()).unwrap_or_default();
    if link.is_empty() {
        return Err("Der Bereich ist mit keiner Datei verknüpft.".into());
    }
    let f = if link.contains("://") || link.starts_with("content:") || link.starts_with("srv:") { FileRef::Uri(link) } else { FileRef::Path(link.into()) };
    let (src, _) = read_any(sh, &f).map_err(|e| format!("{e} – auf diesem Gerät lässt sich die Datei nur über „Datei wählen …“ neu verknüpfen."))?;
    w.prot_ok = true;
    w.apply(sh.now, |d| notes::replace_section_content(d, id, &src));
    Ok(())
}

/// Ergebnis eines System-Dialogs.
pub fn apply_pick(w: &mut Writer, sh: &mut Shared, purpose: PickPurpose, f: FileRef) {
    let now = sh.now;
    let write = |sh: &Shared, b: &[u8]| sh.platform.write_atomic(&f, b).map_err(|e| crate::autosave::describe_error(&e, &f.display_name()));
    let res: Result<String, String> = match purpose {
        PickPurpose::Export(Fmt::Docx) => export_bytes(w, TextFmt::Docx).and_then(|b| write(sh, &b)).map(|_| "Word-Datei gespeichert".into()),
        PickPurpose::Export(_) => export_bytes(w, TextFmt::Pdf).and_then(|b| write(sh, &b)).map(|_| "PDF gespeichert".into()),
        PickPurpose::SaveCopy => session::save_copy_as(&*sh.platform, &w.snapshot_doc(), &f).map(|_| "Kopie gespeichert".into()),
        PickPurpose::ImportImage | PickPurpose::Writer(Pick::Image) => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| w.insert_image_bytes(&b, now)).map(|_| "Bild eingefügt".into()),
        PickPurpose::Writer(p) => match p {
            Pick::Export(tf) => export_bytes(w, tf).and_then(|b| write(sh, &b)).map(|_| format!("Gespeichert als {}", tf.ext().to_uppercase())),
            Pick::MergePdf => {
                let all = owndraw_core::ownwrite::merge::merge_all(&w.d);
                let lay = owndraw_core::ownwrite::layout::layout(&all, &owndraw_core::ownwrite::Cx { print: true, ..w.cx() });
                let pdf = render::pdf(&all, &lay, w.name(), &w.doc.images.files);
                write(sh, &pdf).map(|_| "Serienbriefe gespeichert".into())
            }
            Pick::MergeMail => match w.mail_job.take() {
                Some((to_field, subject, from, range)) => {
                    let mails = merge_mails(w, &to_field, &subject, &from, range);
                    if mails.is_empty() {
                        Err("Keine Datensätze mit Adresse.".into())
                    } else {
                        let n = mails.len();
                        write(sh, &owndraw_core::ownwrite::mailout::zip_files(&mails)).map(|_| format!("{n} E-Mails gespeichert"))
                    }
                }
                None => Err("Kein E-Mail-Auftrag.".into()),
            },
            Pick::Insert => read_any(sh, &f).map(|(d, imgs)| {
                insert_doc(w, d, imgs, now);
                "Eingefügt".into()
            }),
            Pick::Image => unreachable!(),
            Pick::FillImage => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| {
                image::load_from_memory(&b).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
                let ext = ext_of(&f.display_name());
                let name = w.doc.images.add(b, if ext.is_empty() { "png" } else { &ext });
                w.fill_img = Some(name);
                Ok("Bild für die Fläche gewählt".into())
            }),
            Pick::GalleryImage(t) => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| {
                let name = f.display_name();
                let src = match &f {
                    FileRef::Path(p) => p.to_string_lossy().to_string(),
                    FileRef::Uri(u) => u.clone(),
                };
                super::sidebar::gallery::add_user_image(sh, t, name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&name), &b, &src)?;
                w.side.gallery.themes = None;
                Ok("Bild zum Thema hinzugefügt".into())
            }),
            Pick::LinkImage(id) => link_image(w, sh, id, &f).map(|_| "Bild verknüpft".into()),
            Pick::BulletImage => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| {
                image::load_from_memory(&b).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
                let ext = ext_of(&f.display_name());
                let name = w.doc.images.add(b, if ext.is_empty() { "png" } else { &ext });
                w.bullet_img = Some(name);
                Ok("Bild für das Aufzählungszeichen gewählt".into())
            }),
            Pick::ReplaceImage(id) => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| {
                let img = image::load_from_memory(&b).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
                let ext = ext_of(&f.display_name());
                let name = w.doc.images.add(b, if ext.is_empty() { "png" } else { &ext });
                w.apply(now, |d| {
                    if let Some(FrameKind::Image(im)) = d.frames.get_mut(&id).map(|fr| &mut fr.kind) {
                        im.file = name;
                        im.crop = [0.0; 4];
                        im.nat_w = img.width() as f32 * 0.75;
                        im.nat_h = img.height() as f32 * 0.75;
                    }
                });
                Ok("Bild ersetzt".into())
            }),
            Pick::SaveImage(id) => match w.d.frames.get(&id).map(|fr| &fr.kind) {
                Some(FrameKind::Image(im)) => match w.doc.images.files.get(&im.file) {
                    Some(b) => write(sh, b).map(|_| "Bild gespeichert".into()),
                    None => Err("Die Bilddaten fehlen im Dokument.".into()),
                },
                _ => Err("Kein Bild ausgewählt.".into()),
            },
            Pick::Compare => read_any(sh, &f).map(|(old, _)| {
                let time = session::rfc3339_now();
                let author = w.author.clone();
                w.begin(Edit::Other, now);
                w.d = track::compare(&old, &w.d, &author, &time);
                w.view.show_changes = true;
                let p = nav::story_start(&w.d, BODY);
                w.set_cur(p, false);
                w.changed(now);
                let n = track::changes(&w.d).len();
                if n == 0 { "Keine Unterschiede gefunden".into() } else { format!("{n} Unterschiede als Änderungen markiert") }
            }),
            Pick::LoadStyles => read_any(sh, &f).map(|(other, _)| {
                w.dlg = Some(Box::new(super::dialogs::tools::LoadStylesDlg::new(other)));
                "Wähle, welche Vorlagen übernommen werden.".to_string()
            }),
            Pick::ControlImage => match w.ctl_pick.take() {
                Some(pos) => sh.platform.read(&f).map_err(|e| e.to_string()).and_then(|b| {
                    image::load_from_memory(&b).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
                    let ext = ext_of(&f.display_name());
                    let name = w.doc.images.add(b, if ext.is_empty() { "png" } else { &ext });
                    w.apply(now, |d| owndraw_core::ownwrite::forms::edit_control(d, pos, |c| c.img = name));
                    Ok("Bild übernommen".into())
                }),
                None => Err("Kein Steuerelement gewählt.".into()),
            },
            Pick::ControlFile => match w.ctl_pick.take() {
                Some(pos) => {
                    let name = f.display_name();
                    w.apply(now, |d| owndraw_core::ownwrite::forms::edit_control(d, pos, |c| c.value = name));
                    Ok("Datei gewählt".into())
                }
                None => Err("Kein Steuerelement gewählt.".into()),
            },
            Pick::FormData => {
                let (text, _) = owndraw_core::ownwrite::forms::export(&w.d);
                write(sh, text.as_bytes()).map(|_| "Formulardaten gespeichert".into())
            }
            Pick::MergeDoc => read_any(sh, &f).map(|(other, _)| {
                let time = session::rfc3339_now();
                let author = w.author.clone();
                w.begin(Edit::Other, now);
                let (d, n) = track::merge_document(&w.d, &other, &author, &time);
                w.d = d;
                w.view.show_changes = true;
                w.changed(now);
                if n == 0 { "Das andere Dokument bringt keine Änderungen mit".into() } else { format!("{n} Änderungen übernommen – unter „Änderungen verwalten“ annehmen oder ablehnen") }
            }),
            Pick::HtmlDocs(level) => web::export_html_chapters(&w.d, &w.doc.images.files, level).and_then(|b| write(sh, &b).map_err(|e| e.to_string())).map(|_| "HTML-Dokument gespeichert".into()),
            Pick::SectionLink(id) => read_any(sh, &f).map(|(src, _)| {
                let link = link_of(&f);
                w.prot_ok = true;
                w.apply(now, |d| {
                    notes::replace_section_content(d, id, &src);
                    if let Some(sec) = d.sections.get_mut(&id) {
                        sec.link = link;
                    }
                });
                "Bereich mit der Datei verknüpft".into()
            }),
            Pick::Concordance => sh.platform.read(&f).map_err(|e| e.to_string()).map(|b| {
                let text = io::text::decode_text(&b);
                let n = owndraw_core::ownwrite::index::parse_concordance(&text).len();
                w.concord_in = Some((f.display_name(), text));
                format!("Konkordanzdatei geladen: {n} Begriffe")
            }),
            Pick::DataAdd => add_source(w, sh, &f, false),
            Pick::AddressBook => add_source(w, sh, &f, true),
            Pick::MergeBase => read_any(sh, &f).map(|(d, imgs)| {
                replace_base(w, d, imgs, now);
                "Ausgangsdokument übernommen – die Datenquelle bleibt erhalten".into()
            }),
            Pick::MergeData => sh.platform.read(&f).map_err(|e| e.to_string()).map(|b| {
                let data = owndraw_core::ownwrite::MergeData::from_csv(&io::text::decode_text(&b));
                let (rows, cols) = (data.rows.len(), data.head.len());
                w.apply(now, |d| d.merge = Some(data));
                format!("Datenquelle geladen: {rows} Datensätze, {cols} Felder")
            }),
        },
        _ => return,
    };
    match res {
        Ok(m) => sh.toast(&m),
        Err(e) => sh.toast_for(&format!("Fehlgeschlagen: {e}"), 4.5),
    }
}

// ---------------------------------------------------------------- Eigene Dokumentvorlagen

const TEMPLATES_KEY: &str = "writer_templates";

/// Namen der selbst gespeicherten Dokumentvorlagen.
pub fn user_templates(sh: &Shared) -> Vec<String> {
    sh.settings.extra.get(TEMPLATES_KEY).and_then(|v| v.as_object()).map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// Lädt eine selbst gespeicherte Dokumentvorlage.
pub fn user_template(sh: &Shared, name: &str) -> Option<Doc> {
    sh.settings.extra.get(TEMPLATES_KEY)?.get(name).map(Doc::from_json)
}

/// Speichert das Dokument als Dokumentvorlage (ohne Bilder) in den Einstellungen.
pub fn save_template(w: &Writer, sh: &mut Shared, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name fehlt".into());
    }
    let mut d = w.d.clone();
    d.versions.clear();
    d.revs.clear();
    let m = sh.settings.extra.entry(TEMPLATES_KEY.to_string()).or_insert_with(|| serde_json::Value::Object(Default::default()));
    if !m.is_object() {
        *m = serde_json::Value::Object(Default::default());
    }
    if let Some(o) = m.as_object_mut() {
        o.insert(name.to_string(), d.to_json());
    }
    sh.settings.save(&*sh.platform).map_err(|e| e.to_string())
}

/// Löscht eine selbst gespeicherte Dokumentvorlage.
pub fn delete_template(sh: &mut Shared, name: &str) {
    if let Some(o) = sh.settings.extra.get_mut(TEMPLATES_KEY).and_then(|v| v.as_object_mut()) {
        o.remove(name);
        let _ = sh.settings.save(&*sh.platform);
    }
}

/// Bild des Objekts `id` mit der Datei `f` verknüpfen: Bild laden, im Dokument ablegen und die Quelle merken.
fn link_image(w: &mut Writer, sh: &mut Shared, id: u32, f: &FileRef) -> Result<(), String> {
    let b = sh.platform.read(f).map_err(|e| e.to_string())?;
    let key = match f {
        FileRef::Path(p) => p.to_string_lossy().to_string(),
        FileRef::Uri(u) => u.clone(),
    };
    set_linked_image(w, sh.now, id, b, key)
}

/// Bytes als Bild des Objekts setzen und die Quelle `src` als Verknüpfung merken.
fn set_linked_image(w: &mut Writer, now: f64, id: u32, b: Vec<u8>, src: String) -> Result<(), String> {
    let img = image::load_from_memory(&b).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
    let ext = ext_of(&src);
    let name = w.doc.images.add(b, if ext.is_empty() { "png" } else { &ext });
    w.apply(now, |d| {
        if let Some(FrameKind::Image(im)) = d.frames.get_mut(&id).map(|fr| &mut fr.kind) {
            im.file = name;
            im.src = src;
            im.nat_w = img.width() as f32 * 0.75;
            im.nat_h = img.height() as f32 * 0.75;
        }
    });
    Ok(())
}

/// Alle verknüpften Bilder neu aus ihren Quellen lesen (beim Öffnen und mit „Verknüpfte Bilder aktualisieren“).
/// Rückgabe: (aktualisiert, nicht lesbar).
pub fn update_links(w: &mut Writer, sh: &mut Shared) -> (usize, usize) {
    let links: Vec<(u32, String)> = w.d.frames.iter().filter_map(|(id, fr)| match &fr.kind {
        FrameKind::Image(im) if !im.src.is_empty() => Some((*id, im.src.clone())),
        _ => None,
    }).collect();
    let (mut ok, mut bad) = (0, 0);
    for (id, src) in links {
        let fr = if owndraw_core::ownwrite::gfx::link_is_uri(&src) { FileRef::Uri(src.clone()) } else { FileRef::Path(src.clone().into()) };
        match sh.platform.read(&fr) {
            Ok(b) => {
                let same = w.d.frames.get(&id).and_then(|f| match &f.kind {
                    FrameKind::Image(im) => w.doc.images.files.get(&im.file),
                    _ => None,
                }).is_some_and(|old| *old == b);
                if same || set_linked_image(w, sh.now, id, b, src).is_ok() {
                    ok += 1;
                } else {
                    bad += 1;
                }
            }
            Err(_) => bad += 1,
        }
    }
    (ok, bad)
}
