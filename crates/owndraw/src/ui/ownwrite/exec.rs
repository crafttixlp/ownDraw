//! Befehle ausführen: `run` (alle Befehle aus `cmd.rs`), `enabled`/`checked` für Menüs und Leisten, Tastenkürzel.
//! Befehle, die ein Fenster brauchen, gehen an `dialogs::open`; Datei-Befehle an `files::run`.

use super::cmd::{self, CMDS};
use super::ops::DrawTool;
use super::{dialogs, files, Bar, Cmd, Deck, Edit, Writer, ZoomMode};
use crate::app::{Req, Shared};
use egui::{Key, KeyboardShortcut, Modifiers};
use owndraw_core::ownwrite::edit::{self, Case};
use owndraw_core::ownwrite::frames::{self, ZOp};
use owndraw_core::ownwrite::notes::{self, HfSlot};
use owndraw_core::ownwrite::style::{LIST_BULLET, LIST_NUMBER};
use owndraw_core::ownwrite::table::{self, BorderSet, CellPos};
use owndraw_core::ownwrite::track::{self, Which};
use owndraw_core::ownwrite::{index, lists, nav, styleops};
use owndraw_core::ownwrite::{Align, Anchor, Border, BorderStyle, Break, Caps, CharProps, Control, ControlKind, Field, FrameKind, HAlign, Info, Inline, LineKind, LineSpacing, Owner, ParaProps, Pos, Strike, TextDir, VAlign, VPos, Wrap, LINE_BREAK};

/// Einzugsschritt (1,25 cm) und Abstandsschritt (0,1 cm) in pt.
const INDENT: f32 = 35.43;
const SPACE: f32 = 2.83;
/// Schriftgrößen für „größer/kleiner“.
pub const SIZES: [f32; 29] = [6.0, 7.0, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 32.0, 36.0, 40.0, 44.0, 48.0, 54.0, 60.0, 66.0, 72.0, 80.0, 88.0, 96.0];

/// Vom Administrator ausgeschaltet?
pub fn locked(c: Cmd) -> bool {
    cmd::info(c).is_some_and(|i| !i.feat.is_empty() && crate::locks::locked(i.feat))
}

/// Befehle, die das Dokument nicht ändern (auch bei Schreibschutz möglich).
fn passive(c: Cmd) -> bool {
    use Cmd::*;
    super::extra::passive(c) || super::custom::passive(c) || super::globaldok::passive(c) || super::signatur::passive(c) || matches!(
        c,
        NewDoc | NewFromTemplate | Open | Close | Save | SaveAs | SaveCopy | SaveAsTemplate | Export | ExportPdf | ExportDocx | ExportOdt | Share | PrintPreview | Print | DocProps | Copy | SelectAll | SelMode(_) | Find | GotoPage | TrackShow | TrackNext | TrackPrev | TrackManage | EditMode | ViewNormal | ViewWeb | BarStandard | BarFormat | BarTable | BarFrame | BarDraw | BarTrack | BarForm | StatusBar | Rulers | RulerV | TextBounds | TableBounds | ShowImages | ShowComments | Marks | FieldShading | FieldNames | HiddenParas | Sidebar | DeckProps | DeckStyles | DeckGallery | DeckNavigator | DeckPage | DeckInspector | FullScreen | ZoomPage | ZoomWidth | ZoomOptimal | Zoom(_) | ZoomIn | ZoomOut | ZoomDialog | PageView(_) | SaveImage | SelCell | SelRow | SelCol | SelTable | AutoSpell | WordCount | AutoCorrect | MergePreview | Protect | Shortcuts | Palette | Help | WhatsThis | About | Back | NextPage | PrevPage | GotoHeader | GotoFooter | GotoNoteAnchor | FindNext | FindPrev | ManageStyles | Versions | Rename | Spelling | Reload | OpenRecent(_) | PreviewBrowser | SendMail | OutlineClip | AutoAbstract | HtmlDocs | ViewHideWhitespace | CalcSel | ViewBookmarks | UserData | Thesaurus | AutoGrammar | DocConverter | NewHtml | OutlinePptx | PdfDirect
    )
}

/// Befehle, die trotz Dokumentschutz gehen: Kommentare bei „nur Kommentare“, Zurücksetzen bei „nur Formulare“.
fn protect_ok(w: &Writer, c: Cmd) -> bool {
    use Cmd::*;
    if w.doc.meta.read_only || w.view.read_only || w.view.preview {
        return false;
    }
    match w.protect_mode() {
        Some(1) => matches!(c, Comment | CommentEdit | CommentReply | CommentDone | CommentDelete),
        Some(3) => matches!(c, FormReset),
        _ => false,
    }
}

/// Die Tabelle in der Zwischenablage (aus „Kopieren“ in diesem Dokument).
fn clip_table(w: &Writer) -> Option<&owndraw_core::ownwrite::Table> {
    w.clip.as_ref().and_then(|(_, f)| table::clip_table(f))
}

impl Writer {
    /// Element (Feld, Note, Textmarke …) direkt an der Schreibmarke: erst dahinter, dann davor.
    pub fn inline_near(&self) -> Option<(Pos, &Inline)> {
        let p = self.d.para(self.cur)?;
        let (a, b) = self.sel();
        if self.has_text_sel() && a.b == b.b && b.o == a.o + 1 {
            if let Some(i) = self.d.para(a).and_then(|q| q.inline_at(a.o)) {
                return Some((a, i));
            }
        }
        if let Some(i) = p.inline_at(self.cur.o) {
            return Some((self.cur, i));
        }
        if self.cur.o > 0 {
            if let Some(i) = p.inline_at(self.cur.o - 1) {
                return Some((Pos::new(self.cur.s, self.cur.b, self.cur.o - 1), i));
            }
        }
        None
    }

    /// Kommentar an der Schreibmarke.
    pub fn cur_comment(&self) -> Option<u32> {
        let a = edit::attr_at(&self.d, self.cur);
        if a.cmt != 0 {
            return Some(a.cmt);
        }
        match self.inline_near() {
            Some((_, Inline::Comment(id))) => Some(*id),
            _ => None,
        }
    }

    /// Fuß-/Endnote an der Schreibmarke (Zeichen im Text oder Schreibmarke in der Note).
    pub fn cur_note(&self) -> Option<u32> {
        if let Some((_, Inline::Note(id))) = self.inline_near() {
            return Some(*id);
        }
        match self.d.root_owner(self.cur.s).1 {
            Owner::Note(id) => Some(id),
            _ => None,
        }
    }

    /// Ausgewähltes Bild.
    pub fn sel_image(&self) -> Option<u32> {
        self.sel_frame().filter(|id| matches!(self.d.frames.get(id).map(|f| &f.kind), Some(FrameKind::Image(_))))
    }

    /// Maßstab fest setzen (1.0 = 100 %).
    pub fn set_zoom(&mut self, z: f32) {
        self.view.zoom = z.clamp(0.2, 6.0);
        self.view.zoom_mode = ZoomMode::Manual;
    }

    /// Seitenleiste mit einem Bereich öffnen; derselbe Befehl noch einmal schließt sie.
    pub fn toggle_deck(&mut self, d: Deck) {
        if self.view.sidebar && self.view.deck == d {
            self.view.sidebar = false;
        } else {
            self.view.sidebar = true;
            self.view.deck = d;
        }
    }

    /// Schriftfarbe setzen (0 = automatisch) und als zuletzt benutzt merken.
    pub fn set_font_color(&mut self, col: u32, now: f64) {
        self.last_colors[0] = col;
        self.set_char(&CharProps { color: Some(col), ..Default::default() }, now);
    }

    /// Hervorhebung setzen (0 = keine).
    pub fn set_highlight(&mut self, col: u32, now: f64) {
        self.last_colors[1] = col;
        self.set_char(&CharProps { highlight: Some(col), ..Default::default() }, now);
    }

    /// Absatzhintergrund setzen (0 = keiner).
    pub fn set_para_bg(&mut self, col: u32, now: f64) {
        self.last_colors[2] = col;
        self.set_para(&ParaProps { bg: Some(col), fill: Some(Default::default()), ..Default::default() }, now);
    }

    /// Hintergrund der markierten Zellen setzen (0 = keiner).
    pub fn set_cell_bg(&mut self, col: u32, now: f64) {
        self.last_colors[3] = col;
        let Some((s, b, r0, c0, r1, c1)) = self.table_ctx() else { return };
        if self.read_only() {
            return;
        }
        self.apply(now, |d| table::set_cell_props(d, s, b, r0, c0, r1, c1, &|p| {
            p.bg = col;
            p.fill = Default::default();
        }));
    }

    /// Umrandung der markierten Zellen setzen.
    pub fn set_cell_borders(&mut self, which: BorderSet, line: Border, now: f64) {
        let Some((s, b, r0, c0, r1, c1)) = self.table_ctx() else { return };
        if self.read_only() {
            return;
        }
        self.apply(now, |d| table::set_borders(d, s, b, r0, c0, r1, c1, which, line));
    }

    /// Schriftgröße setzen.
    pub fn set_size(&mut self, size: f32, now: f64) {
        self.set_char(&CharProps { size: Some(size.clamp(2.0, 999.0)), ..Default::default() }, now);
    }

    /// Schrift setzen.
    pub fn set_font(&mut self, name: &str, now: f64) {
        self.set_char(&CharProps { font: Some(name.to_string()), ..Default::default() }, now);
    }

    /// Eigenschaft des ausgewählten Objekts ändern.
    pub fn edit_frame(&mut self, now: f64, f: impl FnOnce(&mut owndraw_core::ownwrite::Frame)) {
        let Some(id) = self.sel_frame() else { return };
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        if let Some(fr) = self.d.frames.get_mut(&id) {
            f(fr);
        }
        self.changed(now);
    }

