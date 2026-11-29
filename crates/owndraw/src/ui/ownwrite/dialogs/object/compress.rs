//! „Bild komprimieren“: Auflösung und Qualität der eingebetteten Bilddaten verkleinern.

use super::dw;
use crate::app::Shared;
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use owndraw_core::ownwrite::{imgfx, FrameKind};

/// Auswahl der längsten Seite in Pixeln (0 = belassen).
const STUFEN: [(u32, &str); 7] = [(0, "Original belassen"), (2400, "Hoch (2400 px)"), (1600, "Druck (1600 px)"), (1280, "Bildschirm (1280 px)"), (1024, "Web (1024 px)"), (800, "Klein (800 px)"), (480, "Sehr klein (480 px)")];

pub struct CompressDlg {
    /// Gewähltes Bild.
    id: u32,
    max_px: u32,
    quality: f32,
    alle: bool,
    cropped: bool,
    /// Größe vorher/nachher je Auswahl (Bytes) und die Vorschau-Zeit.
    est: Option<(usize, usize, u32, u32)>,
    est_key: (u32, i32, bool),
}

impl CompressDlg {
    pub fn new(_w: &Writer, id: u32) -> Self {
        CompressDlg { id, max_px: 1600, quality: 75.0, alle: false, cropped: false, est: None, est_key: (u32::MAX, 0, false) }
    }

    /// Dateien, die betroffen sind (Name in der Bildablage).
    fn files(&self, w: &Writer) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for (id, f) in &w.d.frames {
            if let FrameKind::Image(im) = &f.kind {
                if (self.alle || *id == self.id) && !v.contains(&im.file) {
                    v.push(im.file.clone());
                }
            }
        }
        v
    }

    fn estimate(&mut self, w: &Writer) {
        let key = (self.max_px, self.quality as i32, self.alle);
        if self.est_key == key && self.est.is_some() {
            return;
        }
        self.est_key = key;
        let (mut before, mut after, mut mw, mut mh) = (0usize, 0usize, 0u32, 0u32);
        for f in self.files(w) {
            let Some(b) = w.doc.images.files.get(&f) else { continue };
            before += b.len();
            match imgfx::compress(b, self.max_px, self.quality as u8) {
                Some(c) if c.bytes.len() < b.len() => {
                    after += c.bytes.len();
                    mw = mw.max(c.w);
                    mh = mh.max(c.h);
                }
                _ => after += b.len(),
            }
        }
        self.est = Some((before, after, mw, mh));
    }
}

fn kb(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1} MB", n as f32 / 1e6)
    } else {
        format!("{:.0} kB", n as f32 / 1e3)
    }
}

impl Dialog for CompressDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        self.estimate(w);
        let _ = self.cropped;
        let r = wd::Dlg::new("w-img-compress", "Bild komprimieren").width(dw(ctx, 460.0)).enter_ok(false).show(ctx, |ui| {
            wd::group(ui, "Auflösung", |ui| {
                wd::combo(ui, "w-img-cmp-res", &mut self.max_px, &STUFEN);
            });
            wd::group(ui, "Qualität", |ui| {
                wd::row(ui, "JPEG-Qualität", |ui| {
                    ui.add(egui::Slider::new(&mut self.quality, 10.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never));
                });
                wd::hint(ui, "Bilder mit Transparenz bleiben verlustfrei (PNG); bei ihnen wirkt nur die Auflösung.");
            });
            wd::group(ui, "Umfang", |ui| {
                wd::check(ui, &mut self.alle, "Alle Bilder im Dokument komprimieren");
            });
            if let Some((a, b, mw, mh)) = self.est {
                let txt = if b < a { format!("Dateigröße der Bilder: {} statt {} (größtes Bild danach {mw} × {mh} px).", kb(b), kb(a)) } else { format!("Dateigröße der Bilder: {} – mit diesen Einstellungen wird nichts kleiner.", kb(a)) };
                wd::hint(ui, &txt);
            }
        });
        match r {
            Done::Ok => {
                let files = self.files(w);
                let (max_px, q) = (self.max_px, self.quality as u8);
                let mut map: Vec<(String, String)> = Vec::new();
                for f in files {
                    let Some(b) = w.doc.images.files.get(&f).cloned() else { continue };
                    if let Some(c) = imgfx::compress(&b, max_px, q) {
                        if c.bytes.len() < b.len() {
                            let n = w.doc.images.add(c.bytes, c.ext);
                            map.push((f, n));
                        }
                    }
                }
                let n = map.len();
                if n > 0 {
                    w.apply(sh.now, |d| {
                        for fr in d.frames.values_mut() {
                            if let FrameKind::Image(im) = &mut fr.kind {
                                if let Some((_, to)) = map.iter().find(|(from, _)| *from == im.file) {
                                    im.file = to.clone();
                                }
                            }
                        }
                    });
                }
                sh.toast(&if n > 0 { format!("{n} Bild(er) komprimiert.") } else { "Die Bilder sind schon so klein – nichts geändert.".to_string() });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}
