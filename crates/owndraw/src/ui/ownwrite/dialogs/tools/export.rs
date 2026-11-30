//! „Speichern unter“, „Exportieren“, „Inhalte einfügen“, „Tastenkürzel“ und „Über“.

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
        ExportDlg { save_as, fmt: if save_as { match w.opts.save_fmt { 0 => None, 2 => Some(TextFmt::Docx), _ => Some(TextFmt::Odt) } } else { Some(TextFmt::Pdf) }, pages, page, has_comments: !w.d.comments.is_empty(), has_forms: super::druck::has_forms(w) }
    }
}

impl Dialog for ExportDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let (title, ok) = if self.save_as { ("Speichern unter", "Weiter …") } else { ("Exportieren", "Exportieren …") };
        let mut xo = w.zu.xo.clone();
        let done = widgets::Dlg::new(if self.save_as { "w-saveas" } else { "w-export" }, title).width(560.0).ok(ok).show(ctx, |ui| {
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
                    widgets::row(ui, "Seite", |ui| widgets::int(ui, &mut self.page, 1..=self.pages as i32));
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
                _ => {}
            }
        });
        w.zu.xo = xo;
        match done {
            widgets::Done::Ok => {
                match self.fmt {
                    None => w.run(Cmd::SaveCopy, sh, ctx),
                    Some(f) => {
                        if matches!(f, TextFmt::Png | TextFmt::Jpg | TextFmt::Svg) {
                            let lay = w.layout();
                            let target = lay.pages.get(self.page as usize - 1).and_then(|p| p.items.iter().find_map(|it| if let Item::Line(l) = it { (l.root == 0).then(|| Pos::new(l.story, l.b, l.start)) } else { None }));
                            if let Some(p) = target {
                                w.goto(p);
                            }
                        }
                        files::pick_export(w, sh, f);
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
    Image,
}

/// Dialog „Inhalte einfügen“.
pub struct PasteSpecialDlg {
    kind: PasteKind,
    has_clip: bool,
    has_html: bool,
    /// Bild aus der System-Zwischenablage (Breite, Höhe, RGBA); `loaded` = schon abgefragt.
    img: Option<(u32, u32, Vec<u8>)>,
    loaded: bool,
}

impl PasteSpecialDlg {
    /// Prüft, was zuletzt im Writer kopiert wurde.
    pub fn new(w: &Writer) -> Self {
        let has_clip = w.clip.is_some();
        let has_html = w.clip.as_ref().is_some_and(|(t, _)| t.contains('<') && t.contains('>'));
        PasteSpecialDlg { kind: if has_clip { PasteKind::Formatted } else { PasteKind::Plain }, has_clip, has_html, img: None, loaded: false }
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

impl Dialog for PasteSpecialDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        if !self.loaded {
            self.loaded = true;
            self.img = match sh.platform.clipboard_get() {
                Some(crate::platform::ClipData::Image { w, h, rgba }) if w > 0 && h > 0 => Some((w, h, rgba)),
                Some(crate::platform::ClipData::Items { image: Some((w, h, rgba)), .. }) if w > 0 && h > 0 && !self.has_clip => Some((w, h, rgba)),
                _ => None,
            };
            if self.img.is_some() && !self.has_clip {
                self.kind = PasteKind::Image;
            }
        }
        let has_img = self.img.is_some();
        let done = widgets::Dlg::new("w-pastespecial", "Inhalte einfügen").width(480.0).ok("Einfügen").show(ctx, |ui| {
            widgets::group(ui, "Als was einfügen?", |ui| {
                let items = [
                    (PasteKind::Formatted, "Formatierter Text", "Mit Schrift, Farben, Tabellen und Bildern, wenn es von hier kommt.", true),
                    (PasteKind::Plain, "Unformatierter Text", "Nur die Buchstaben, im Format der Einfügestelle.", true),
                    (PasteKind::Html, "HTML", "Den kopierten Text als Webseite lesen und mit Formaten einfügen.", self.has_html),
                    (PasteKind::Image, "Bild", "Ein kopiertes Bild aus der Zwischenablage des Geräts einfügen.", has_img),
                ];
                for (k, l, h, on) in items {
                    ui.add_enabled_ui(on, |ui| widgets::radio(ui, &mut self.kind, k, l));
                    widgets::hint(ui, h);
                }
            });
            if !self.has_clip {
                widgets::hint(ui, "Aus diesem Dokument ist nichts kopiert. Der Text kommt aus der Zwischenablage des Geräts.");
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
                        if let Some((t, _)) = w.clip.clone() {
                            let (d, imgs) = io::html::import(&t);
                            files::insert_doc(w, d, imgs, now);
                        }
                    }
                    PasteKind::Image => match self.img.take() {
                        Some((iw, ih, rgba)) => {
                            let mut png = Vec::new();
                            let ok = image::RgbaImage::from_raw(iw, ih, rgba).is_some_and(|im| image::DynamicImage::ImageRgba8(im).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_ok());
                            match ok {
                                true => {
                                    if let Err(e) = w.insert_image_bytes(&png, now) {
                                        sh.toast(&e);
                                    }
                                }
                                false => sh.toast("Das Bild aus der Zwischenablage ist nicht lesbar."),
                            }
                        }
                        None => sh.toast("In der Zwischenablage ist kein Bild."),
                    },
                }
                false
            }
            widgets::Done::Cancel => false,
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