    /// Schreibmarke in die Kopf- (`footer == false`) oder Fußzeile der aktuellen Seitenvorlage; legt sie bei Bedarf an.
    pub fn enter_header(&mut self, footer: bool, create: bool, now: f64) -> bool {
        let style = self.cur_page_style();
        let story = {
            let ps = self.d.styles.page_or_default(&style);
            let hf = if footer { &ps.p.footer } else { &ps.p.header };
            if hf.on && hf.story != 0 { Some(hf.story) } else { None }
        };
        let story = match story {
            Some(s) => Some(s),
            None if create && !self.read_only() => self.apply(now, |d| if footer { notes::ensure_footer(d, &style, HfSlot::All) } else { notes::ensure_header(d, &style, HfSlot::All) }),
            None => None,
        };
        match story {
            Some(s) if self.d.stories.contains_key(&s) => {
                let p = nav::story_start(&self.d, s);
                self.goto(p);
                true
            }
            _ => false,
        }
    }

    fn word_or_sel(&self) -> Vec<(Pos, Pos)> {
        if self.has_sel() {
            return self.ranges();
        }
        let (a, b) = nav::word_at(&self.d, self.cur);
        vec![(a, b)]
    }
}

/// Darf der Befehl jetzt ausgeführt werden (sonst grau)?
pub fn enabled(w: &Writer, c: Cmd) -> bool {
    use Cmd::*;
    if locked(c) {
        return false;
    }
    if w.read_only() && !passive(c) && !protect_ok(w, c) {
        // Schutz aufheben und Bearbeitungsmodus bleiben erreichbar
        return false;
    }
    if let Some(b) = super::extra::enabled(w, c).or_else(|| super::custom::enabled(w, c)).or_else(|| super::globaldok::enabled(w, c)).or_else(|| super::signatur::enabled(w, c)) {
        return b;
    }
    let tbl = || w.table_ctx().is_some();
    let frm = || w.sel_frame().is_some();
    match c {
        Undo => w.can_undo(),
        ViewHideWhitespace => !w.view.web && w.view.page_view == 0,
        Redo => w.can_redo(),
        Repeat => w.last_cmd.is_some(),
        Cut | Copy => w.has_sel(),
        RowAbove | RowBelow | RowsDialog | ColBefore | ColAfter | ColsDialog | DelRows | DelCols | DelTable | SelCell | SelRow | SelCol | SelTable | RowHeight | RowOptimal | RowsDistribute | ColWidth | ColOptimal | ColsDistribute | SplitCells | MergeTables | SplitTable | ProtectCells | UnprotectCells | AutoFormat | RepeatHeader | RowSplit | TableToText | TableFormula | Sort | TableCaption | TableProps | RowAppend | CellBg | CellBorders | CellVAlign(_) | DelCells | ColMinimal | NumFormat | FormulaBar | CellDir(_) => tbl(),
        PasteNested => clip_table(w).is_some() && w.cell().is_some(),
        PasteRowsAbove | PasteColsBefore => clip_table(w).is_some() && tbl(),
        PasteNewTable => clip_table(w).is_some(),
        TrackRecord => w.protect_mode() != Some(2),
        TrackAccept | TrackReject | TrackAcceptAll | TrackRejectAll => !w.d.revs.is_empty() && w.protect_mode() != Some(2),
        MergeCells => w.cells.is_some_and(|cs| {
            let (r0, c0, r1, c1) = cs.rect();
            (r0, c0) != (r1, c1)
        }),
        TextToTable => w.has_text_sel(),
        ImageProps | Crop | OriginalSize | ReplaceImage | SaveImage | LinkImage | UnlinkImage | ImageMap => w.sel_image().is_some(),
        EditPoints => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| matches!(f.kind, FrameKind::Path { .. })),
        NodeInsert | NodeDelete | NodeToggle => w.edit_pts.is_some() && w.sel_frame() == w.edit_pts.map(|e| e.0),
        UpdateImageLinks => w.d.frames.values().any(|f| matches!(&f.kind, FrameKind::Image(im) if !im.src.is_empty())),
        FrameProps | FrameName | AnchorTo(_) | WrapTo(_) | WrapBehind | ZFront | ZForward | ZBackward | ZBack | RotateLeft | RotateRight | FlipH | FlipV | ObjAlign(_) | EditObject => frm(),
        Caption => frm() || tbl(),
        FrameChain => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| matches!(f.kind, FrameKind::Text { .. }) && f.next == 0),
        FrameUnchain => w.sel_frame().is_some_and(|id| w.d.frames.get(&id).is_some_and(|f| f.next != 0) || frames::chain_prev(&w.d, id).is_some()),
        FrameVertical => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| matches!(f.kind, FrameKind::Text { .. })),
        WrapContour => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.anchor != Anchor::AsChar && !matches!(f.wrap, Wrap::None | Wrap::Through)),
        WrapOutside => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.contour),
        EditLink | RemoveLink => edit::link_at(&w.d, w.cur).is_some(),
        EditField => matches!(w.inline_near(), Some((_, Inline::Field(_)))),
        EditCite => matches!(w.inline_near(), Some((_, Inline::Field(Field::Cite { .. })))),
        EditNote | GotoNoteAnchor => w.cur_note().is_some(),
        EditIndexMark => matches!(w.inline_near(), Some((_, Inline::IndexMark { .. }))),
        ControlProps | ControlWizard => matches!(w.inline_near(), Some((_, Inline::Control(_)))) || w.cur.o > 0 && w.d.para(Pos::new(w.cur.s, w.cur.b, w.cur.o - 1)).is_some_and(|p| matches!(p.inline_at(w.cur.o - 1), Some(Inline::Control(_)))),
        FormRecords => w.d.merge.as_ref().is_some_and(|m| !m.rows.is_empty()) || w.form_rec.is_some(),
        CommentReply | CommentDone | CommentDelete => w.cur_comment().is_some(),
        CommentDeleteAll | CommentsDoneAll | CommentsDeleteBy => !w.d.comments.is_empty(),
        RevComment => !w.d.revs.is_empty(),
        Reload => w.file().is_some(),
        OpenRecent(n) => (n.max(0) as usize) < w.recent_docs.len(),
        OutlineClip | AutoAbstract | OutlinePptx => !lists::headings(&w.d).is_empty(),
        TrackNext | TrackPrev => !w.d.revs.is_empty(),
        NoList | ListRestart | ListNoNumber | ListItemUp | ListItemDown | ListContinue => w.fmt().list.is_some(),
        ListAddTo => true,
        ObjGroup => w.sel_frames().len() >= 2,
        ObjUngroup => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.group != 0),
        ObjGroupEnter => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.group != 0 && f.group != w.group_open),
        ObjGroupLeave => w.group_open != 0,
        ObjDistribute(_) => w.sel_frames().len() >= 3,
        ImageCompress | ImageModeSet(_) | ImageFilterToggle(_) | ImageFxReset => w.sel_image().is_some(),
        UpdateIndex => index::index_at(&w.d, w.cur).is_some(),
        MergeField | MergePreview | MergeRun => w.d.merge.as_ref().is_some_and(|m| !m.head.is_empty()),
        FindNext | FindPrev => !w.find.q.is_empty(),
        _ => true,
    }
}

