//! Seitenleiste „Formatvorlagen“: Absatz-, Zeichen-, Rahmen-, Seiten-, Listen- und Tabellenvorlagen: anwenden, anlegen, ändern.
//!
//! Oben die sechs Arten und drei Schnellknöpfe, darunter Suche und Liste, unten Filter und Vorschau. Ein Klick wählt
//! eine Zeile (am Handy weist er sofort zu), Doppelklick oder Enter weist zu, Rechtsklick bzw. langes Drücken öffnet das
//! Menü mit Neu, Bearbeiten, Ausblenden, Duplizieren und Löschen.

use super::super::canvas;
use super::super::cmd::Icon;
use super::super::{narrow, widgets, Cmd, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui};
use owndraw_core::ownwrite::fonts::FontKey;
use owndraw_core::ownwrite::props::CharFmt;
use owndraw_core::ownwrite::style::StyleCat;
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{table, BODY};
use std::collections::BTreeSet;

/// Filter der Liste.
#[derive(Clone, Copy, PartialEq, Default)]
enum Filter {
    #[default]
    Tree,
    Auto,
    All,
    Used,
    Custom,
    Text,
    Chapter,
    List,
    Index,
    Special,
    Html,
    Hidden,
}

const FILTERS: &[(Filter, &str)] = &[
    (Filter::Auto, "Automatisch"),
    (Filter::Tree, "Hierarchisch"),
    (Filter::All, "Alle"),
    (Filter::Used, "Verwendete"),
    (Filter::Custom, "Benutzerdefinierte"),
    (Filter::Text, "Textvorlagen"),
    (Filter::Chapter, "Überschriften"),
    (Filter::List, "Listen"),
    (Filter::Index, "Verzeichnisse"),
    (Filter::Special, "Sonderbereiche"),
    (Filter::Html, "HTML-Vorlagen"),
    (Filter::Hidden, "Ausgeblendete"),
];

/// Die sechs Arten: Art, Icon, Hinweis.
const KINDS: [(StyleKind, Icon, &str); 6] = [
    (StyleKind::Para, Icon::ParaDlg, "Absatzvorlagen"),
    (StyleKind::Char, Icon::CharDlg, "Zeichenvorlagen"),
    (StyleKind::Frame, Icon::Frame, "Rahmenvorlagen"),
    (StyleKind::Page, Icon::PageDlg, "Seitenvorlagen"),
    (StyleKind::List, Icon::Bullets, "Listenvorlagen"),
    (StyleKind::Table, Icon::Table, "Tabellenvorlagen"),
];

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {
    /// Ziel für „Vorlage bearbeiten“/„Neue Vorlage“: Die Seitenleiste setzt es, der Dialog nimmt es heraus.
    pub target: Option<(StyleKind, String)>,
    /// Gewählte Art (Index in `KINDS`).
    kind: usize,
    query: String,
    filter: Filter,
    preview: bool,
    /// Zeile mit Tastatur-/Klickauswahl (Name; leer = „Keine Zeichenvorlage“).
    sel: Option<String>,
    /// Zuletzt gesehene aktive Vorlage (zum Einrollen bei Änderung).
    last_active: Option<(usize, Option<String>)>,
    /// Löschen mit Rückfrage.
    confirm: Option<(StyleKind, String)>,
    /// Zwischenspeicher „verwendete Vorlagen“: (Dokumentstand, Art, Namen).
    used: Option<(u64, usize, BTreeSet<String>)>,
    /// Gießkanne: Vorlage, die auf jede neue Textauswahl im Dokument übertragen wird.
    can: Option<String>,
    /// Zuletzt behandelte Auswahl der Gießkanne.
    can_sel: Option<(owndraw_core::ownwrite::Pos, owndraw_core::ownwrite::Pos)>,
    /// Ort der Liste im Bild (für „Auswahl auf die Liste ziehen“).
    list_rect: Option<egui::Rect>,
    /// Die Maustaste wurde mit Textauswahl außerhalb der Liste gedrückt.
    drag_sel: bool,
}

/// Zeile der Liste.
struct Item {
    name: String,
    label: String,
    depth: usize,
    hidden: bool,
    user: bool,
}

/// Eine Aktion aus der Liste (wird nach dem Zeichnen ausgeführt).
enum Act {
    Assign(String),
    Edit(String),
    New(String),
    Hide(String, bool),
    Duplicate(String),
    Delete(String),
}

