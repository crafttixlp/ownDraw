//! „Speichern unter“, „Exportieren“, „Inhalte einfügen“, „Dokumentkonverter“, „Verknüpfungen“ und „Über“.

use super::*;
use super::files::TextFmt;
use owndraw_core::ownwrite::io::textenc::{Encoding, Eol};
use owndraw_core::ownwrite::layout::Item;
use owndraw_core::ownwrite::{io, Pos};

// ---------------------------------------------------------------- Speichern unter / Exportieren

/// Dialog „Speichern unter“ (`save_as`) bzw. „Exportieren“.
pub struct ExportDlg {
    save_as: bool,
    /// `None` = eigenes Format (.owndraw, als Kopie).
    fmt: Option<TextFmt>,
    pages: usize,
    page: i32,
    has_comments: bool,
    has_forms: bool,
}

impl ExportDlg {
    /// Wählt ODT (Speichern unter) bzw. PDF (Exportieren) vor.
    pub fn new(w: &mut Writer, save_as: bool) -> Self {
        let pages = w.layout().pages.len().max(1);
        let page = (w.cur_page() + 1).min(pages) as i32;
        let fmt = if !save_as {
            Some(TextFmt::Pdf)
        } else if let Some(f) = w.zu.sec.save_fmt {
            Some(f)
        } else if w.d.set.web_doc {
            Some(TextFmt::Html)
        } else {
            match w.opts.save_fmt {
                0 => None,
                2 => Some(TextFmt::Docx),
                _ => Some(TextFmt::Odt),
            }
        };
        ExportDlg { save_as, fmt, pages, page, has_comments: !w.d.comments.is_empty(), has_forms: super::druck::has_forms(w) }
    }
}