/// Zustand eines Schalters (Haken im Menü, eingerasteter Knopf).
pub fn checked(w: &Writer, c: Cmd) -> bool {
    use Cmd::*;
    if let Some(b) = super::extra::checked(w, c).or_else(|| super::custom::checked(w, c)).or_else(|| super::globaldok::checked(w, c)) {
        return b;
    }
    let v = &w.view;
    match c {
        TrackRecord => w.d.set.track,
        TrackShow => v.show_changes,
        EditMode => !v.read_only,
        ViewNormal => !v.web,
        ViewWeb => v.web,
        ViewHideWhitespace => v.hide_ws,
        BarStandard => v.bar(Bar::Standard),
        BarFormat => v.bar(Bar::Format),
        BarTable => v.bar(Bar::Table),
        BarFrame => v.bar(Bar::Frame),
        BarDraw => v.bar(Bar::Draw),
        BarTrack => v.bar(Bar::Track),
        BarForm => v.bar(Bar::Form),
        StatusBar => v.statusbar,
        Rulers => v.rulers,
        RulerV => v.ruler_v,
        TextBounds => v.text_bounds,
        TableBounds => v.table_bounds,
        ShowImages => v.show_images,
        ShowComments => v.show_comments,
        Marks => v.marks,
        FieldShading => v.field_shading,
        FieldNames => v.field_names,
        HiddenParas => v.hidden_paras,
        ViewBookmarks => v.bookmarks,
        Sidebar => v.sidebar,
        DeckProps => v.sidebar && v.deck == Deck::Props,
        DeckStyles | ManageStyles => v.sidebar && v.deck == Deck::Styles,
        DeckGallery => v.sidebar && v.deck == Deck::Gallery,
        DeckNavigator => v.sidebar && v.deck == Deck::Navigator,
        DeckPage => v.sidebar && v.deck == Deck::Page,
        DeckInspector => v.sidebar && v.deck == Deck::Inspector,
        FullScreen => v.fullscreen,
        PrintPreview => v.preview,
        ZoomPage => v.zoom_mode == ZoomMode::Page,
        ZoomWidth => v.zoom_mode == ZoomMode::Width,
        ZoomOptimal => v.zoom_mode == ZoomMode::Optimal,
        Zoom(n) => v.zoom_mode == ZoomMode::Manual && (v.zoom * 100.0).round() as i32 == n,
        PageView(n) => v.page_view == n,
        SelMode(n) => w.sel_mode == n,
        Overwrite => w.overwrite,
        CloneFormat => w.brush.is_some(),
        AutoSpell => v.auto_spell,
        AutoGrammar => owndraw_core::ownwrite::grammar::enabled(),
        AutoCorrect => v.auto_correct,
        MergePreview => w.merge_row.is_some(),
        Protect => !w.d.set.protect.is_empty(),
        NumRecognize => w.d.set.num_recognize,
        FormDesign => v.design,
        FormRecords => w.form_rec.is_some(),
        FormulaBar => w.formula_bar.is_some(),
        CellDir(n) => w.table_ctx().and_then(|t| w.d.table(t.0, t.1).and_then(|tb| tb.cell(t.2, t.3))).is_some_and(|cl| cl.p.rot == n),
        Bold | Italic | Underline | UnderlineDouble | Strike | Overline | Sup | Sub | Shadow | Outline | SmallCaps | AlignLeft | AlignCenter | AlignRight | AlignJustify | LineSpacing(_) | Bullets | Numbers | Hyphenation | ParaStyle(_) | CharStyle(_) | ListStyle(_) => {
            let f = w.fmt();
            match c {
                Bold => f.ch.bold == Some(true),
                Italic => f.ch.italic == Some(true),
                Underline => f.ch.underline == Some(LineKind::Single),
                UnderlineDouble => f.ch.underline == Some(LineKind::Double),
                Strike => matches!(f.ch.strike, Some(s) if s != self::Strike::None),
                Overline => matches!(f.ch.overline, Some(s) if s != LineKind::None),
                Sup => f.ch.pos == Some(VPos::Sup),
                Sub => f.ch.pos == Some(VPos::Sub),
                Shadow => f.ch.shadow == Some(true),
                Outline => f.ch.outline == Some(true),
                SmallCaps => f.ch.caps == Some(Caps::Small),
                AlignLeft => f.pa.align == Some(Align::Left),
                AlignCenter => f.pa.align == Some(Align::Center),
                AlignRight => f.pa.align == Some(Align::Right),
                AlignJustify => f.pa.align == Some(Align::Justify),
                LineSpacing(n) => matches!(f.pa.line_spacing, Some(self::LineSpacing::Prop(x)) if (x * 100.0).round() as i32 == n),
                Hyphenation => f.pa.hyphenate == Some(true),
                Bullets => f.list.as_ref().is_some_and(|(n, _)| is_bullet(w, n)),
                Numbers => f.list.as_ref().is_some_and(|(n, _)| !is_bullet(w, n)),
                ParaStyle(n) => f.pstyle.as_deref() == Some(n),
                CharStyle(n) => f.cstyle.as_deref() == Some(n),
                ListStyle(n) => f.list.as_ref().is_some_and(|(l, _)| l == n),
                _ => false,
            }
        }
        AnchorTo(a) => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.anchor == a),
        ImageModeSet(m) => w.sel_image().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| matches!(&f.kind, FrameKind::Image(im) if im.fx.mode == m)),
        ImageFilterToggle(x) => w.sel_image().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| matches!(&f.kind, FrameKind::Image(im) if im.fx.filters.contains(&x))),
        WrapTo(x) => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.wrap == x && !f.behind),
        WrapBehind => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.behind),
        FrameChain => w.chain_from.is_some(),
        FrameVertical => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.vertical),
        WrapContour => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.contour),
        WrapOutside => w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.contour && f.contour_outside),
        ParaLtr => w.fmt().pa.dir == Some(TextDir::Ltr),
        ParaRtl => w.fmt().pa.dir == Some(TextDir::Rtl),
        ParaTtb => w.fmt().pa.dir == Some(TextDir::Ttb),
        RepeatHeader => w.table_ctx().and_then(|t| w.d.table(t.0, t.1)).is_some_and(|t| t.p.header_rows > 0),
        RowSplit => w.table_ctx().and_then(|t| w.d.table(t.0, t.1)).is_some_and(|t| t.p.row_split),
        CellVAlign(n) => w.table_ctx().and_then(|t| w.d.table(t.0, t.1).and_then(|tb| tb.cell(t.2, t.3))).is_some_and(|cl| cl.p.valign == valign(n)),
        _ => false,
    }
}

fn valign(n: i32) -> VAlign {
    match n {
        1 => VAlign::Center,
        2 => VAlign::Bottom,
        _ => VAlign::Top,
    }
}

/// Ist die Listenvorlage `name` eine Aufzählung (erste Ebene mit Zeichen)?
fn is_bullet(w: &Writer, name: &str) -> bool {
    w.d.styles.list_style(name).and_then(|l| l.levels.first()).is_some_and(|l| matches!(l.kind, owndraw_core::ownwrite::NumKind::Bullet(_)))
}

// ---------------------------------------------------------------- Tastenkürzel

/// Wandelt „Strg+Umschalt+F3“ in ein egui-Kürzel.
pub fn parse_keys(s: &str) -> Option<KeyboardShortcut> {
    if s.is_empty() {
        return None;
    }
    let mut m = Modifiers::NONE;
    let (mods, key) = if let Some(rest) = s.strip_suffix("++") { (rest, "+") } else { s.rsplit_once('+').unwrap_or(("", s)) };
    for part in mods.split('+').filter(|p| !p.is_empty()) {
        match part {
            "Strg" => m = m | Modifiers::COMMAND,
            "Umschalt" => m = m | Modifiers::SHIFT,
            "Alt" => m = m | Modifiers::ALT,
            _ => return None,
        }
    }
    let k = match key {
        "+" => Key::Plus,
        "-" => Key::Minus,
        "[" => Key::OpenBracket,
        "]" => Key::CloseBracket,
        "Enter" => Key::Enter,
        "Esc" => Key::Escape,
        "Tab" => Key::Tab,
        "Leertaste" => Key::Space,
        "Unten" => Key::ArrowDown,
        "Oben" => Key::ArrowUp,
        "Links" => Key::ArrowLeft,
        "Rechts" => Key::ArrowRight,
        "Bild↑" => Key::PageUp,
        "Bild↓" => Key::PageDown,
        "Rücktaste" => Key::Backspace,
        "Entf" => Key::Delete,
        "Einfg" => Key::Insert,
        "Pos1" => Key::Home,
        "Ende" => Key::End,
        k => Key::from_name(k)?,
    };
    Some(KeyboardShortcut::new(m, k))
}

fn table_of_keys() -> Vec<(KeyboardShortcut, Cmd)> {
    let mut v: Vec<(KeyboardShortcut, Cmd)> = CMDS
        .iter()
        // Tab, Einfg, Rücktaste und Zwischenablage verarbeitet die Dokumentansicht selbst
        .filter(|i| !matches!(i.cmd, Cmd::ListDemote | Cmd::ListPromote | Cmd::Overwrite | Cmd::DelWord | Cmd::Cut | Cmd::Copy | Cmd::Paste | Cmd::FormulaBar))
        .filter_map(|i| parse_keys(cmd::keys_of(i)).map(|k| (k, i.cmd)))
        .collect();
    // mehr Zusatztasten zuerst, sonst schluckt „Strg+S“ auch „Strg+Umschalt+S“
    let n = |m: &Modifiers| m.command as u8 + m.shift as u8 + m.alt as u8 + m.ctrl as u8;
    v.sort_by_key(|(k, _)| std::cmp::Reverse(n(&k.modifiers)));
    v
}

/// Tastenkürzel des Bildes auswerten (vor der Dokumentansicht, damit sie die Tasten nicht als Text sieht).
pub fn shortcuts(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    // Tippt jemand in ein Eingabefeld (Seitenleiste, Suche), gelten nur F-Tasten und wenige Befehle
    let elsewhere = ctx.memory(|m| m.focused().is_some()) && !w.doc_focus;
    let mut hit = None;
    ctx.input_mut(|i| {
        if i.events.iter().all(|e| !matches!(e, egui::Event::Key { pressed: true, .. })) {
            return;
        }
        let table = table_of_keys();
        for (k, c) in table.iter() {
            if elsewhere {
                let fkey = k.logical_key.name().starts_with('F') && k.logical_key.name().len() > 1;
                if !fkey && !matches!(c, Cmd::Find | Cmd::Replace | Cmd::Save | Cmd::Print | Cmd::Palette) {
                    continue;
                }
            }
            // „Strg++“ kommt je nach Tastatur als Plus oder Gleich
            let alt = (k.logical_key == Key::Plus).then(|| KeyboardShortcut::new(k.modifiers, Key::Equals));
            if i.consume_shortcut(k) || alt.is_some_and(|a| i.consume_shortcut(&a)) {
                hit = Some(*c);
                break;
            }
        }
    });
    // F2: in einer Tabelle die Formelleiste, sonst Textfeld
    let mut hit = match hit {
        Some(Cmd::TextBox) if w.table_ctx().is_some() => Some(Cmd::FormulaBar),
        // Strg+Plus: bei markiertem Text rechnen, sonst vergrößern
        Some(Cmd::ZoomIn) if w.has_text_sel() && enabled(w, Cmd::CalcSel) => Some(Cmd::CalcSel),
        h => h,
    };
    // F3: steht vor der Schreibmarke ein AutoText-Kürzel, schreibt F3 es aus (sonst: weitersuchen)
    if hit == Some(Cmd::FindNext) && w.autotext_ready(sh) {
        hit = Some(Cmd::AutoTextExpand);
    }
    if let Some(c) = hit {
        if enabled(w, c) {
            w.run(c, sh, ctx);
        } else if locked(c) {
            sh.toast(crate::locks::HINT);
        }
    }
}

// ---------------------------------------------------------------- Ausführen

/// Führt einen Befehl aus.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) {
    if w.whats_this && c != Cmd::WhatsThis {
        w.whats_this = false;
        dialogs::tools::explain(w, c);
        return;
    }
    // Name des Befehls als Beschreibung des Rückgängig-Schritts
    w.zu.label = cmd::label(c).trim_end_matches('…').trim().to_string();
    super::custom::note(w, c);
    run_inner(w, c, sh, ctx);
    w.zu.label.clear();
}