/// (vom Benutzer, ausgeblendet, Kategorie) einer Vorlage.
fn meta(w: &Writer, kind: StyleKind, name: &str) -> (bool, bool, Option<StyleCat>) {
    let s = &w.d.styles;
    match kind {
        StyleKind::Para => s.para_style(name).map(|x| (x.user, x.hidden, Some(x.cat))),
        StyleKind::Char => s.char_style(name).map(|x| (x.user, x.hidden, None)),
        StyleKind::Page => s.page_style(name).map(|x| (x.user, x.hidden, None)),
        StyleKind::List => s.list_style(name).map(|x| (x.user, x.hidden, None)),
        StyleKind::Frame => s.frame_style(name).map(|x| (x.user, x.hidden, None)),
        StyleKind::Table => s.table_style(name).map(|x| (x.user, false, None)),
    }
    .unwrap_or((false, false, None))
}

/// Aktive Vorlage der Art an der Schreibmarke (None = gemischt/keine).
fn active(w: &mut Writer, kind: StyleKind) -> Option<String> {
    match kind {
        StyleKind::Para => w.fmt().pstyle.clone(),
        StyleKind::Char => w.fmt().cstyle.clone(),
        StyleKind::List => w.fmt().list.as_ref().map(|(l, _)| l.clone()),
        StyleKind::Page => Some(w.cur_page_style()),
        StyleKind::Table => w.table_ctx().and_then(|(s, b, ..)| w.d.table(s, b).map(|t| t.p.style.clone())),
        StyleKind::Frame => w.sel_frame().and_then(|id| w.d.frames.get(&id)).map(|f| f.style.clone()).filter(|s| !s.is_empty()),
    }
}

/// Filter „Automatisch“: zeigt die Vorlagen, die zur Stelle der Schreibmarke passen (Überschriften in Überschriften,
/// Listenvorlagen in Listen, sonst Textvorlagen); für andere Arten alle sichtbaren.
fn auto_filter(w: &mut Writer, kind: StyleKind) -> Filter {
    if kind != StyleKind::Para {
        return Filter::Tree;
    }
    let cat = w.fmt().pstyle.clone().and_then(|n| w.d.styles.para_style(&n).map(|s| s.cat));
    match cat {
        Some(StyleCat::Chapter) => Filter::Chapter,
        Some(StyleCat::List) => Filter::List,
        Some(StyleCat::Index) => Filter::Index,
        Some(StyleCat::Special) => Filter::Special,
        Some(StyleCat::Html) => Filter::Html,
        _ => Filter::Text,
    }
}

/// Zeilen der Liste nach Art, Filter und Suche.
fn items(w: &Writer, kind: StyleKind, filter: Filter, query: &str, used: &BTreeSet<String>) -> Vec<Item> {
    let q = query.trim().to_lowercase();
    let flat = filter != Filter::Tree || !q.is_empty();
    let mut names: Vec<(String, usize)> = if flat {
        let mut v: Vec<String> = styleops::names(&w.d, kind);
        v.sort_by_key(|n| n.to_lowercase());
        v.into_iter().map(|n| (n, 0)).collect()
    } else {
        styleops::tree(&w.d, kind)
    };
    names.retain(|(n, _)| {
        let (user, hidden, cat) = meta(w, kind, n);
        if !q.is_empty() && !n.to_lowercase().contains(&q) {
            return false;
        }
        let by_cat = |k: StyleCat| if kind == StyleKind::Para { cat == Some(k) } else { true };
        match filter {
            Filter::All => true,
            Filter::Hidden => hidden,
            _ if hidden => false,
            Filter::Tree | Filter::Auto => true,
            Filter::Used => used.contains(n),
            Filter::Custom => user,
            Filter::Text => by_cat(StyleCat::Text),
            Filter::Chapter => by_cat(StyleCat::Chapter),
            Filter::List => by_cat(StyleCat::List),
            Filter::Index => by_cat(StyleCat::Index),
            Filter::Special => by_cat(StyleCat::Special),
            Filter::Html => by_cat(StyleCat::Html),
        }
    });
    let mut out: Vec<Item> = Vec::new();
    if kind == StyleKind::Char && q.is_empty() && matches!(filter, Filter::Tree | Filter::All) {
        out.push(Item { name: String::new(), label: "Keine Zeichenvorlage".into(), depth: 0, hidden: false, user: false });
    }
    for (n, depth) in names {
        let (user, hidden, _) = meta(w, kind, &n);
        out.push(Item { label: n.clone(), name: n, depth, hidden, user });
    }
    out
}

