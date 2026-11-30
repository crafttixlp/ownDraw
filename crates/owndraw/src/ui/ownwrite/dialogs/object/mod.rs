//! Dialoge „Bild, Rahmen, Objekte“: Bild- und Rahmeneigenschaften, Name, Beschriftung, Diagramm, Formel, Zeichnung,
//! Schriftgrafik, Galerie und Steuerelemente.
//!
//! Jeder Dialog hält eine Kopie der Werte vom Öffnen und schreibt erst bei „OK“ – als ein Rückgängig-Schritt – ins Dokument.
//! Diagramm, Formel, Zeichnung und Schriftgrafik legen ein neues Objekt an, wenn keins dieser Art ausgewählt ist,
//! sonst bearbeiten sie das ausgewählte.

mod chart;
mod compress;
mod draw;
mod form;
mod grafik;
mod formula;
mod misc;
pub(crate) mod props;

#[allow(unused_imports)]
pub use misc::{gallery_items, insert_gallery_shape, paint_shape};

use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;
use egui::{pos2, vec2, Color32, Rect};
use owndraw_core::tiny_skia::Pixmap;
use owndraw_core::ownwrite::{FrameKind, Pos};

/// Wunschbreite eines Dialogs: am Handy volle Breite.
pub(super) fn dw(ctx: &egui::Context, base: f32) -> f32 {
    if super::super::narrow(ctx) {
        10_000.0
    } else {
        base
    }
}

/// Zwischengespeichertes Vorschaubild (Schlüssel, Textur).
pub(super) type Cache = Option<(String, egui::TextureHandle)>;

/// Liefert die Textur zu `key`; rechnet nur neu, wenn sich der Schlüssel ändert.
pub(super) fn tex_for<'a>(ctx: &egui::Context, cache: &'a mut Cache, name: &str, key: String, make: impl FnOnce() -> Option<Pixmap>) -> Option<&'a egui::TextureHandle> {
    if cache.as_ref().is_none_or(|(k, _)| *k != key) {
        *cache = make().map(|pm| {
            let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
            (key, ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
        });
    }
    cache.as_ref().map(|(_, t)| t)
}

/// Größtes Rechteck mit dem Seitenverhältnis `w:h`, mittig in `r`.
pub(super) fn fit(r: Rect, w: f32, h: f32) -> Rect {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let k = (r.width() / w).min(r.height() / h);
    Rect::from_center_size(r.center(), vec2(w * k, h * k))
}