fn run_inner(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) {
    if locked(c) {
        sh.toast(crate::locks::HINT);
        return;
    }
    // Teilen und einladen ändert das Dokument nicht (auch mit Leserecht)
    if c == Cmd::LiveShare {
        super::live::share_cmd(w, sh);
        return;
    }
    if w.protect_mode() == Some(2) && matches!(c, Cmd::TrackRecord | Cmd::TrackAccept | Cmd::TrackReject | Cmd::TrackAcceptAll | Cmd::TrackRejectAll) {
        sh.toast("Das Dokument ist geschützt: Änderungen werden immer aufgezeichnet und können nur ohne Schutz angenommen werden.");
        return;
    }
    if w.read_only() && !passive(c) && !protect_ok(w, c) {
        sh.toast(if !w.d.set.protect.is_empty() { "Das Dokument ist geschützt (Extras ▸ Dokument schützen …)." } else { "Das Dokument ist schreibgeschützt." });
        return;
    }
    if c == Cmd::Repeat {
        if let Some(l) = w.last_cmd {
            run(w, l, sh, ctx);
        }
        return;
    }
    if super::extra::run(w, c, sh, ctx) || view(w, c, sh, ctx) || files::run(w, c, sh, ctx) {
        return;
    }
    if direct(w, c, sh, ctx) {
        w.last_cmd = Some(c);
        return;
    }
    match dialogs::open(c, w, sh) {
        Some(d) => w.dlg = Some(d),
        None => sh.toast(&format!("„{}“ ist hier nicht möglich.", cmd::label(c).trim_end_matches('…').trim())),
    }
}