/// Schrift und Farbe für die Vorschau einer Vorlage (Größe gedeckelt auf 11–18); `None` ohne Vorschau.
fn look(w: &Writer, ctx: &egui::Context, kind: StyleKind, name: &str) -> Option<(FontId, Color32, f32)> {
    let mut f: CharFmt = match kind {
        StyleKind::Para => w.d.styles.para_style_char(name),
        StyleKind::Char => {
            let mut f = CharFmt::default();
            f.apply(&w.d.styles.char_style_props(name));
            f
        }
        _ => return None,
    };
    if kind == StyleKind::Char && name.is_empty() {
        f = CharFmt::default();
    }
    canvas::ensure_fonts(ctx);
    let key = FontKey::new(&f.font, f.bold, f.italic);
    if !ctx.fonts(|fo| fo.definitions().families.contains_key(&FontFamily::Name(key.id().into()))) {
        return None;
    }
    let size = f.size.clamp(11.0, 18.0);
    let p = pal();
    let lum = |argb: u32| (0.299 * ((argb >> 16) & 255) as f32 + 0.587 * ((argb >> 8) & 255) as f32 + 0.114 * (argb & 255) as f32) / 255.0;
    let col = if f.color >> 24 == 0 || (lum(f.color) - lum(p.card)).abs() < 0.3 { c(p.text) } else { c(f.color) };
    Some((canvas::font_id(key, size), col, size))
}

/// Eine Zeile der Liste malen; liefert die Antwort (Klick, Fokus).
fn paint_row(ui: &mut Ui, id: Id, it: &Item, selected: bool, is_active: bool, look: Option<&(FontId, Color32, f32)>) -> Response {
    let p = pal();
    let h = look.map_or(30.0, |l| (l.2 + 14.0).max(30.0));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    let rr = CornerRadius::same(6);
    if is_active {
        ui.painter().rect_filled(rect, rr, c(p.active));
    } else if selected || resp.hovered() {
        ui.painter().rect_filled(rect, rr, c(p.hover));
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, rr, Stroke::new(1.5, c(p.accent)), StrokeKind::Inside);
    }
    let x = rect.left() + 10.0 + it.depth as f32 * 14.0;
    let (font, col) = match look {
        Some((f, col, _)) => (f.clone(), if is_active { c(p.accent) } else { *col }),
        None => (FontId::proportional(fs::BODY), c(if is_active { p.accent } else if it.hidden { p.dim } else { p.text })),
    };
    let mut right = rect.right() - 8.0;
    if it.hidden {
        let g = ui.painter().layout_no_wrap("ausgeblendet".into(), FontId::proportional(fs::CAPTION), c(p.dim));
        right -= g.size().x;
        ui.painter().galley(pos2(right, rect.center().y - g.size().y / 2.0), g, c(p.dim));
        right -= 6.0;
    }
    let clip = Rect::from_min_max(rect.min, pos2(right.max(x), rect.bottom()));
    ui.painter().with_clip_rect(clip).text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, &it.label, font, col);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &it.label));
    resp
}

/// Menüzeile im Kontextmenü (28 pt hoch). true, wenn gewählt.
fn menu_item(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let r = ui.add_enabled(enabled, egui::Button::new(label).frame(false).min_size(vec2(190.0, 28.0)));
    if r.clicked() {
        ui.close();
        return true;
    }
    false
}

