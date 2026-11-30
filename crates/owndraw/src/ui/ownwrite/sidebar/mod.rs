//! Seitenleiste: Bereiche Eigenschaften, Formatvorlagen, Galerie, Navigator, Seite, Vorlageninspektor.
//! Rechts eine schmale Reiterspalte mit Icons, links daneben der Inhalt; am Handy ein Blatt von unten.

pub mod a11y;
pub mod data;
pub mod globalnav;
pub mod xforms;
pub mod gallery;
pub mod inspector;
pub mod navigator;
pub mod page;
pub mod props;
pub mod styles;

use super::cmd::Icon;
use super::{icons, narrow, Cmd, Deck, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{Frame, Margin, Sense, Stroke, Vec2};

/// Zustand der Seitenleiste.
#[derive(Default)]
pub struct State {
    pub props: props::State,
    pub styles: styles::State,
    pub navigator: navigator::State,
    pub gallery: gallery::State,
    pub xforms: xforms::State,
    pub global: globalnav::State,
}

/// Bereiche in der Reihenfolge der Reiter: Bereich, Icon, Titel, Befehl.
pub const DECKS: [(Deck, Icon, &str, Cmd); 11] = [
    (Deck::Props, Icon::Props, "Eigenschaften", Cmd::DeckProps),
    (Deck::Styles, Icon::Styles, "Formatvorlagen", Cmd::DeckStyles),
    (Deck::Gallery, Icon::Gallery, "Galerie", Cmd::DeckGallery),
    (Deck::Navigator, Icon::Navigator, "Navigator", Cmd::DeckNavigator),
    (Deck::Page, Icon::PageDeck, "Seite", Cmd::DeckPage),
    (Deck::Inspector, Icon::Search, "Vorlageninspektor", Cmd::DeckInspector),
    (Deck::Access, Icon::Info, "Barrierefreiheit", Cmd::DeckAccess),
    (Deck::Changes, Icon::TrackShow, "Änderungen", Cmd::DeckChanges),
    (Deck::Design, Icon::TableStyle, "Design", Cmd::DeckDesign),
    (Deck::Data, Icon::Table, "Datenquellen", Cmd::DeckData),
    (Deck::XForms, Icon::FormText, "Datennavigator", Cmd::DeckXForms),
];

/// Reiter anzeigen? Der Datennavigator erscheint nur bei XML-Formularen (oder wenn er gerade offen ist).
fn deck_shown(w: &Writer, d: Deck) -> bool {
    d != Deck::XForms || !w.d.xforms.is_empty() || w.view.deck == Deck::XForms
}

/// Breite des Inhalts (ohne Reiterspalte).
pub const WIDTH: f32 = 300.0;

fn tab(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool, size: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    style::btn_bg(ui, rect, &resp, active);
    let p = pal();
    icons::paint(ui.painter(), rect.shrink((size - 20.0) / 2.0), icon, c(if active { p.accent } else { p.text }));
    resp.on_hover_text(tip).clicked()
}

fn deck(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let title = DECKS.iter().find(|d| d.0 == w.view.deck).map(|d| d.2).unwrap_or("");
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(fs::SECTION).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if tab(ui, Icon::Close, "Seitenleiste schließen", false, 28.0) {
                w.view.sidebar = false;
            }
        });
    });
    ui.add_space(sp::XS);
    egui::ScrollArea::vertical().id_salt(("w-deck", w.view.deck)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = sp::S;
        match w.view.deck {
            Deck::Props => props::show(w, ui, sh),
            Deck::Page => page::show(w, ui, sh),
            Deck::Styles => styles::show(w, ui, sh),
            Deck::Inspector => inspector::show(w, ui, sh),
            Deck::Navigator => navigator::show(w, ui, sh),
            Deck::Gallery => gallery::show(w, ui, sh),
            Deck::Access => a11y::show_access(w, ui, sh),
            Deck::Changes => a11y::show_changes(w, ui, sh),
            Deck::Design => a11y::show_design(w, ui, sh),
            Deck::Data => data::show(w, ui, sh),
            Deck::XForms => xforms::show(w, ui, sh),
        }
        ui.add_space(sp::L);
    });
}

/// Seitenleiste rechts (am Handy als Blatt von unten).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let line = Stroke::new(1.0, c(p.line));
    if narrow(ui.ctx()) {
        if !w.view.sidebar {
            return;
        }
        let h = (ui.ctx().content_rect().height() * 0.46).clamp(220.0, 420.0);
        egui::Panel::bottom("w-side").exact_size(h).frame(Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(12, 8)).stroke(line)).show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("w-side-tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (d, icon, title, _) in DECKS {
                        if !deck_shown(w, d) {
                            continue;
                        }
                        if tab(ui, icon, title, w.view.deck == d, 36.0) {
                            w.view.deck = d;
                        }
                    }
                });
            });
            deck(w, ui, sh);
        });
        return;
    }
    egui::Panel::right("w-side-tabs").exact_size(44.0).frame(Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(4, 6)).stroke(line)).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = sp::XS;
            for (d, icon, title, _) in DECKS {
                if !deck_shown(w, d) {
                    continue;
                }
                if tab(ui, icon, title, w.view.sidebar && w.view.deck == d, 36.0) {
                    w.toggle_deck(d);
                }
            }
        });
    });
    if !w.view.sidebar {
        return;
    }
    egui::Panel::right("w-side").exact_size(WIDTH).frame(Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(12, 8)).stroke(line)).show(ui, |ui| deck(w, ui, sh));
}