/// Ansicht, Auswahl, Navigation (ändert das Dokument nicht).
fn view(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    use Cmd::*;
    let now = sh.now;
    let tog = |b: &mut bool| *b = !*b;
    if super::custom::run(w, c, sh, ctx) || super::globaldok::run(w, c, sh, ctx) || super::signatur::run(w, c, sh, ctx) {
        return true;
    }
    match c {
        Undo => w.undo(now),
        Redo => w.redo(now),
        Cut => w.cut_rich(ctx, sh, now),
        Copy => w.copy_rich(ctx, sh),
        Paste | PastePlain => {
            w.paste_plain = c == PastePlain;
            if crate::platform::WEB || cfg!(target_os = "android") {
                // der Browser gibt die Zwischenablage nur über Strg+V frei
                let plain = std::mem::take(&mut w.paste_plain);
                if !w.paste_internal(plain, now) {
                    sh.toast_for("Zum Einfügen aus anderen Apps bitte Strg+V drücken oder lange tippen.", 4.0);
                }
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
        }
        SelectAll => w.select_all(),
        SelMode(n) => {
            w.sel_mode = if w.sel_mode == n { 0 } else { n };
            if w.sel_mode < 2 {
                w.clear_multi();
            }
        }
        Overwrite => tog(&mut w.overwrite),
        DelWord => w.backspace(true, now),
        Find => {
            if w.has_text_sel() {
                let t = w.sel_text();
                if !t.contains('\n') && t.chars().count() <= 80 {
                    w.find.q = t;
                }
            }
            w.find.open = true;
            w.find.focus = true;
        }
        FindNext | FindPrev => {
            if !w.find_step(if c == FindNext { 1 } else { -1 }) {
                sh.toast("Nichts gefunden");
            }
        }
        NextPage | PrevPage => {
            let n = w.layout().pages.len();
            let cur = w.canvas.top_page;
            w.goto_page = Some(if c == NextPage { (cur + 1).min(n.saturating_sub(1)) } else { cur.saturating_sub(1) });
        }
        GotoHeader | GotoFooter => {
            if !w.enter_header(c == GotoFooter, false, now) {
                sh.toast(if c == GotoFooter { "Diese Seite hat keine Fußzeile (Einfügen ▸ Kopf-/Fußzeile)." } else { "Diese Seite hat keine Kopfzeile (Einfügen ▸ Kopf-/Fußzeile)." });
            }
        }
        GotoNoteAnchor => w.leave_story(),
        TrackShow => {
            tog(&mut w.view.show_changes);
            w.relayout();
        }
        TrackNext | TrackPrev => {
            let ch = track::changes(&w.d);
            let order = w.d.reading_order();
            let rank = |p: Pos| (order.iter().position(|x| *x == (p.s, p.b)).unwrap_or(usize::MAX), p.o);
            let (a, b) = w.sel();
            let hit = if c == TrackNext { ch.iter().find(|x| rank(x.a) >= rank(b) && (x.a, x.b) != (a, b)).or(ch.first()) } else { ch.iter().rev().find(|x| rank(x.a) < rank(a)).or(ch.last()) };
            match hit {
                Some(x) => {
                    let (a, b) = (x.a, x.b);
                    w.select(a, b);
                    w.reveal = true;
                }
                None => sh.toast("Keine Änderungen"),
            }
        }
        EditMode => {
            if w.view.read_only && !w.d.set.modify_pw.is_empty() && !w.zu.sec.modify_ok {
                // Schreibschutz-Kennwort: erst das Kennwort, dann bearbeiten
                sh.toast("Schreibgeschützt mit Kennwort – bitte das Kennwort eingeben.");
                w.dlg = Some(Box::new(dialogs::tools::security_dlg(w)));
            } else {
                tog(&mut w.view.read_only)
            }
        }
        ViewNormal => {
            w.view.web = false;
            w.relayout();
        }
        ViewWeb => {
            w.view.web = true;
            w.relayout();
        }
        ViewHideWhitespace => w.view.hide_ws = !w.view.hide_ws,
        BarStandard => tog(&mut w.view.bars[Bar::Standard as usize]),
        BarFormat => tog(&mut w.view.bars[Bar::Format as usize]),
        BarTable => tog(&mut w.view.bars[Bar::Table as usize]),
        BarFrame => tog(&mut w.view.bars[Bar::Frame as usize]),
        BarDraw => tog(&mut w.view.bars[Bar::Draw as usize]),
        BarTrack => tog(&mut w.view.bars[Bar::Track as usize]),
        BarForm => tog(&mut w.view.bars[Bar::Form as usize]),
        StatusBar => tog(&mut w.view.statusbar),
        Rulers => tog(&mut w.view.rulers),
        RulerV => {
            tog(&mut w.view.ruler_v);
            w.view.rulers |= w.view.ruler_v;
        }
        TextBounds => tog(&mut w.view.text_bounds),
        TableBounds => tog(&mut w.view.table_bounds),
        ShowImages => tog(&mut w.view.show_images),
        ShowComments => tog(&mut w.view.show_comments),
        Marks => {
            tog(&mut w.view.marks);
            w.relayout();
        }
        FieldShading => tog(&mut w.view.field_shading),
        FieldNames => {
            tog(&mut w.view.field_names);
            w.relayout();
        }
        HiddenParas => {
            tog(&mut w.view.hidden_paras);
            w.relayout();
        }
        ViewBookmarks => tog(&mut w.view.bookmarks),
        Sidebar => tog(&mut w.view.sidebar),
        DeckProps => w.toggle_deck(Deck::Props),
        DeckStyles => w.toggle_deck(Deck::Styles),
        ManageStyles => {
            w.view.sidebar = true;
            w.view.deck = Deck::Styles;
        }
        DeckGallery => w.toggle_deck(Deck::Gallery),
        DeckNavigator => w.toggle_deck(Deck::Navigator),
        DeckPage => w.toggle_deck(Deck::Page),
        DeckInspector => w.toggle_deck(Deck::Inspector),
        FullScreen => {
            tog(&mut w.view.fullscreen);
            if crate::platform::fullscreen_available() && crate::platform::is_fullscreen() != w.view.fullscreen {
                crate::platform::toggle_fullscreen();
            }
            if w.view.fullscreen {
                sh.toast("Vollbild – Esc beendet");
            }
        }
        ZoomPage => w.view.zoom_mode = ZoomMode::Page,
        ZoomWidth => w.view.zoom_mode = ZoomMode::Width,
        ZoomOptimal => w.view.zoom_mode = ZoomMode::Optimal,
        Zoom(n) => w.set_zoom(n as f32 / 100.0),
        ZoomIn => w.set_zoom(((w.view.zoom * 100.0 / 10.0).round() + 1.0) / 10.0),
        ZoomOut => w.set_zoom(((w.view.zoom * 100.0 / 10.0).round() - 1.0) / 10.0),
        PageView(n) => w.view.page_view = n,
        SelCell | SelRow | SelCol | SelTable => {
            if let Some((s, b, r0, c0, r1, c1)) = w.table_ctx() {
                let (nr, nc) = w.d.table(s, b).map(|t| (t.nrows(), t.ncols())).unwrap_or((1, 1));
                match c {
                    SelCell => w.select_cells(s, b, r0, c0, r1, c1),
                    SelRow => w.select_cells(s, b, r0, 0, r1, nc - 1),
                    SelCol => w.select_cells(s, b, 0, c0, nr - 1, c1),
                    _ => w.select_cells(s, b, 0, 0, nr - 1, nc - 1),
                }
            }
        }
        AutoSpell => tog(&mut w.view.auto_spell),
        AutoGrammar => {
            owndraw_core::ownwrite::grammar::set_enabled(!owndraw_core::ownwrite::grammar::enabled());
            dialogs::tools::save_spell_settings(sh);
            w.relayout();
        }
        AutoCorrect => tog(&mut w.view.auto_correct),
        MergePreview => {
            w.merge_row = if w.merge_row.is_some() { None } else { Some(0) };
            w.relayout();
        }
        Palette => w.palette = Some(String::new()),
        Rename => w.rename = Some(w.name().to_string()),
        Help => sh.reqs.push(Req::OpenTutorial),
        WhatsThis => {
            w.whats_this = !w.whats_this;
            if w.whats_this {
                sh.toast_for("Direkthilfe: Klicke einen Befehl in Menü, Leiste oder Statusleiste an – er wird erklärt, nicht ausgeführt. Umschalt+F1 beendet.", 5.0);
            }
        }
        Back | Close => sh.reqs.push(Req::Back),
        _ => return false,
    }
    true
}

/// Befehle, die das Dokument sofort ändern (ohne Fenster). `true` = erledigt.
fn direct(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    use Cmd::*;
    let now = sh.now;
    let cp = CharProps::default;
    let pp = ParaProps::default;
    match c {
        // ---- Zeichen ----
        Bold => w.toggle_char(|c| c.bold, |c, v| c.bold = Some(v), now),
        Italic => w.toggle_char(|c| c.italic, |c, v| c.italic = Some(v), now),
        Shadow => w.toggle_char(|c| c.shadow, |c, v| c.shadow = Some(v), now),
        Outline => w.toggle_char(|c| c.outline, |c, v| c.outline = Some(v), now),
        Underline | UnderlineDouble => {
            let want = if c == Underline { LineKind::Single } else { LineKind::Double };
            let on = w.fmt().ch.underline == Some(want);
            w.set_char(&CharProps { underline: Some(if on { LineKind::None } else { want }), ..cp() }, now);
        }
        Overline => {
            let on = matches!(w.fmt().ch.overline, Some(k) if k != LineKind::None);
            w.set_char(&CharProps { overline: Some(if on { LineKind::None } else { LineKind::Single }), ..cp() }, now);
        }
        Strike => {
            let on = matches!(w.fmt().ch.strike, Some(k) if k != self::Strike::None);
            w.set_char(&CharProps { strike: Some(if on { self::Strike::None } else { self::Strike::Single }), ..cp() }, now);
        }
        Sup | Sub => {
            let want = if c == Sup { VPos::Sup } else { VPos::Sub };
            let on = w.fmt().ch.pos == Some(want);
            w.set_char(&CharProps { pos: Some(if on { VPos::Base } else { want }), ..cp() }, now);
        }
        SmallCaps => {
            let on = w.fmt().ch.caps == Some(Caps::Small);
            w.set_char(&CharProps { caps: Some(if on { Caps::None } else { Caps::Small }), ..cp() }, now);
        }
        FontUp | FontDown => {
            let s = w.fmt().ch.size.unwrap_or(12.0);
            let n = if c == FontUp { SIZES.iter().copied().find(|x| *x > s + 0.01).unwrap_or(s + 8.0) } else { SIZES.iter().rev().copied().find(|x| *x < s - 0.01).unwrap_or((s - 1.0).max(2.0)) };
            w.set_size(n, now);
        }
        CaseUpper | CaseLower | CaseToggle | CaseSentence | CaseTitle => {
            let case = match c {
                CaseUpper => Case::Upper,
                CaseLower => Case::Lower,
                CaseSentence => Case::Sentence,
                CaseTitle => Case::Title,
                _ => {
                    // Umschalt+F3: klein → Jedes Wort Groß → GROSS → klein
                    let t: String = w.word_or_sel().iter().map(|(a, b)| edit::text_of(&w.d, *a, *b)).collect();
                    let letters: Vec<char> = t.chars().filter(|x| x.is_alphabetic()).collect();
                    if letters.iter().all(|x| x.is_lowercase()) {
                        Case::Title
                    } else if letters.iter().all(|x| x.is_uppercase()) {
                        Case::Lower
                    } else {
                        Case::Upper
                    }
                }
            };
            let rs = w.word_or_sel();
            w.apply(now, |d| rs.iter().for_each(|(a, b)| edit::change_case(d, *a, *b, case)));
        }
        FontColor => w.set_font_color(w.last_colors[0], now),
        Highlight => w.set_highlight(w.last_colors[1], now),
        ParaBg => w.set_para_bg(w.last_colors[2], now),
        CellBg => w.set_cell_bg(w.last_colors[3], now),
        CellBorders => w.set_cell_borders(BorderSet::All, Border { w: 0.5, style: BorderStyle::Solid, color: 0xFF000000 }, now),
        CloneFormat => {
            w.brush = if w.brush.is_some() { None } else { Some((edit::attr_at(&w.d, w.cur).for_typing(), w.fmt().pstyle.clone().unwrap_or_default())) };
            w.brush_multi = false;
            w.brush_para = None;
            if w.brush.is_some() {
                // Strg gedrückt: nur Zeichenformat; sonst auch die direkten Absatzeigenschaften mitnehmen
                let chars_only = ctx.input(|i| i.modifiers.command);
                if !chars_only {
                    w.brush_para = w.d.story(w.cur.s).para(w.cur.b).map(|p| p.p.clone());
                }
                sh.toast(if chars_only { "Zeichenformat aufgenommen – jetzt den Zieltext markieren (Esc bricht ab)." } else { "Format aufgenommen – jetzt den Zieltext markieren (Doppelklick auf den Pinsel: mehrfach, Esc beendet)." });
            }
            return true;
        }
        ClearFormat => w.clear_format(now),
        UpdateStyle => {
            // die Absatzvorlage an der Schreibmarke übernimmt die direkte Formatierung der Stelle
            let (pos, name) = (w.cur, w.para_style_now().unwrap_or_default());
            let mut ok = false;
            w.apply(now, |d| ok = owndraw_core::ownwrite::styleops::update_from_selection(d, owndraw_core::ownwrite::styleops::StyleKind::Para, &name, pos));
            sh.toast(&if ok { format!("Vorlage „{name}“ aktualisiert.") } else { "Hier gibt es nichts zu übernehmen.".to_string() });
        }
        ParaStyle(n) => w.set_para_style(n, now),
        CharStyle(n) => w.set_char_style(n, now),
        ListStyle(n) => w.set_para(&ParaProps { list: Some(n.to_string()), ..pp() }, now),

        // ---- Absatz ----
        AlignLeft => w.set_para(&ParaProps { align: Some(Align::Left), ..pp() }, now),
        AlignCenter => w.set_para(&ParaProps { align: Some(Align::Center), ..pp() }, now),
        AlignRight => w.set_para(&ParaProps { align: Some(Align::Right), ..pp() }, now),
        AlignJustify => w.set_para(&ParaProps { align: Some(Align::Justify), ..pp() }, now),
        LineSpacing(n) => w.set_para(&ParaProps { line_spacing: Some(self::LineSpacing::Prop(n as f32 / 100.0)), ..pp() }, now),
        ParaSpaceUp | ParaSpaceDown => {
            let f = w.fmt();
            let d = if c == ParaSpaceUp { SPACE } else { -SPACE };
            w.set_para(&ParaProps { space_before: Some((f.pa.space_before.unwrap_or(0.0) + d).max(0.0)), space_after: Some((f.pa.space_after.unwrap_or(0.0) + d).max(0.0)), ..pp() }, now);
        }
        Indent | Outdent => {
            let f = w.fmt();
            if f.list.is_some() {
                w.list_level(if c == Indent { 1 } else { -1 }, now);
            } else {
                let d = if c == Indent { INDENT } else { -INDENT };
                w.set_para(&ParaProps { indent_left: Some((f.pa.indent_left.unwrap_or(0.0) + d).max(0.0)), ..pp() }, now);
            }
        }
        HangingIndent => {
            let f = w.fmt();
            let (l, first) = (f.pa.indent_left.unwrap_or(0.0), f.pa.indent_first.unwrap_or(0.0));
            if first < 0.0 {
                w.set_para(&ParaProps { indent_left: Some((l + first).max(0.0)), indent_first: Some(0.0), ..pp() }, now);
            } else {
                w.set_para(&ParaProps { indent_left: Some(l + INDENT), indent_first: Some(-INDENT), ..pp() }, now);
            }
        }
        Hyphenation => {
            let on = w.fmt().pa.hyphenate == Some(true);
            w.set_para(&ParaProps { hyphenate: Some(!on), ..pp() }, now);
        }
        Bullets => w.toggle_list(LIST_BULLET, now),
        Numbers => w.toggle_list(LIST_NUMBER, now),
        NoList => w.set_para(&ParaProps { list: Some(String::new()), ..pp() }, now),
        ListDemote | ListPromote => {
            let d = if c == ListDemote { 1 } else { -1 };
            if w.fmt().list.is_some() {
                w.list_level(d, now);
            } else {
                let (a, b) = w.sel();
                w.apply(now, |doc| lists::shift_outline(doc, a, b, d));
            }
        }
        MoveDown | MoveUp => {
            let (a, b) = w.sel();
            let dir = if c == MoveDown { 1 } else { -1 };
            w.begin(Edit::Other, now);
            if let Some((na, nb)) = edit::move_blocks(&mut w.d, a, b, dir) {
                w.anchor = na;
                w.cur = nb;
                w.origin = na;
            }
            w.changed(now);
        }
        ListRestart => {
            let cur = w.cur;
            let on = w.d.para(cur).is_some_and(|p| p.restart != 0);
            w.apply(now, |d| lists::restart(d, cur, if on { None } else { Some(1) }));
        }
        ListNoNumber => {
            let cur = w.cur;
            w.apply(now, |d| lists::toggle_no_num(d, cur));
        }
        ListContinue => {
            let cur = w.cur;
            if !w.apply(now, |d| lists::continue_list(d, cur)) {
                sh.toast("Vor dieser Liste gibt es keine Liste derselben Vorlage zum Fortsetzen (oder sie zählt schon weiter).");
            }
        }
        ListAddTo => {
            let (a, b) = w.sel();
            if !w.apply(now, |d| lists::add_to_list(d, a, b)) {
                sh.toast("Vor der Auswahl gibt es keine Liste, zu der sich die Absätze hinzufügen lassen.");
            }
        }
        ListItemUp | ListItemDown => {
            let cur = w.cur;
            let dir = if c == ListItemDown { 1 } else { -1 };
            w.begin(Edit::Other, now);
            let moved = lists::move_item(&mut w.d, cur, dir);
            w.changed(now);
            match moved {
                Some(p) => w.set_cur(p, false),
                None => sh.toast("Der Eintrag lässt sich hier nicht weiter verschieben."),
            }
        }

        // ---- Einfügen ----
        PageBreak | ColumnBreak => {
            w.begin(Edit::Other, now);
            w.delete_sel();
            let p = if c == PageBreak { styleops::page_break(&mut w.d, w.cur, None, None) } else { styleops::column_break(&mut w.d, w.cur) };
            w.set_cur(p, false);
            w.changed(now);
        }
        LineBreak => w.type_text(&LINE_BREAK.to_string(), now),
        Nbsp => w.type_text("\u{A0}", now),
        Nbhyphen => w.type_text("\u{2011}", now),
        SoftHyphen => w.type_text("\u{AD}", now),
        NarrowNbsp => w.type_text("\u{202F}", now),
        InsertTab => w.type_text("\t", now),
        ZeroWidthSpace => w.type_text("\u{200B}", now),
        WordJoiner => w.type_text("\u{2060}", now),
        Lrm => w.type_text("\u{200E}", now),
        Rlm => w.type_text("\u{200F}", now),
        UnicodeToggle => w.unicode_toggle(now),
        DelSentenceEnd => w.delete_sentence(true, now),
        DelSentenceStart => w.delete_sentence(false, now),
        CommentsDoneAll => {
            let n = w.apply(now, |d| notes::set_all_done(d, true));
            sh.toast(&if n == 0 { "Alle Kommentare sind schon erledigt".to_string() } else { format!("{n} Kommentare als erledigt markiert") });
        }
        HRule => {
            w.begin(Edit::Other, now);
            w.delete_sel();
            let mut p = w.cur;
            if w.d.para(p).is_some_and(|q| !q.is_empty()) {
                p = edit::split_para(&mut w.d, p);
            }
            edit::set_para_style(&mut w.d, p, p, "Horizontale Linie");
            let q = edit::split_para(&mut w.d, p);
            edit::set_para_style(&mut w.d, q, q, "Textkörper");
            w.set_cur(q, false);
            w.changed(now);
        }
        Footnote | Endnote => {
            w.begin(Edit::Other, now);
            let (a, _) = w.sel();
            let at = if w.has_text_sel() { w.sel().1 } else { a };
            let (_, p) = notes::insert_note(&mut w.d, at, c == Endnote, "");
            w.set_cur(p, false);
            w.changed(now);
        }
        FieldPage => w.insert_field(Field::PageNumber { offset: 0 }, now),
        FieldPages => w.insert_field(Field::PageCount, now),
        FieldDate => w.insert_field(Field::Date { fixed: None, fmt: "TT.MM.JJJJ".into() }, now),
        FieldTime => w.insert_field(Field::Time { fixed: None, fmt: "HH:MM".into() }, now),
        FieldTitle => w.insert_field(Field::Info(Info::Title), now),
        FieldAuthor => w.insert_field(Field::Info(Info::Author), now),
        FieldSubject => w.insert_field(Field::Info(Info::Subject), now),
        FieldInput => w.insert_field(Field::Input { hint: "Eingabe".into(), text: String::new(), var: String::new() }, now),
        FieldPlaceholder => w.insert_field(Field::Placeholder { hint: "Text".into(), kind: Default::default() }, now),
        Header | Footer => {
            let footer = c == Footer;
            let style = w.cur_page_style();
            let on = {
                let ps = w.d.styles.page_or_default(&style);
                if footer { ps.p.footer.on } else { ps.p.header.on }
            };
            if on {
                // ausschalten; steht die Schreibmarke darin, zurück in den Text
                if matches!(w.d.root_owner(w.cur.s).1, Owner::Header(_) | Owner::Footer(_)) {
                    w.leave_story();
                }
                w.apply(now, |d| if footer { notes::set_footer_on(d, &style, false) } else { notes::set_header_on(d, &style, false) });
            } else {
                w.enter_header(footer, true, now);
            }
        }
        Shape(k) => {
            w.draw_tool = Some(DrawTool::Shape(k));
            sh.toast("Form auf der Seite aufziehen oder antippen (Esc bricht ab).");
            return true;
        }
        PolygonTool | CurveTool => {
            w.poly.clear();
            w.draw_tool = Some(DrawTool::Poly { curve: c == CurveTool });
            sh.toast(if c == CurveTool { "Auf die Seite klicken; Ziehen formt die Kurve. Doppelklick oder Enter beendet, Esc bricht ab." } else { "Eckpunkte anklicken. Klick auf den ersten Punkt schließt, Doppelklick oder Enter beendet offen, Esc bricht ab." });
            return true;
        }
        EditPoints => {
            match w.sel_frame() {
                Some(id) if w.edit_pts.map(|e| e.0) == Some(id) => w.edit_pts = None,
                Some(id) => {
                    w.edit_pts = Some((id, 0));
                    sh.toast("Knoten ziehen; Entf löscht den gewählten Knoten, Menü Einfügen ▸ Grafik fügt ein oder glättet.");
                }
                None => {}
            }
            return true;
        }
        NodeInsert => {
            w.node_insert(now);
        }
        NodeDelete => {
            if !w.node_delete(now) {
                sh.toast("Es bleiben mindestens zwei Knoten.");
            }
        }
        NodeToggle => {
            w.node_toggle(now);
        }
        TextBox => {
            w.draw_tool = Some(DrawTool::TextBox);
            sh.toast("Textfeld auf der Seite aufziehen oder antippen (Esc bricht ab).");
            return true;
        }
        FrameDraw => {
            w.draw_tool = Some(DrawTool::Frame);
            sh.toast("Rahmen auf der Seite aufziehen (Esc bricht ab).");
            return true;
        }
        Control(k) => {
            let n = w.d.reading_order().len();
            let mut ctl = self::Control { kind: k, name: format!("Feld{}", n + 1), ..self::Control::default() };
            match k {
                ControlKind::Check => ctl.label = "Markierfeld".into(),
                ControlKind::Radio => {
                    ctl.label = "Option".into();
                    ctl.group = "Gruppe1".into();
                }
                ControlKind::Button => {
                    ctl.label = "Schaltfläche".into();
                    ctl.w = 80.0;
                }
                ControlKind::ImageButton => {
                    ctl.label = "Schaltfläche".into();
                    ctl.w = 60.0;
                }
                ControlKind::Label => ctl.label = "Beschriftung".into(),
                ControlKind::List | ControlKind::Combo => {
                    ctl.value = "Eintrag 1".into();
                    ctl.items = vec!["Eintrag 1".to_string(), "Eintrag 2".into(), "Eintrag 3".into()];
                    ctl.w = 110.0;
                }
                ControlKind::Date => ctl.w = 80.0,
                ControlKind::Number => {
                    ctl.value = "0".into();
                    ctl.w = 60.0;
                }
                ControlKind::Time => ctl.w = 60.0,
                ControlKind::Currency => ctl.w = 90.0,
                ControlKind::Formatted => {
                    ctl.fmt = "#.##0,00".into();
                    ctl.w = 90.0;
                }
                ControlKind::Pattern => {
                    ctl.fmt = "99.99.9999".into();
                    ctl.label = "TT.MM.JJJJ".into();
                    ctl.w = 90.0;
                }
                ControlKind::Group => {
                    ctl.label = "Gruppe".into();
                    ctl.w = 220.0;
                    ctl.h = 56.0;
                }
                ControlKind::Spin => {
                    ctl.value = "0".into();
                    ctl.min = 0.0;
                    ctl.max = 100.0;
                    ctl.step = 1.0;
                    ctl.w = 60.0;
                }
                ControlKind::Scroll => {
                    ctl.value = "0".into();
                    ctl.min = 0.0;
                    ctl.max = 100.0;
                    ctl.step = 1.0;
                    ctl.w = 130.0;
                }
                ControlKind::Image => {
                    ctl.label = "Bild".into();
                    ctl.w = 90.0;
                    ctl.h = 60.0;
                }
                ControlKind::File => {
                    ctl.label = "Datei wählen …".into();
                    ctl.w = 140.0;
                }
                ControlKind::Rich => {
                    ctl.w = 220.0;
                    ctl.h = 56.0;
                }
                ControlKind::Table => {
                    ctl.items = vec!["Spalte 1".to_string(), "Spalte 2".into(), "Spalte 3".into()];
                    ctl.value = "\t\t\n\t\t\n\t\t".into();
                    ctl.w = 270.0;
                    ctl.h = 74.0;
                }
                ControlKind::NavBar => ctl.w = 230.0,
                ControlKind::Text => ctl.w = 120.0,
            }
            ctl.init = if k == ControlKind::Table { String::new() } else { ctl.value.clone() };
            w.insert_inline(Inline::Control(ctl), now);
            // Assistent: Einträge, Vorgabe, Name
            if matches!(k, ControlKind::List | ControlKind::Combo | ControlKind::Group | ControlKind::Table) && !w.read_only() {
                if let Some(d) = dialogs::open(ControlWizard, w, sh) {
                    w.dlg = Some(d);
                }
            }
        }

        // ---- Objekte ----
        AnchorTo(a) => {
            if let Some(id) = w.sel_frame() {
                w.apply(now, |d| frames::set_anchor(d, id, a));
            }
        }
        WrapTo(x) => w.edit_frame(now, |f| {
            f.wrap = x;
            f.behind = false;
        }),
        WrapBehind => w.edit_frame(now, |f| {
            f.behind = !f.behind;
            if f.behind {
                f.wrap = Wrap::Through;
            }
        }),
        ZFront | ZForward | ZBackward | ZBack => {
            let op = match c {
                ZFront => ZOp::Front,
                ZForward => ZOp::Forward,
                ZBackward => ZOp::Backward,
                _ => ZOp::Back,
            };
            if let Some(id) = w.sel_frame() {
                w.apply(now, |d| frames::z_order(d, id, op));
            }
        }
        RotateLeft => w.edit_frame(now, |f| f.rot = (f.rot - 90.0).rem_euclid(360.0)),
        RotateRight => w.edit_frame(now, |f| f.rot = (f.rot + 90.0).rem_euclid(360.0)),
        FlipH | FlipV => w.edit_frame(now, |f| match &mut f.kind {
            FrameKind::Image(im) => {
                if c == FlipH {
                    im.flip_h = !im.flip_h;
                } else {
                    im.flip_v = !im.flip_v;
                }
            }
            _ => f.rot = if c == FlipH { (360.0 - f.rot).rem_euclid(360.0) } else { (180.0 - f.rot).rem_euclid(360.0) },
        }),
        ObjAlign(n) if n >= 3 || w.sel_frames().len() >= 2 => {
            if let Err(m) = w.align_objects(n.clamp(0, 5), now) {
                sh.toast(m);
            }
        }
        ObjDistribute(n) => {
            if let Err(m) = w.distribute_objects(n == 1, now) {
                sh.toast(m);
            }
        }
        ObjGroup => {
            let ids = w.sel_frames();
            match w.apply(now, |d| frames::group(d, &ids)) {
                Some(g) => {
                    w.frame_extra.clear();
                    w.group_open = 0;
                    sh.toast(&format!("{} Objekte gruppiert. Gruppe betreten: einzelne Objekte bearbeiten.", ids.len()));
                    let _ = g;
                }
                None => sh.toast("Zum Gruppieren mindestens zwei Objekte wählen (Umschalt+Klick)."),
            }
        }
        ObjUngroup => {
            let Some(id) = w.sel_frame() else { return true };
            let n = w.apply(now, |d| frames::ungroup(d, id));
            w.group_open = 0;
            sh.toast(&if n > 0 { format!("Gruppierung aufgehoben ({n} Objekte).") } else { "Das Objekt gehört zu keiner Gruppe.".to_string() });
        }
        ObjGroupEnter => {
            if let Some(g) = w.sel_frame().and_then(|id| w.d.frames.get(&id)).map(|f| f.group).filter(|g| *g != 0) {
                w.group_open = g;
                sh.toast("Gruppe betreten: Objekte lassen sich einzeln bewegen und ändern.");
            } else {
                sh.toast("Wähle ein Objekt einer Gruppe.");
            }
        }
        ObjGroupLeave => {
            w.group_open = 0;
        }
        ImageModeSet(m) => w.edit_frame(now, |f| {
            if let FrameKind::Image(im) = &mut f.kind {
                im.fx.mode = m;
            }
        }),
        ImageFilterToggle(x) => w.edit_frame(now, |f| {
            if let FrameKind::Image(im) = &mut f.kind {
                if let Some(i) = im.fx.filters.iter().position(|y| *y == x) {
                    im.fx.filters.remove(i);
                } else {
                    im.fx.filters.push(x);
                }
            }
        }),
        ImageFxReset => w.edit_frame(now, |f| {
            if let FrameKind::Image(im) = &mut f.kind {
                im.fx = Default::default();
            }
        }),
        ObjAlign(n) => {
            let al = [HAlign::Left, HAlign::Center, HAlign::Right][n.clamp(0, 2) as usize];
            let as_char = w.sel_frame().and_then(|id| w.d.frames.get(&id)).is_some_and(|f| f.anchor == Anchor::AsChar);
            if as_char {
                // Zeichen-Objekt: der Absatz richtet aus
                let cur = w.cur;
                let a = [Align::Left, Align::Center, Align::Right][n.clamp(0, 2) as usize];
                w.apply(now, |d| edit::set_para(d, cur, cur, &ParaProps { align: Some(a), ..Default::default() }));
            } else {
                w.edit_frame(now, |f| f.halign = al);
            }
        }
        OriginalSize => w.edit_frame(now, |f| {
            if let FrameKind::Image(im) = &mut f.kind {
                im.crop = [0.0; 4];
                f.w = im.nat_w.max(6.0);
                f.h = im.nat_h.max(6.0);
            }
        }),
        Crop => {
            w.crop = if w.crop.is_some() { None } else { w.sel_image() };
            return true;
        }
        EditObject => {
            let Some(id) = w.sel_frame() else { return true };
            match w.d.frames.get(&id).and_then(|f| f.story()).filter(|s| *s != 0) {
                Some(s) => {
                    let p = nav::story_start(&w.d, s);
                    w.set_cur(p, false);
                }
                None => return false,
            }
        }

        // ---- Tabelle: Rechnen, Zahlenformat, Zwischenablage, Formular ----
        CalcSel => {
            let text = if w.has_text_sel() { w.sel_text() } else { w.d.para(w.cur).map(|p| p.text()).unwrap_or_default() };
            match table::calc_text(&text) {
                Ok(r) => {
                    ctx.copy_text(r.clone());
                    sh.toast(&format!("Ergebnis: {r} (in der Zwischenablage)"));
                }
                Err(e) => sh.toast(&format!("Das lässt sich nicht berechnen: {e}")),
            }
            return true;
        }
        NumRecognize => {
            w.d.set.num_recognize = !w.d.set.num_recognize;
            w.touch(now);
            sh.toast(if w.d.set.num_recognize { "Zahlenerkennung ist an: getippte Zahlen und Daten werden erkannt." } else { "Zahlenerkennung ist aus." });
        }
        FormulaBar => {
            if w.formula_bar.is_some() {
                w.formula_bar = None;
                w.refocus = true;
            } else if let Some((s, b, r, cc, ..)) = w.table_ctx() {
                w.formula_bar = Some(super::FormulaBar { cell: (s, b, r, cc), text: String::new(), focus: true, shown: 0 });
            }
        }
        CellDir(n) => {
            let Some((s, b, r0, c0, r1, c1)) = w.table_ctx() else { return true };
            w.begin(Edit::Other, now);
            table::set_cell_props(&mut w.d, s, b, r0, c0, r1, c1, &|p| p.rot = n);
            w.changed(now);
        }
        PasteNested | PasteRowsAbove | PasteColsBefore | PasteNewTable => {
            let Some((_, f)) = w.clip.clone() else { return true };
            if table::clip_table(&f).is_none() {
                sh.toast("In der Zwischenablage liegt keine Tabelle.");
                return true;
            }
            let ctx_t = w.table_ctx();
            w.begin(Edit::Other, now);
            let ok;
            match c {
                PasteNested => match w.cell() {
                    Some(_) => {
                        let at = w.cur;
                        ok = table::paste_table_at(&mut w.d, at, &f).is_some();
                    }
                    None => ok = false,
                },
                PasteRowsAbove | PasteColsBefore => match ctx_t {
                    Some((s, b, r0, c0, ..)) => {
                        let cp = CellPos { story: s, b, r: r0, c: c0 };
                        ok = if c == PasteRowsAbove { table::paste_rows(&mut w.d, &cp, &f, true) } else { table::paste_cols(&mut w.d, &cp, &f, true) };
                    }
                    None => ok = false,
                },
                _ => {
                    ok = match ctx_t {
                        Some((s, b, r0, c0, ..)) => table::paste_table_after(&mut w.d, &CellPos { story: s, b, r: r0, c: c0 }, &f).is_some(),
                        None => table::paste_table_at(&mut w.d, w.cur, &f).is_some(),
                    };
                }
            }
            w.changed(now);
            if !ok {
                sh.toast("Die Tabelle ließ sich hier nicht einfügen.");
            }
        }
        FormDesign => {
            w.view.design = !w.view.design;
            sh.toast(if w.view.design { "Entwurfsmodus: Steuerelemente auswählen und bearbeiten (Doppelklick öffnet die Eigenschaften)." } else { "Ausfüllmodus: Steuerelemente lassen sich bedienen." });
            return true;
        }
        FormRecords => {
            w.form_inline = false;
            if w.form_rec.is_some() {
                w.form_rec = None;
            } else if w.d.merge.as_ref().is_some_and(|m| !m.rows.is_empty()) {
                w.form_rec = Some(0);
                super::canvas::forms::goto_record(w, 0, now);
            } else {
                sh.toast("Es gibt noch keine Datenquelle. Lege sie unter „Seriendruck ▸ Datenquelle“ an.");
            }
            return true;
        }
        FormReset => {
            let n = w.apply(now, owndraw_core::ownwrite::forms::reset_all);
            sh.toast(&if n == 0 { "Das Formular ist schon im Ausgangszustand.".to_string() } else { format!("Formular zurückgesetzt ({n} Felder)") });
        }

        // ---- Tabelle ----
        RowAbove | RowBelow | ColBefore | ColAfter | RowAppend | DelRows | DelCols | DelTable | RowOptimal | RowsDistribute | ColOptimal | ColsDistribute | ColMinimal | MergeCells | ProtectCells | UnprotectCells | RepeatHeader | RowSplit | CellVAlign(_) => {
            let Some((s, b, r0, c0, r1, c1)) = w.table_ctx() else { return true };
            let (nr, nc) = w.d.table(s, b).map(|t| (t.nrows(), t.ncols())).unwrap_or((1, 1));
            let avail = w.text_width();
            w.begin(Edit::Other, now);
            let d = &mut w.d;
            let mut place = None;
            match c {
                RowAbove => table::insert_rows(d, &CellPos { story: s, b, r: r0, c: c0 }, r1 - r0 + 1, false),
                RowBelow => table::insert_rows(d, &CellPos { story: s, b, r: r1, c: c0 }, r1 - r0 + 1, true),
                RowAppend => table::insert_rows(d, &CellPos { story: s, b, r: nr - 1, c: c0 }, 1, true),
                ColBefore => table::insert_cols(d, &CellPos { story: s, b, r: r0, c: c0 }, c1 - c0 + 1, false),
                ColAfter => table::insert_cols(d, &CellPos { story: s, b, r: r0, c: c1 }, c1 - c0 + 1, true),
                DelRows => place = Some(table::delete_rows(d, s, b, r0, r1)),
                DelCols => place = Some(table::delete_cols(d, s, b, c0, c1)),
                DelTable => place = Some(table::delete_table(d, s, b)),
                RowOptimal => (r0..=r1).for_each(|r| table::set_row_height(d, s, b, r, owndraw_core::ownwrite::RowHeight::Auto)),
                RowsDistribute => {
                    let (a, z) = if r0 == r1 { (0, nr - 1) } else { (r0, r1) };
                    table::distribute_rows(d, s, b, a, z)
                }
                ColOptimal => table::optimal_cols(d, s, b, avail),
                ColsDistribute => {
                    let (a, z) = if c0 == c1 { (0, nc - 1) } else { (c0, c1) };
                    table::distribute_cols(d, s, b, a, z)
                }
                MergeCells => {
                    if table::merge_cells(d, s, b, r0, c0, r1, c1) {
                        place = nav::cell_start(d, &nav::CellRef { story: s, b, r: r0, c: c0 });
                    }
                }
                ColMinimal => table::minimal_cols(d, s, b, c0, c1),
                ProtectCells => table::set_cell_props(d, s, b, r0, c0, r1, c1, &|p| p.protect = true),
                UnprotectCells => table::set_cell_props(d, s, b, r0, c0, r1, c1, &|p| p.protect = false),
                RepeatHeader => {
                    if let Some(t) = d.table_mut(s, b) {
                        t.p.header_rows = if t.p.header_rows > 0 { 0 } else { 1 };
                    }
                }
                RowSplit => {
                    if let Some(t) = d.table_mut(s, b) {
                        t.p.row_split = !t.p.row_split;
                    }
                }
                CellVAlign(n) => {
                    let v = valign(n);
                    table::set_cell_props(d, s, b, r0, c0, r1, c1, &|p| p.valign = v)
                }
                _ => {}
            }
            if let Some(p) = place {
                w.set_cur(p, false);
            }
            w.changed(now);
        }

        // ---- Überarbeiten ----
        TrackRecord => {
            w.d.set.track = !w.d.set.track;
            w.touch(now);
            sh.toast(if w.d.set.track { "Änderungen werden aufgezeichnet" } else { "Aufzeichnung beendet" });
            return true;
        }
        TrackAccept | TrackReject | TrackAcceptAll | TrackRejectAll => {
            let which = match c {
                TrackAcceptAll | TrackRejectAll => Some(Which::All),
                _ if w.has_text_sel() => {
                    let (a, b) = w.sel();
                    Some(Which::Range(a, b))
                }
                _ => track::change_at(&w.d, w.cur).map(|x| Which::Range(x.a, x.b)),
            };
            match which {
                Some(wh) => {
                    let n = w.apply(now, |d| if matches!(c, TrackAccept | TrackAcceptAll) { track::accept(d, wh) } else { track::reject(d, wh) });
                    if n == 0 {
                        sh.toast("Keine Änderung an dieser Stelle");
                    }
                }
                None => sh.toast("Keine Änderung an dieser Stelle"),
            }
        }
        CommentDone => {
            if let Some(id) = w.cur_comment() {
                let done = w.d.comments.iter().find(|x| x.id == id).is_some_and(|x| x.done);
                w.apply(now, |d| notes::set_done(d, id, !done));
            }
        }
        CommentDelete => {
            if let Some(id) = w.cur_comment() {
                w.apply(now, |d| notes::delete_comment(d, id));
            }
        }
        CommentDeleteAll => w.apply(now, notes::delete_all_comments),
        RemoveLink => {
            if let Some((a, b, _)) = edit::link_at(&w.d, w.cur) {
                w.apply(now, |d| edit::set_link(d, a, b, ""));
            }
        }

        // ---- Extras ----
        UpdateFields | UpdateIndexes | UpdateIndex | UpdateAll => {
            if c == UpdateAll {
                // verknüpfte Bereiche und Bilder neu aus ihren Dateien lesen
                let (_, errs) = files::update_all_links(w, sh);
                if let Some(e) = errs.first() {
                    sh.toast_for(&format!("Verknüpfung nicht aktualisiert: {e}"), 4.0);
                }
            }
            w.relayout();
            if c != UpdateFields {
                let lay = w.layout().clone();
                let cur = w.cur;
                w.prot_ok = true;
                let n = w.apply(now, |d| match c {
                    UpdateIndex => index::index_at(d, cur).map(|s| index::update_index(d, s, &lay) as usize).unwrap_or(0),
                    _ => index::update_all(d, &lay),
                });
                // zweiter Durchgang: Seitenzahlen können sich durch das Verzeichnis selbst verschieben
                if n > 0 {
                    let lay = w.layout().clone();
                    index::update_all(&mut w.d, &lay);
                    w.relayout();
                }
            }
            sh.toast("Aktualisiert");
            return true;
        }
        FrameChain => {
            if w.chain_from.take().is_none() {
                if let Some(id) = w.sel_frame() {
                    w.chain_from = Some(id);
                    sh.toast("Jetzt den leeren Textrahmen anklicken, in den der Text weiterfließen soll.");
                }
            }
        }
        FrameUnchain => {
            let Some(id) = w.sel_frame() else { return true };
            let a = if w.d.frames.get(&id).is_some_and(|f| f.next != 0) { Some(id) } else { frames::chain_prev(&w.d, id) };
            if let Some(a) = a {
                w.apply(now, |d| frames::unchain(d, a));
            }
        }
        FrameVertical => w.edit_frame(now, |f| f.vertical = !f.vertical),
        WrapContour => w.edit_frame(now, |f| f.contour = !f.contour),
        WrapOutside => w.edit_frame(now, |f| f.contour_outside = !f.contour_outside),
        ParaLtr => w.set_para(&ParaProps { dir: Some(TextDir::Ltr), ..ParaProps::default() }, now),
        ParaRtl => w.set_para(&ParaProps { dir: Some(TextDir::Rtl), ..ParaProps::default() }, now),
        ParaTtb => w.set_para(&ParaProps { dir: Some(TextDir::Ttb), ..ParaProps::default() }, now),
        _ => return false,
    }
    let _ = (ctx, Break::None);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigene_autokorrektur_ersetzt_an_der_wortgrenze() {
        let mut w = Writer::open(super::super::demo::sample(false), None);
        w.ac_user = Some(vec![("mfg".to_string(), "Mit freundlichen Grüßen".to_string())]);
        for ch in "mfg ".chars() {
            w.type_text(&ch.to_string(), 0.0);
        }
        assert!(w.text_before(48).ends_with("Mit freundlichen Grüßen "), "{}", w.text_before(48));
        // mitten im Wort bleibt das Kürzel stehen
        for ch in "xmfg ".chars() {
            w.type_text(&ch.to_string(), 0.0);
        }
        assert!(w.text_before(48).ends_with("xmfg "));
    }

    #[test]
    fn alle_kuerzel_lesbar_und_eindeutig() {
        let mut seen = std::collections::HashMap::new();
        for i in CMDS {
            if i.keys.is_empty() {
                continue;
            }
            let k = parse_keys(i.keys).unwrap_or_else(|| panic!("Kürzel „{}“ von „{}“ nicht lesbar", i.keys, i.name));
            if let Some(o) = seen.insert((k.modifiers, k.logical_key), i.name) {
                panic!("Kürzel „{}“ doppelt: „{}“ und „{}“", i.keys, o, i.name);
            }
        }
    }

    /// Jeder Befehl läuft in vier Lagen (Text, Auswahl, Tabelle, Objekt) ohne Absturz; ausgegeben wird, welche Befehle
    /// in keiner Lage etwas tun (weder direkt noch mit Dialog).
    #[test]
    fn alle_befehle_laufen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let ctx = egui::Context::default();
        let mut tot = Vec::new();
        for i in CMDS {
            let mut any = false;
            for lage in ["", "wsel", "wtable", "wframe"] {
                let mut w = Writer::open(super::super::demo::sample(true), None);
                w.demo(&[lage]);
                let c = i.cmd;
                w.layout();
                if matches!(c, Cmd::Close | Cmd::Print | Cmd::Share | Cmd::LiveShare) {
                    any = true;
                    continue;
                }
                let sh = &mut app.sh;
                if super::super::extra::run(&mut w, c, sh, &ctx) || view(&mut w, c, sh, &ctx) || files::run(&mut w, c, sh, &ctx) || direct(&mut w, c, sh, &ctx) {
                    any = true;
                } else if let Some(mut d) = dialogs::open(c, &mut w, sh) {
                    any = true;
                    let mut o = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() }, |ui| {
                        d.show(ui.ctx(), &mut w, sh);
                    });
                    o.textures_delta.clear();
                }
                let mut d2 = w.d.clone();
                d2.repair();
                assert!(d2.to_json() == w.d.to_json(), "Befehl „{}“ ({lage}) hinterlässt ein beschädigtes Dokument", i.name);
                w.layout();
            }
            if !any {
                tot.push(i.name);
            }
        }
        println!("OHNE WIRKUNG ({}): {}", tot.len(), tot.join(", "));
        assert!(tot.len() <= 12 + 14, "zu viele Befehle ohne Wirkung: {}", tot.join(", "));
    }
}