/// Wendet die Vorlage auf die Auswahl an.
fn assign(w: &mut Writer, kind: StyleKind, name: &str, sh: &mut Shared) {
    if w.read_only() {
        sh.toast("Das Dokument ist schreibgeschützt.");
        return;
    }
    let now = sh.now;
    match kind {
        StyleKind::Para => w.set_para_style(name, now),
        StyleKind::Char => w.set_char_style(name, now),
        StyleKind::List => w.set_para(&owndraw_core::ownwrite::ParaProps { list: Some(name.to_string()), ..Default::default() }, now),
        StyleKind::Page => {
            if w.cur.s != BODY {
                sh.toast("Seitenvorlagen gelten nur im Haupttext.");
            } else {
                let cur = w.cur;
                w.apply(now, |d| styleops::apply_page_style(d, cur, name));
            }
        }
        StyleKind::Frame => match (w.d.styles.frame_style_resolved(name), w.sel_frame()) {
            (Some(fs), Some(_)) => w.edit_frame(now, |f| {
                // verknüpft die Vorlage und übernimmt ihre (geerbten) Werte
                f.style = name.to_string();
                f.anchor = fs.anchor;
                f.wrap = fs.wrap;
                f.halign = fs.halign;
                f.valign = fs.valign;
                f.margin = fs.margin;
                f.borders = fs.borders;
                f.bg = fs.bg;
                f.x = fs.x;
                f.y = fs.y;
            }),
            _ => sh.toast("Wähle zuerst einen Rahmen oder ein Objekt aus."),
        },
        StyleKind::Table => match w.table_ctx() {
            Some((s, b, ..)) => w.apply(now, |d| table::apply_style(d, s, b, name)),
            None => sh.toast("Setze die Schreibmarke zuerst in eine Tabelle."),
        },
    }
}

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let ro = w.read_only();
    let mut st = std::mem::take(&mut w.side.styles);
    let mut run: Option<(Cmd, (StyleKind, String))> = None;
    let mut acts: Vec<Act> = Vec::new();
    st.kind = st.kind.min(KINDS.len() - 1);
    let kind = KINDS[st.kind].0;
    let act_name = active(w, kind);

    // ---- Arten und Schnellknöpfe
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        for (i, (_, icon, tip)) in KINDS.iter().enumerate() {
            if widgets::icon_btn(ui, *icon, tip, st.kind == i, true).clicked() && st.kind != i {
                st.kind = i;
                st.sel = None;
                st.confirm = None;
            }
        }
        ui.add_space(sp::S);
        let target = st.sel.clone().filter(|s| !s.is_empty()).or_else(|| act_name.clone()).unwrap_or_default();
        if widgets::icon_btn(ui, Icon::StyleNew, "Neue Vorlage aus Auswahl", false, !ro).clicked() {
            run = Some((Cmd::NewStyle, (kind, act_name.clone().unwrap_or_default())));
        }
        let can_update = !ro && matches!(kind, StyleKind::Para | StyleKind::Char) && act_name.as_deref().is_some_and(|n| !n.is_empty());
        if widgets::icon_btn(ui, Icon::StyleUpdate, "Ausgewählte Vorlage aktualisieren (Absatz- und Zeichenvorlagen)", false, can_update).clicked() {
            let (name, cur, now) = (act_name.clone().unwrap_or_default(), w.cur, sh.now);
            if !w.apply(now, |d| styleops::update_from_selection(d, kind, &name, cur)) {
                sh.toast("Die Vorlage konnte nicht aktualisiert werden.");
            }
        }
        let can_ok = !ro && matches!(kind, StyleKind::Para | StyleKind::Char);
        if widgets::icon_btn(ui, Icon::Brush, "Gießkanne: Vorlage anklicken, dann Text im Dokument markieren, um sie zu übertragen", st.can.is_some(), can_ok).clicked() {
            st.can = if st.can.is_some() { None } else { Some(target.clone()).filter(|t| !t.is_empty()).or(Some(String::new())) };
            st.can_sel = None;
        }
        if widgets::icon_btn(ui, Icon::EditMode, "Vorlage bearbeiten", false, !ro && !target.is_empty()).clicked() {
            run = Some((Cmd::EditStyle, (kind, target)));
        }
    });
    ui.add_space(sp::XS);
    widgets::text(ui, &mut st.query, "Vorlagen suchen …");

    // ---- Liste
    let used = if st.filter == Filter::Used {
        let key = (w.rev, st.kind);
        if st.used.as_ref().map(|u| (u.0, u.1)) != Some(key) {
            st.used = Some((key.0, key.1, styleops::in_use(&w.d, kind)));
        }
        st.used.as_ref().map(|u| u.2.clone()).unwrap_or_default()
    } else {
        BTreeSet::new()
    };
    let eff = if st.filter == Filter::Auto { auto_filter(w, kind) } else { st.filter };
    let list = items(w, kind, eff, &st.query, &used);
    let scroll = st.last_active.as_ref() != Some(&(st.kind, act_name.clone()));
    st.last_active = Some((st.kind, act_name.clone()));
    let height = if narrow(&ctx) { (ctx.content_rect().height() * 0.46 - 190.0).max(110.0) } else { (ctx.content_rect().height() - 330.0).clamp(160.0, 640.0) };
    let ids: Vec<Id> = list.iter().map(|i| ui.make_persistent_id(("w-sty-row", st.kind, &i.name))).collect();
    let mut focused: Option<usize> = None;
    let touch = narrow(&ctx);
    let list_frame = egui::Frame::new().fill(c(pal().sunken)).stroke(Stroke::new(1.0, c(pal().line))).corner_radius(CornerRadius::same(style::btn_r())).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical().id_salt(("w-sty-list", st.kind)).max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show(ui, |ui| {
            if list.is_empty() {
                widgets::hint(ui, "Keine Vorlagen gefunden.");
            }
            for (i, it) in list.iter().enumerate() {
                let lk = if st.preview { look(w, &ctx, kind, &it.name) } else { None };
                let is_active = act_name.as_deref() == Some(it.name.as_str());
                let r = paint_row(ui, ids[i], it, st.sel.as_deref() == Some(it.name.as_str()), is_active, lk.as_ref());
                if r.has_focus() {
                    focused = Some(i);
                }
                if is_active && scroll {
                    r.scroll_to_me(None);
                }
                if r.clicked() {
                    st.sel = Some(it.name.clone());
                    if st.can.is_some() {
                        st.can = Some(it.name.clone());
                        st.can_sel = Some((w.anchor, w.cur));
                    } else if touch {
                        acts.push(Act::Assign(it.name.clone()));
                    }
                }
                if r.double_clicked() {
                    acts.push(Act::Assign(it.name.clone()));
                }
                r.context_menu(|ui| {
                    st.sel = Some(it.name.clone());
                    if menu_item(ui, "Zuweisen", !ro) {
                        acts.push(Act::Assign(it.name.clone()));
                    }
                    let named = !it.name.is_empty();
                    if menu_item(ui, "Neu auf dieser Basis …", !ro) {
                        acts.push(Act::New(it.name.clone()));
                    }
                    if menu_item(ui, "Bearbeiten …", !ro && named) {
                        acts.push(Act::Edit(it.name.clone()));
                    }
                    if menu_item(ui, "Duplizieren", !ro && named) {
                        acts.push(Act::Duplicate(it.name.clone()));
                    }
                    if !matches!(kind, StyleKind::Table) && named && menu_item(ui, if it.hidden { "Einblenden" } else { "Ausblenden" }, !ro) {
                        acts.push(Act::Hide(it.name.clone(), !it.hidden));
                    }
                    if menu_item(ui, "Löschen", !ro && it.user) {
                        acts.push(Act::Delete(it.name.clone()));
                    }
                });
            }
        });
    });
    // Gießkanne und „Auswahl auf die Liste ziehen“
    let list_rect = list_frame.response.rect;
    {
        let (down, released, pos, origin) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.latest_pos(), i.pointer.press_origin()));
        let over = pos.is_some_and(|p| list_rect.contains(p));
        if down && origin.is_some_and(|o| !list_rect.contains(o)) && w.has_text_sel() && !ro {
            st.drag_sel = true;
        }
        if st.drag_sel && down && over {
            ui.painter().rect_stroke(list_rect, CornerRadius::same(style::btn_r()), Stroke::new(2.0, c(pal().accent)), egui::StrokeKind::Inside);
        }
        if released {
            if st.drag_sel && over && w.has_text_sel() && matches!(kind, StyleKind::Para | StyleKind::Char) {
                run = Some((Cmd::NewStyle, (kind, act_name.clone().unwrap_or_default())));
            }
            st.drag_sel = false;
        }
        st.list_rect = Some(list_rect);
    }
    if let Some(name) = st.can.clone().filter(|n| !n.is_empty()) {
        let cur_sel = (w.anchor, w.cur);
        if st.can_sel.is_none() {
            st.can_sel = Some(cur_sel);
        } else if st.can_sel != Some(cur_sel) {
            st.can_sel = Some(cur_sel);
            if w.has_text_sel() && !ui.input(|i| i.pointer.primary_down()) {
                assign(w, kind, &name, sh);
                st.can_sel = Some((w.anchor, w.cur));
            }
        }
    }
    // Pfeiltasten und Enter in der Liste
    if let Some(fi) = focused {
        let (down, up, enter) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter)));
        let next = if down { Some((fi + 1).min(list.len() - 1)) } else if up { Some(fi.saturating_sub(1)) } else { None };
        if let Some(n) = next {
            ui.memory_mut(|m| m.request_focus(ids[n]));
            st.sel = Some(list[n].name.clone());
        }
        st.sel = st.sel.clone().or_else(|| Some(list[fi].name.clone()));
        if enter {
            acts.push(Act::Assign(list[fi].name.clone()));
        }
    }

    // ---- Rückfrage beim Löschen
    if let Some((k, name)) = st.confirm.clone() {
        let mut close = false;
        egui::Frame::new().fill(c(pal().accent_soft)).corner_radius(CornerRadius::same(style::btn_r())).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(format!("„{name}“ wird im Dokument verwendet. Beim Löschen fallen diese Stellen auf die Elternvorlage zurück. Wirklich löschen?")).size(fs::SMALL)).wrap());
            ui.horizontal(|ui| {
                if style::danger_btn(ui, "Löschen", 28.0).clicked() {
                    let now = sh.now;
                    if let Err(e) = w.apply(now, |d| styleops::delete(d, k, &name)) {
                        sh.toast(&e);
                    }
                    close = true;
                }
                if style::outline_btn(ui, "Abbrechen", 28.0).clicked() {
                    close = true;
                }
            });
        });
        if close {
            st.confirm = None;
        }
    }

    // ---- Filter und Vorschau
    ui.horizontal(|ui| {
        widgets::combo(ui, "w-sty-filter", &mut st.filter, FILTERS);
        widgets::check(ui, &mut st.preview, "Vorschau");
    });

    // ---- Aktionen ausführen
    for a in acts {
        match a {
            Act::Assign(n) => assign(w, kind, &n, sh),
            Act::Edit(n) => run = Some((Cmd::EditStyle, (kind, n))),
            Act::New(n) => run = Some((Cmd::NewStyle, (kind, n))),
            Act::Hide(n, h) => {
                if !ro {
                    w.apply(sh.now, |d| styleops::set_hidden(d, kind, &n, h));
                }
            }
            Act::Duplicate(n) => {
                if let Some(new) = w.apply(sh.now, |d| styleops::duplicate(d, kind, &n)) {
                    sh.toast(&format!("„{new}“ angelegt."));
                    st.sel = Some(new);
                }
            }
            Act::Delete(n) => {
                if styleops::in_use(&w.d, kind).contains(&n) {
                    st.confirm = Some((kind, n));
                } else if let Err(e) = w.apply(sh.now, |d| styleops::delete(d, kind, &n)) {
                    sh.toast(&e);
                }
            }
        }
    }
    w.side.styles = st;
    if let Some((cmd, t)) = run {
        w.side.styles.target = Some(t);
        w.run(cmd, sh, &ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Deck, Writer};
    use crate::app::App;
    use crate::settings::{Settings, Theme};
    use crate::softraster::SoftPainter;
    use egui::{Color32, Pos2, Rect, Vec2};
    use owndraw_core::ownwrite::{Pos, BODY};

    /// Rendert Formatvorlagen und Inspektor in PNG-Dateien (Sichtprüfung): `cargo test -p owndraw --lib sidebar::styles -- --ignored`.
    #[test]
    #[ignore]
    fn seitenleiste_bild() {
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        let base = tempfile::tempdir().unwrap();
        for (name, dark, deck, preview) in [("vorlagen", false, Deck::Styles, false), ("vorlagen_vorschau_dunkel", true, Deck::Styles, true), ("inspektor", false, Deck::Inspector, false), ("inspektor_dunkel", true, Deck::Inspector, false)] {
            let mut settings = Settings::default();
            settings.theme = if dark { Theme::Dark } else { Theme::Light };
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), settings, None);
            let mut w = Writer::open(super::super::super::demo::sample(true), None);
            w.view.sidebar = true;
            w.view.deck = deck;
            w.side.styles.preview = preview;
            w.set_cur(Pos::new(BODY, 2, 40), false);
            let ctx = egui::Context::default();
            let size = Vec2::new(1280.0, 800.0);
            let mut sp = SoftPainter::new();
            let mut t = 0.0;
            for _ in 0..6 {
                t += 0.05;
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), focused: true, ..Default::default() };
                let out = ctx.run_ui(raw, |ui| {
                    crate::style::apply(ui.ctx(), &app.sh.settings);
                    app.sh.now = t;
                    w.ui(ui, &mut app.sh);
                });
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                let mut d = out.textures_delta;
                let bg = if dark { Color32::from_rgb(20, 20, 24) } else { Color32::from_rgb(240, 240, 244) };
                sp.paint(size.x as usize, size.y as usize, bg, &prims, 1.0, &mut d);
            }
            let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            image::RgbaImage::from_raw(size.x as u32, size.y as u32, flat).unwrap().save(format!("{dir}/sb_{name}.png")).unwrap();
        }
    }
}