/// Zeichnet eine Textur in `r` (ganzes Bild).
pub(super) fn paint_tex(p: &egui::Painter, t: &egui::TextureHandle, r: Rect) {
    p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// Einfügestelle für neue Objekte: Ende der Auswahl.
pub(super) fn ins_pos(w: &Writer) -> Pos {
    w.sel().1
}

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    match c {
        Cmd::ImageProps => match w.sel_image() {
            Some(id) => Some(Box::new(props::FramePropsDlg::edit(w, id))),
            None => {
                sh.toast("Wähle zuerst ein Bild aus.");
                None
            }
        },
        Cmd::ImageCompress => match w.sel_image() {
            Some(id) => Some(Box::new(compress::CompressDlg::new(w, id))),
            None => {
                sh.toast("Wähle zuerst ein Bild aus.");
                None
            }
        },
        Cmd::FrameProps => match w.sel_frame() {
            Some(id) => Some(Box::new(props::FramePropsDlg::edit(w, id))),
            None => {
                sh.toast("Wähle zuerst ein Bild, einen Rahmen oder ein Objekt aus.");
                None
            }
        },
        Cmd::Frame => Some(Box::new(props::FramePropsDlg::new_textbox(w))),
        Cmd::FrameName => match w.sel_frame() {
            Some(id) => Some(Box::new(misc::NameDlg::new(w, id))),
            None => {
                sh.toast("Wähle zuerst ein Bild, einen Rahmen oder ein Objekt aus.");
                None
            }
        },
        Cmd::Caption => match misc::CaptionDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Wähle ein Objekt aus oder setze die Schreibmarke in eine Tabelle.");
                None
            }
        },
        Cmd::Chart => Some(Box::new(chart::ChartDlg::new(w))),
        Cmd::Formula => Some(Box::new(formula::FormulaDlg::new(w))),
        Cmd::Drawing => Some(Box::new(draw::DrawingDlg::new(w))),
        Cmd::Fontwork => Some(Box::new(draw::FontworkDlg::new(w))),
        Cmd::InsertGallery => Some(Box::new(misc::GalleryDlg::new())),
        Cmd::InsertCode => Some(Box::new(grafik::CodeDlg::new(w))),
        Cmd::Signature => Some(Box::new(grafik::SignatureDlg::new(w))),
        Cmd::ImageMap => match w.sel_image() {
            Some(id) => Some(Box::new(grafik::ImageMapDlg::new(w, id))),
            None => {
                sh.toast("Wähle zuerst ein Bild aus.");
                None
            }
        },
        Cmd::EditObject => {
            let Some(id) = w.sel_frame() else {
                sh.toast("Wähle zuerst ein Objekt aus.");
                return None;
            };
            match w.d.frames.get(&id).map(|f| &f.kind) {
                Some(FrameKind::Chart { .. }) => Some(Box::new(chart::ChartDlg::new(w))),
                Some(FrameKind::Formula { .. }) => Some(Box::new(formula::FormulaDlg::new(w))),
                Some(FrameKind::Drawing { .. }) => Some(Box::new(draw::DrawingDlg::new(w))),
                Some(FrameKind::Fontwork { .. }) => Some(Box::new(draw::FontworkDlg::new(w))),
                Some(FrameKind::Code { .. }) => Some(Box::new(grafik::CodeDlg::new(w))),
                Some(FrameKind::Signature { .. }) => Some(Box::new(grafik::SignatureDlg::new(w))),
                Some(FrameKind::Sheet { .. }) => Some(Box::new(super::super::objekte::SheetDlg::new(w, id))),
                Some(FrameKind::Media { .. }) => {
                    super::super::objekte::open_media(w, sh);
                    None
                }
                Some(_) => Some(Box::new(props::FramePropsDlg::edit(w, id))),
                None => None,
            }
        }
        Cmd::ControlWizard => match misc::ControlWizardDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Setze die Schreibmarke zuerst an ein Formularfeld.");
                None
            }
        },
        Cmd::FormNavigator => Some(Box::new(form::NavigatorDlg::new(w))),
        Cmd::FormTabOrder => Some(Box::new(form::TabOrderDlg::new(w))),
        Cmd::FormProps => Some(Box::new(form::FormPropsDlg::new(w))),
        Cmd::ControlProps => match misc::ControlDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Setze die Schreibmarke zuerst an ein Formularfeld.");
                None
            }
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::{frames, ChartKind, Control, ControlKind, Inline, BODY};

    fn run(d: &mut Box<dyn Dialog>, w: &mut Writer, app: &mut crate::app::App, ctx: &egui::Context, t: &mut f64) {
        for _ in 0..3 {
            *t += 0.05;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))), time: Some(*t), ..Default::default() };
            let mut out_ = ctx.run_ui(raw, |ui| {
                d.show(ui.ctx(), w, &mut app.sh);
            });
            out_.textures_delta.clear();
        }
    }

    #[test]
    fn dialoge_oeffnen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let mut w = Writer::open(super::super::super::demo::sample(true), None);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        // ohne Auswahl: Neu-Dialoge
        for c in [Cmd::Frame, Cmd::Chart, Cmd::Formula, Cmd::Drawing, Cmd::Fontwork, Cmd::InsertGallery] {
            app.sh.now += 1.0;
            let mut d = open(c, &mut w, &mut app.sh).unwrap_or_else(|| panic!("{c:?}"));
            run(&mut d, &mut w, &mut app, &ctx, &mut t);
        }
        // Objekte einfügen und bearbeiten
        let at = Pos::new(BODY, 0, 0);
        let ids = w.apply(app.sh.now, |d| {
            vec![
                frames::insert_textbox(d, at, 100.0, 50.0),
                frames::insert_chart(d, at, ChartKind::Line),
                frames::insert_formula(d, at, "\\frac{a}{b}"),
                frames::insert_drawing(d, at, vec![], 200.0, 100.0),
                frames::insert_fontwork(d, at, "Hallo"),
                frames::insert_shape(d, at, owndraw_core::ownwrite::ShapeKind::Star),
                frames::insert_image(d, at, "img/x.png", 100.0, 80.0, 400.0),
            ]
        });
        for id in ids {
            w.select_frame(id);
            for c in [Cmd::EditObject, Cmd::FrameProps, Cmd::FrameName, Cmd::Caption, Cmd::ImageProps] {
                app.sh.now += 1.0;
                if let Some(mut d) = open(c, &mut w, &mut app.sh) {
                    run(&mut d, &mut w, &mut app, &ctx, &mut t);
                }
            }
        }
        // Steuerelement
        w.goto(at);
        w.insert_inline(Inline::Control(Control { kind: ControlKind::List, name: "F1".into(), items: vec!["a".into(), "b".into()], ..Default::default() }), app.sh.now);
        let mut d = open(Cmd::ControlProps, &mut w, &mut app.sh).expect("Steuerelement");
        run(&mut d, &mut w, &mut app, &ctx, &mut t);
    }
}