impl Dialog for ExportDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let (title, ok) = if self.save_as { ("Speichern unter", "Weiter …") } else { ("Exportieren", "Exportieren …") };
        let mut xo = w.zu.xo.clone();
        let bad_img = matches!(self.fmt, Some(TextFmt::Png | TextFmt::Jpg | TextFmt::Svg)) && !xo.img_range.trim().is_empty() && files::image_pages(&xo.img_range, self.pages, 0).is_err();
        let done = widgets::Dlg::new(if self.save_as { "w-saveas" } else { "w-export" }, title).width(560.0).ok(ok).ok_enabled(!bad_img).show(ctx, |ui| {
            widgets::group(ui, "Format", |ui| {
                if self.save_as {
                    widgets::radio(ui, &mut self.fmt, None, "OwnDraw-Dokument (.owndraw)");
                    widgets::hint(ui, "Speichert eine Kopie mit allem: Bilder, Versionen und Änderungen.");
                }
                for f in TextFmt::ALL.iter().copied().filter(|f| !f.locked()) {
                    widgets::radio(ui, &mut self.fmt, Some(f), f.label());
                    widgets::hint(ui, f.hint());
                }
            });
            match self.fmt {
                Some(TextFmt::Pdf) => super::druck::pdf_options(ui, &mut xo, self.pages, self.has_comments, self.has_forms),
                Some(TextFmt::Png | TextFmt::Jpg | TextFmt::Svg) => widgets::group(ui, "Bild", |ui| {
                    ui.add_enabled_ui(xo.img_range.trim().is_empty(), |ui| widgets::row(ui, "Seite", |ui| widgets::int(ui, &mut self.page, 1..=self.pages as i32)));
                    widgets::row(ui, "Seitenbereich", |ui| widgets::text(ui, &mut xo.img_range, &format!("leer = nur die Seite oben, „alle“ ({}) oder z. B. 1-3,5", self.pages)));
                    if !xo.img_range.trim().is_empty() && files::image_pages(&xo.img_range, self.pages, 0).is_err() {
                        ui.label(RichText::new("Der Seitenbereich ist ungültig.").size(fs::SMALL).color(c(pal().danger_text)));
                    } else if files::image_pages(&xo.img_range, self.pages, 0).is_ok_and(|v| v.len() > 1) && !xo.img_range.trim().is_empty() {
                        widgets::hint(ui, "Mehrere Seiten werden als ZIP-Datei mit einem Bild je Seite gespeichert.");
                    }
                    if self.fmt == Some(TextFmt::Jpg) {
                        let mut q = xo.jpg as i32;
                        widgets::row(ui, "JPEG-Qualität", |ui| widgets::int(ui, &mut q, 1..=100));
                        xo.jpg = q.clamp(1, 100) as u8;
                    }
                    widgets::hint(ui, "Die Schreibmarke springt dafür auf diese Seite. Pixelbilder haben die doppelte Bildschirmauflösung (etwa 144 dpi).");
                }),
                Some(TextFmt::Txt) => widgets::group(ui, "Text", |ui| {
                    widgets::row(ui, "Kodierung", |ui| {
                        let items: Vec<(Encoding, &str)> = Encoding::ALL.iter().map(|e| (*e, e.label())).collect();
                        widgets::combo(ui, "txt-enc", &mut xo.enc, &items)
                    });
                    widgets::row(ui, "Zeilenende", |ui| {
                        let items: Vec<(Eol, &str)> = Eol::ALL.iter().map(|e| (*e, e.label())).collect();
                        widgets::combo(ui, "txt-eol", &mut xo.eol, &items)
                    });
                    widgets::hint(ui, "Zeichen, die die Kodierung nicht kennt, werden durch ein Fragezeichen ersetzt.");
                }),
                Some(f) if self.save_as && f.editable() && !crate::platform::WEB => {
                    widgets::hint(ui, "Danach speichert OwnWrite Änderungen in diese Datei in diesem Format.");
                }
                _ => {}
            }
            if matches!(self.fmt, Some(TextFmt::Odt | TextFmt::Ott | TextFmt::Docx | TextFmt::Dotx | TextFmt::Docm | TextFmt::Dotm)) && !w.zu.sec.open_pw.is_empty() {
                widgets::hint(ui, "Die Datei wird mit dem Kennwort aus „Eigenschaften ▸ Sicherheit“ verschlüsselt.");
            }
        });
        w.zu.xo = xo;
        match done {
            widgets::Done::Ok => {
                match self.fmt {
                    None => w.run(Cmd::SaveCopy, sh, ctx),
                    Some(f) => {
                        if matches!(f, TextFmt::Png | TextFmt::Jpg | TextFmt::Svg) && w.zu.xo.img_range.trim().is_empty() {
                            let lay = w.layout();
                            let target = lay.pages.get(self.page as usize - 1).and_then(|p| p.items.iter().find_map(|it| if let Item::Line(l) = it { (l.root == 0).then(|| Pos::new(l.story, l.b, l.start)) } else { None }));
                            if let Some(p) = target {
                                w.goto(p);
                            }
                        }
                        if self.save_as {
                            files::pick_save_as(w, sh, f);
                        } else {
                            files::pick_export(w, sh, f);
                        }
                    }
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Inhalte einfügen

#[derive(Clone, Copy, PartialEq)]
enum PasteKind {
    Formatted,
    Plain,
    Html,
    Rtf,
    Image,
}

/// Dialog „Inhalte einfügen“: liest beim Öffnen, was die System-Zwischenablage anbietet (HTML, RTF, Bild, Text).
pub struct PasteSpecialDlg {
    kind: PasteKind,
    has_clip: bool,
    /// HTML aus der System-Zwischenablage oder aus dem zuletzt hier kopierten Text.
    html: Option<String>,
    rtf: Option<String>,
    image: Option<(u32, u32, Vec<u8>)>,
}

impl PasteSpecialDlg {
    /// Prüft die System-Zwischenablage und was zuletzt im Writer kopiert wurde.
    pub fn new(w: &Writer, sh: &Shared) -> Self {
        let has_clip = w.clip.is_some();
        let (mut text, mut image) = (None, None);
        match sh.platform.clipboard_get() {
            Some(crate::platform::ClipData::Image { w, h, rgba }) => image = Some((w, h, rgba)),
            Some(crate::platform::ClipData::Items { image: Some(i), .. }) => image = Some(i),
            Some(crate::platform::ClipData::Text(t)) => text = Some(t),
            _ => {}
        }
        let rtf = text.clone().filter(|t| t.trim_start().starts_with("{\\rtf"));
        let looks_html = |t: &str| t.contains('<') && t.contains('>') && (t.contains("</") || t.contains("/>"));
        let html = sh.platform.clipboard_html().or_else(|| text.clone().filter(|t| looks_html(t))).or_else(|| w.clip.as_ref().map(|(t, _)| t.clone()).filter(|t| looks_html(t)));
        let kind = if has_clip {
            PasteKind::Formatted
        } else if html.is_some() {
            PasteKind::Html
        } else if rtf.is_some() {
            PasteKind::Rtf
        } else if image.is_some() {
            PasteKind::Image
        } else {
            PasteKind::Plain
        };
        PasteSpecialDlg { kind, has_clip, html, rtf, image }
    }
}

/// Fragt die System-Zwischenablage an (oder meldet, dass das hier nicht geht).
fn request_paste(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, plain: bool) {
    if crate::platform::WEB || cfg!(target_os = "android") {
        if !w.paste_internal(plain, sh.now) {
            sh.toast_for("Zum Einfügen aus anderen Apps bitte Strg+V drücken oder lange tippen.", 4.0);
        }
    } else {
        w.paste_plain = plain;
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// RGBA-Bild als PNG.
fn rgba_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(w, h, rgba.to_vec())?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

impl Dialog for PasteSpecialDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-pastespecial", "Inhalte einfügen").width(480.0).ok("Einfügen").show(ctx, |ui| {
            widgets::group(ui, "Als was einfügen?", |ui| {
                let img_hint = match &self.image {
                    Some((iw, ih, _)) => format!("Das Bild aus der Zwischenablage ({iw} × {ih} Pixel)."),
                    None => "Die Zwischenablage enthält kein Bild.".to_string(),
                };
                let items = [
                    (PasteKind::Formatted, "Formatierter Text", "Mit Schrift, Farben, Tabellen und Bildern, wenn es von hier kommt.".to_string(), true),
                    (PasteKind::Plain, "Unformatierter Text", "Nur die Buchstaben, im Format der Einfügestelle.".to_string(), true),
                    (PasteKind::Html, "HTML", if self.html.is_some() { "Die Formate der kopierten Webseite bzw. des anderen Programms übernehmen.".to_string() } else { "Die Zwischenablage enthält kein HTML.".to_string() }, self.html.is_some()),
                    (PasteKind::Rtf, "RTF", if self.rtf.is_some() { "Den kopierten Rich-Text mit Formaten einfügen.".to_string() } else { "Die Zwischenablage enthält kein RTF.".to_string() }, self.rtf.is_some()),
                    (PasteKind::Image, "Bild", img_hint, self.image.is_some()),
                ];
                for (k, l, h, on) in items {
                    ui.add_enabled_ui(on, |ui| widgets::radio(ui, &mut self.kind, k, l));
                    widgets::hint(ui, &h);
                }
            });
            if !self.has_clip {
                widgets::hint(ui, "Aus diesem Dokument ist nichts kopiert. Der Inhalt kommt aus der Zwischenablage des Geräts.");
            }
        });
        match done {
            widgets::Done::Ok => {
                let now = sh.now;
                match self.kind {
                    PasteKind::Formatted => match w.clip.clone() {
                        Some((_, f)) => w.paste_fragment(&f, now),
                        None => request_paste(w, sh, ctx, false),
                    },
                    PasteKind::Plain => match w.clip.clone() {
                        Some((t, _)) => w.paste_plain(&t, now),
                        None => request_paste(w, sh, ctx, true),
                    },
                    PasteKind::Html => {
                        if let Some(t) = self.html.clone() {
                            let (d, imgs) = io::html::import(&t);
                            files::insert_doc(w, d, imgs, now);
                        }
                    }
                    PasteKind::Rtf => {
                        if let Some(t) = self.rtf.clone() {
                            match io::rtf::import(t.as_bytes()) {
                                Ok((d, imgs)) => files::insert_doc(w, d, imgs, now),
                                Err(e) => sh.toast_for(&format!("RTF konnte nicht gelesen werden: {e}"), 4.0),
                            }
                        }
                    }
                    PasteKind::Image => {
                        if let Some((iw, ih, rgba)) = self.image.take() {
                            match rgba_png(iw, ih, &rgba).ok_or_else(|| "Bild konnte nicht umgewandelt werden".to_string()).and_then(|png| w.insert_image_bytes(&png, now)) {
                                Ok(()) => sh.toast("Bild eingefügt"),
                                Err(e) => sh.toast_for(&e, 4.0),
                            }
                        }
                    }
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Dokumentkonverter

/// Dialog „Dokumentkonverter“: mehrere Dateien wählen, Zielformat, Ergebnis als ZIP.
#[derive(Default)]
pub struct ConvertDlg;

impl Dialog for ConvertDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut to = w.zu.sec.convert_to.unwrap_or(TextFmt::Odt);
        let mut remove = None;
        let n = w.zu.sec.convert.len();
        let done = widgets::Dlg::new("w-convert", "Dokumentkonverter").width(560.0).ok("Umwandeln …").ok_enabled(n > 0).extra(&["Datei hinzufügen …"]).show(ctx, |ui| {
            widgets::group(ui, "Dateien", |ui| {
                if n == 0 {
                    widgets::hint(ui, "Noch keine Dateien. „Datei hinzufügen …“ wählt eine Datei; mehrmals für mehrere. Geht mit ODT, Word (.docx und .doc), RTF, HTML, Markdown, Text, EPUB, DocBook, Word-2003-XML und PDF.");
                }
                for (i, f) in w.zu.sec.convert.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(f.display_name()).size(fs::BODY).color(c(pal().text)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::icon_btn(ui, cmd::Icon::Close, "Aus der Liste nehmen", false, true).clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
            widgets::group(ui, "Zielformat", |ui| {
                let items: Vec<(TextFmt, &str)> = TextFmt::CONVERT.iter().copied().filter(|f| !f.locked()).map(|f| (f, f.label())).collect();
                widgets::row(ui, "Umwandeln in", |ui| widgets::combo(ui, "conv-to", &mut to, &items));
                widgets::hint(ui, "Die umgewandelten Dateien kommen zusammen in ein ZIP-Archiv. PDF verwendet die Einstellungen des PDF-Exports.");
            });
        });
        if let Some(i) = remove {
            w.zu.sec.convert.remove(i);
        }
        w.zu.sec.convert_to = Some(to);
        match done {
            widgets::Done::Extra(_) => {
                sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(files::Pick::ConvertAdd), kinds: vec![crate::platform::FileKind::TextDoc, crate::platform::FileKind::Pdf, crate::platform::FileKind::Any] });
                true
            }
            widgets::Done::Ok => {
                sh.reqs.push(crate::app::Req::PickSave { purpose: crate::app::PickPurpose::Writer(files::Pick::ConvertZip), name: format!("Umgewandelt ({}).zip", to.ext()), kind: crate::platform::FileKind::Zip });
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Verknüpfungen

/// Dialog „Verknüpfungen“: Bereiche und Bilder, deren Inhalt aus einer Datei kommt – aktualisieren, ändern, lösen.
pub struct LinksDlg;

/// Eine Verknüpfung: Bereich (`true`) oder Bild, Kennung, Name, Datei.
fn links(w: &Writer) -> Vec<(bool, u32, String, String)> {
    let mut v: Vec<(bool, u32, String, String)> = w.d.sections.iter().filter(|(_, s)| !s.link.trim().is_empty()).map(|(id, s)| (true, *id, if s.name.is_empty() { format!("Bereich {id}") } else { s.name.clone() }, s.link.clone())).collect();
    for (id, f) in &w.d.frames {
        if let owndraw_core::ownwrite::FrameKind::Image(im) = &f.kind {
            if !im.src.trim().is_empty() {
                v.push((false, *id, if f.name.is_empty() { format!("Bild {id}") } else { f.name.clone() }, im.src.clone()));
            }
        }
    }
    v
}

impl Dialog for LinksDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let list = links(w);
        let mut act: Option<(u8, bool, u32)> = None;
        let done = widgets::Dlg::new("w-links", "Verknüpfungen").width(620.0).ok("").cancel("Schließen").extra(&["Alle aktualisieren"]).show(ctx, |ui| {
            widgets::group(ui, "Verknüpfte Inhalte", |ui| {
                if list.is_empty() {
                    widgets::hint(ui, "Das Dokument hat keine Verknüpfungen. Einen Bereich verknüpfst du unter „Format ▸ Bereiche“, ein Bild hier über „Bild verknüpfen …“, wenn es ausgewählt ist.");
                }
                for (sec, id, name, link) in &list {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("{} – {name}", if *sec { "Bereich" } else { "Bild" })).size(fs::BODY).color(c(pal().text)));
                            dim(ui, link);
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if btn(ui, "Lösen", false, true) {
                                act = Some((2, *sec, *id));
                            }
                            if btn(ui, "Ändern …", false, true) {
                                act = Some((1, *sec, *id));
                            }
                            if btn(ui, "Aktualisieren", true, true) {
                                act = Some((0, *sec, *id));
                            }
                        });
                    });
                }
            });
            if let Some(id) = w.sel_image().filter(|id| !list.iter().any(|l| !l.0 && l.1 == *id)) {
                widgets::group(ui, "Ausgewähltes Bild", |ui| {
                    widgets::hint(ui, "Mit einer Bilddatei verknüpfen: „Aktualisieren“ liest das Bild später neu aus der Datei.");
                    if btn(ui, "Bild verknüpfen …", false, true) {
                        act = Some((1, false, id));
                    }
                });
            }
        });
        let now = sh.now;
        if let Some((a, sec, id)) = act {
            match (a, sec) {
                (0, true) => match files::update_section_link(w, sh, id) {
                    Ok(()) => sh.toast("Bereich aktualisiert"),
                    Err(e) => sh.toast_for(&e, 4.5),
                },
                (0, false) => match files::update_image_link(w, sh, id) {
                    Ok(()) => sh.toast("Bild aktualisiert"),
                    Err(e) => sh.toast_for(&e, 4.5),
                },
                (1, true) => sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(files::Pick::SectionLink(id)), kinds: vec![crate::platform::FileKind::TextDoc, crate::platform::FileKind::Any] }),
                (1, false) => sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(files::Pick::ImageLink(id)), kinds: vec![crate::platform::FileKind::Image] }),
                (_, true) => {
                    w.apply(now, |d| {
                        if let Some(s) = d.sections.get_mut(&id) {
                            s.link.clear();
                        }
                    });
                    sh.toast("Verknüpfung gelöst – der Inhalt bleibt im Dokument.");
                }
                (_, false) => {
                    w.apply(now, |d| {
                        if let Some(owndraw_core::ownwrite::FrameKind::Image(im)) = d.frames.get_mut(&id).map(|f| &mut f.kind) {
                            im.src.clear();
                        }
                    });
                    sh.toast("Verknüpfung gelöst – das Bild bleibt im Dokument.");
                }
            }
        }
        match done {
            widgets::Done::Extra(_) => {
                let (n, errs) = files::update_all_links(w, sh);
                if errs.is_empty() {
                    sh.toast(&format!("{n} Verknüpfungen aktualisiert"));
                } else {
                    sh.toast_for(&format!("{n} aktualisiert, {} fehlgeschlagen: {}", errs.len(), errs[0]), 5.0);
                }
                true
            }
            widgets::Done::Cancel | widgets::Done::Ok => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Tastenkürzel

// ---------------------------------------------------------------- Über

/// Dialog „Über OwnWrite“.
pub struct AboutDlg;

impl Dialog for AboutDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, _sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-about", "Über OwnWrite").width(420.0).ok("").cancel("Schließen").show(ctx, |ui| {
            ui.label(RichText::new("OwnWrite").size(fs::TITLE).strong().color(c(pal().text)));
            ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(fs::BODY).color(c(pal().dim)));
            ui.add_space(sp::S);
            widgets::hint(ui, "OwnWrite ist die Textverarbeitung von OwnDraw: Briefe, Berichte und Hausarbeiten schreiben, mit Tabellen, Bildern, Verzeichnissen und Änderungsverfolgung. Sie liest und schreibt ODT, Word, RTF, HTML, Markdown und PDF und läuft auf dem Computer, im Browser und auf dem Handy.");
        });
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}
