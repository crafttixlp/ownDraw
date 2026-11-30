//! Symbolleisten (Standard, Formatierungen, Tabelle, Bild/Rahmen, Zeichnung, Änderungen, Formular) und Suchleiste.
//!
//! Die Leisten sind Tabellen aus [`It`]-Einträgen (Befehle aus `cmd.rs`, Aufklappmenüs, Sonderelemente) und lassen
//! sich dadurch leicht ändern. Gesperrte Befehle (`exec::locked`) fehlen, Zustand und „ausgegraut“ kommen aus
//! `exec::checked`/`exec::enabled`. Am Handy gibt es statt Standard und Formatierungen eine Leiste unten.

use super::cmd::{self, Cmd, Icon, Info};
use super::{exec, icons, narrow, widgets, Bar, Edit, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal};
use egui::{pos2, vec2, Align2, Color32, FontId, Margin, Painter, Rect, Response, Sense, Shape, Stroke, TextEdit, Ui};
use owndraw_core::ownwrite::table::{self, BorderSet, TableOpts};
use owndraw_core::ownwrite::{find, Border, BorderStyle, CharProps, LineKind, ShapeKind};

/// Höhe einer Leiste.
const BAR_H: f32 = 38.0;
/// Höhe und Breite eines Knopfes.
const BTN: f32 = 28.0;
/// Breite des Pfeils neben einem Knopf.
const ARW: f32 = 14.0;
/// Breite der Menüs.
const MENU_W: f32 = 240.0;

// ------------------------------------------------------------------------------------------------ Tabellen

/// Eintrag einer Leiste.
#[derive(Clone, Copy)]
pub enum It {
    /// Feine senkrechte Trennlinie.
    Sep,
    /// Befehlsknopf (Icon aus `cmd.rs`, ohne Icon ein Textknopf).
    C(Cmd),
    /// Befehlsknopf mit anderem Icon.
    I(Cmd, Icon),
    /// Form als gemalter Knopf (`Cmd::Shape`).
    Shape(ShapeKind),
    /// Aufklappmenü aus Befehlen.
    M(&'static Menu),
    /// Sonderelement.
    X(X),
}

/// Sonderelemente mit eigener Darstellung.
#[derive(Clone, Copy)]
pub enum X {
    /// Absatzvorlage (Aufklappliste) mit Breite.
    PStyle(f32),
    Font,
    Size,
    /// Farbknopf: 0 Schrift, 1 Hervorhebung, 2 Absatzhintergrund, 3 Zellhintergrund.
    Color(usize),
    /// Raster zum Einfügen einer Tabelle.
    TableGrid,
    /// Raster aller Formen.
    Shapes,
    /// Unterstreichen mit Arten.
    Underline,
    /// Umrandung der Zellen.
    Borders,
    /// Eigenschaften von Bild oder Rahmen.
    ObjProps,
    /// Art wählen und zum vorherigen/nächsten Element springen.
    Nav,
    /// Rückgängig (false) bzw. Wiederherstellen (true) mit Liste der Schritte.
    History(bool),
}

/// Zeile eines Aufklappmenüs.
#[derive(Clone, Copy)]
pub enum R {
    C(Cmd),
    Sep,
}

/// Aufklappmenü aus Befehlen. Mit `main` ist es ein geteilter Knopf (Klick = Befehl, Pfeil = Menü), sonst öffnet der ganze Knopf das Menü.
pub struct Menu {
    /// Eindeutige Kennung (Popup-Id).
    id: &'static str,
    icon: Icon,
    /// Beschriftung, wenn kein Icon da ist.
    label: &'static str,
    tip: &'static str,
    main: Option<Cmd>,
    rows: &'static [R],
}

const NEW: Menu = Menu { id: "w-pop-new", icon: Icon::DocNew, label: "", tip: "Neu", main: Some(Cmd::NewDoc), rows: &[R::C(Cmd::NewDoc), R::C(Cmd::NewFromTemplate)] };
const PASTE: Menu = Menu { id: "w-pop-paste", icon: Icon::Paste, label: "", tip: "Einfügen", main: Some(Cmd::Paste), rows: &[R::C(Cmd::Paste), R::C(Cmd::PastePlain), R::C(Cmd::PasteSpecial)] };
const FIELDS: Menu = Menu {
    id: "w-pop-fields",
    icon: Icon::Field,
    label: "",
    tip: "Feld einfügen",
    main: None,
    rows: &[R::C(Cmd::FieldPage), R::C(Cmd::FieldPages), R::C(Cmd::FieldDate), R::C(Cmd::FieldTime), R::C(Cmd::FieldTitle), R::C(Cmd::FieldAuthor), R::Sep, R::C(Cmd::Fields)],
};
const BULLETS: Menu = Menu { id: "w-pop-bullets", icon: Icon::Bullets, label: "", tip: "Aufzählung", main: Some(Cmd::Bullets), rows: &[R::C(Cmd::ListStyle("Aufzählung •")), R::C(Cmd::ListStyle("Aufzählung –")), R::Sep, R::C(Cmd::NoList)] };
const NUMBERS: Menu = Menu {
    id: "w-pop-numbers",
    icon: Icon::Numbers,
    label: "",
    tip: "Nummerierung",
    main: Some(Cmd::Numbers),
    rows: &[
        R::C(Cmd::ListStyle("Nummerierung 123")),
        R::C(Cmd::ListStyle("Nummerierung ABC")),
        R::C(Cmd::ListStyle("Nummerierung abc")),
        R::C(Cmd::ListStyle("Nummerierung IVX")),
        R::C(Cmd::ListStyle("Nummerierung ivx")),
        R::Sep,
        R::C(Cmd::NoList),
    ],
};
const SPACING: Menu = Menu {
    id: "w-pop-spacing",
    icon: Icon::ParaSpaceUp,
    label: "",
    tip: "Zeilen- und Absatzabstand",
    main: None,
    rows: &[R::C(Cmd::LineSpacing(100)), R::C(Cmd::LineSpacing(115)), R::C(Cmd::LineSpacing(150)), R::C(Cmd::LineSpacing(200)), R::Sep, R::C(Cmd::ParaSpaceUp), R::C(Cmd::ParaSpaceDown), R::Sep, R::C(Cmd::ParaDialog)],
};
const ALIGN: Menu = Menu { id: "w-pop-align", icon: Icon::AlignLeft, label: "", tip: "Ausrichtung", main: None, rows: &[R::C(Cmd::AlignLeft), R::C(Cmd::AlignCenter), R::C(Cmd::AlignRight), R::C(Cmd::AlignJustify)] };
const SELECT: Menu = Menu { id: "w-pop-select", icon: Icon::None, label: "Auswählen", tip: "Zelle, Zeile, Spalte oder Tabelle auswählen", main: None, rows: &[R::C(Cmd::SelCell), R::C(Cmd::SelRow), R::C(Cmd::SelCol), R::C(Cmd::SelTable)] };
const SIZING: Menu = Menu {
    id: "w-pop-sizing",
    icon: Icon::None,
    label: "Größe",
    tip: "Spalten- und Zeilengröße",
    main: None,
    rows: &[R::C(Cmd::ColOptimal), R::C(Cmd::RowOptimal), R::Sep, R::C(Cmd::ColsDistribute), R::C(Cmd::RowsDistribute)],
};
const ANCHOR: Menu = Menu {
    id: "w-pop-anchor",
    icon: Icon::None,
    label: "Verankerung",
    tip: "Verankerung des Objekts",
    main: None,
    rows: &[R::C(Cmd::AnchorTo(owndraw_core::ownwrite::Anchor::Page)), R::C(Cmd::AnchorTo(owndraw_core::ownwrite::Anchor::Para)), R::C(Cmd::AnchorTo(owndraw_core::ownwrite::Anchor::Char)), R::C(Cmd::AnchorTo(owndraw_core::ownwrite::Anchor::AsChar)), R::C(Cmd::AnchorTo(owndraw_core::ownwrite::Anchor::Frame))],
};
const IMGFX: Menu = Menu {
    id: "w-pop-imgfx",
    icon: Icon::None,
    label: "Bildmodus",
    tip: "Bildmodus: Standard, Graustufen, Schwarzweiß, Wasserzeichen",
    main: None,
    rows: &[
        R::C(Cmd::ImageModeSet(owndraw_core::ownwrite::ImageMode::Standard)),
        R::C(Cmd::ImageModeSet(owndraw_core::ownwrite::ImageMode::Gray)),
        R::C(Cmd::ImageModeSet(owndraw_core::ownwrite::ImageMode::BlackWhite)),
        R::C(Cmd::ImageModeSet(owndraw_core::ownwrite::ImageMode::Watermark)),
    ],
};
const IMGFILTER: Menu = Menu {
    id: "w-pop-imgfilter",
    icon: Icon::None,
    label: "Filter",
    tip: "Bildfilter",
    main: None,
    rows: &[
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Invert)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Blur)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Sharpen)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Denoise)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Mosaic)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Relief)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::PopArt)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Aging)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Woodcut)),
        R::C(Cmd::ImageFilterToggle(owndraw_core::ownwrite::ImageFilter::Poster)),
        R::Sep,
        R::C(Cmd::ImageFxReset),
    ],
};
const WRAP: Menu = Menu {
    id: "w-pop-wrap",
    icon: Icon::WrapParallel,
    label: "",
    tip: "Textumlauf",
    main: None,
    rows: &[
        R::C(Cmd::WrapTo(owndraw_core::ownwrite::Wrap::None)),
        R::C(Cmd::WrapTo(owndraw_core::ownwrite::Wrap::Parallel)),
        R::C(Cmd::WrapTo(owndraw_core::ownwrite::Wrap::Optimal)),
        R::C(Cmd::WrapTo(owndraw_core::ownwrite::Wrap::Through)),
        R::C(Cmd::WrapBehind),
    ],
};

/// Alle Formen (Raster und Zeichnungsleiste).
const SHAPES: [ShapeKind; 20] = [
    ShapeKind::Line,
    ShapeKind::Arrow,
    ShapeKind::DoubleArrow,
    ShapeKind::Rect,
    ShapeKind::Round,
    ShapeKind::Ellipse,
    ShapeKind::Triangle,
    ShapeKind::Diamond,
    ShapeKind::Pentagon,
    ShapeKind::Hexagon,
    ShapeKind::Star,
    ShapeKind::Heart,
    ShapeKind::Cloud,
    ShapeKind::Plus,
    ShapeKind::ArrowLeft,
    ShapeKind::ArrowUp,
    ShapeKind::ArrowDown,
    ShapeKind::Callout,
    ShapeKind::Bracket,
    ShapeKind::Brace,
];

use It::{Sep, C, I, M, X as Xi};

const STANDARD: &[It] = &[
    M(&NEW),
    C(Cmd::Open),
    C(Cmd::Save),
    Sep,
    C(Cmd::Export),
    C(Cmd::ExportPdf),
    C(Cmd::Print),
    C(Cmd::PrintPreview),
    Sep,
    C(Cmd::Cut),
    C(Cmd::Copy),
    M(&PASTE),
    C(Cmd::CloneFormat),
    C(Cmd::ClearFormat),
    Sep,
    Xi(X::History(false)),
    Xi(X::History(true)),
    Sep,
    C(Cmd::Find),
    C(Cmd::Spelling),
    C(Cmd::Marks),
    Sep,
    Xi(X::TableGrid),
    C(Cmd::Image),
    C(Cmd::Chart),
    C(Cmd::TextBox),
    Xi(X::Shapes),
    Sep,
    C(Cmd::PageBreak),
    M(&FIELDS),
    C(Cmd::Special),
    C(Cmd::Link),
    C(Cmd::Footnote),
    C(Cmd::Endnote),
    C(Cmd::Bookmark),
    C(Cmd::CrossRef),
    C(Cmd::Comment),
    Sep,
    C(Cmd::Header),
    C(Cmd::Footer),
    Sep,
    C(Cmd::TrackRecord),
    Sep,
    C(Cmd::Sidebar),
];

const FORMAT: &[It] = &[
    Xi(X::PStyle(170.0)),
    C(Cmd::UpdateStyle),
    C(Cmd::NewStyle),
    Sep,
    Xi(X::Font),
    Xi(X::Size),
    Sep,
    C(Cmd::FontUp),
    C(Cmd::FontDown),
    Sep,
    C(Cmd::Bold),
    C(Cmd::Italic),
    Xi(X::Underline),
    C(Cmd::Strike),
    C(Cmd::Sup),
    C(Cmd::Sub),
    C(Cmd::Shadow),
    Sep,
    C(Cmd::ClearFormat),
    Sep,
    Xi(X::Color(0)),
    Xi(X::Color(1)),
    Sep,
    C(Cmd::AlignLeft),
    C(Cmd::AlignCenter),
    C(Cmd::AlignRight),
    C(Cmd::AlignJustify),
    Sep,
    M(&BULLETS),
    M(&NUMBERS),
    C(Cmd::ListDemote),
    C(Cmd::ListPromote),
    Sep,
    C(Cmd::Outdent),
    C(Cmd::Indent),
    Sep,
    M(&SPACING),
    Xi(X::Color(2)),
];

const TABLE: &[It] = &[
    C(Cmd::RowAbove),
    C(Cmd::RowBelow),
    C(Cmd::ColBefore),
    C(Cmd::ColAfter),
    Sep,
    C(Cmd::DelRows),
    C(Cmd::DelCols),
    C(Cmd::DelTable),
    Sep,
    M(&SELECT),
    Sep,
    C(Cmd::MergeCells),
    C(Cmd::SplitCells),
    Sep,
    C(Cmd::CellVAlign(0)),
    C(Cmd::CellVAlign(1)),
    C(Cmd::CellVAlign(2)),
    Sep,
    Xi(X::Color(3)),
    Xi(X::Borders),
    Sep,
    C(Cmd::AutoFormat),
    C(Cmd::Sort),
    C(Cmd::TableFormula),
    Sep,
    M(&SIZING),
    Sep,
    I(Cmd::TableCaption, Icon::Caption),
    C(Cmd::TableProps),
];

const FRAME: &[It] = &[
    M(&ANCHOR),
    M(&WRAP),
    Sep,
    I(Cmd::ObjAlign(0), Icon::AlignLeft),
    I(Cmd::ObjAlign(1), Icon::AlignCenter),
    I(Cmd::ObjAlign(2), Icon::AlignRight),
    I(Cmd::ObjAlign(3), Icon::VTop),
    I(Cmd::ObjAlign(4), Icon::VCenter),
    I(Cmd::ObjAlign(5), Icon::VBottom),
    Sep,
    C(Cmd::ObjDistribute(0)),
    C(Cmd::ObjDistribute(1)),
    C(Cmd::ObjGroup),
    C(Cmd::ObjUngroup),
    Sep,
    C(Cmd::ZFront),
    C(Cmd::ZForward),
    C(Cmd::ZBackward),
    C(Cmd::ZBack),
    Sep,
    C(Cmd::RotateLeft),
    C(Cmd::RotateRight),
    C(Cmd::FlipH),
    C(Cmd::FlipV),
    Sep,
    C(Cmd::Crop),
    C(Cmd::OriginalSize),
    C(Cmd::ReplaceImage),
    C(Cmd::ImageCompress),
    M(&IMGFX),
    M(&IMGFILTER),
    Sep,
    C(Cmd::Caption),
    Xi(X::ObjProps),
];

const DRAW: &[It] = &[
    It::Shape(ShapeKind::Line),
    It::Shape(ShapeKind::Arrow),
    It::Shape(ShapeKind::DoubleArrow),
    It::Shape(ShapeKind::Rect),
    It::Shape(ShapeKind::Round),
    It::Shape(ShapeKind::Ellipse),
    It::Shape(ShapeKind::Triangle),
    It::Shape(ShapeKind::Diamond),
    It::Shape(ShapeKind::Pentagon),
    It::Shape(ShapeKind::Hexagon),
    It::Shape(ShapeKind::Star),
    It::Shape(ShapeKind::Heart),
    It::Shape(ShapeKind::Cloud),
    It::Shape(ShapeKind::Plus),
    It::Shape(ShapeKind::ArrowLeft),
    It::Shape(ShapeKind::ArrowUp),
    It::Shape(ShapeKind::ArrowDown),
    It::Shape(ShapeKind::Callout),
    It::Shape(ShapeKind::Bracket),
    It::Shape(ShapeKind::Brace),
    Sep,
    C(Cmd::TextBox),
    C(Cmd::Fontwork),
    C(Cmd::Drawing),
    I(Cmd::FrameDraw, Icon::Frame),
];

const TRACK: &[It] = &[
    C(Cmd::TrackRecord),
    C(Cmd::TrackShow),
    Sep,
    C(Cmd::TrackPrev),
    C(Cmd::TrackNext),
    Sep,
    C(Cmd::TrackAccept),
    C(Cmd::TrackReject),
    C(Cmd::TrackAcceptAll),
    C(Cmd::TrackRejectAll),
    Sep,
    C(Cmd::TrackManage),
    C(Cmd::Comment),
    C(Cmd::Compare),
];

const FORM: &[It] = &[
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Text)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Check)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Radio)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::List)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Combo)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Button)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Label)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Date)),
    C(Cmd::Control(owndraw_core::ownwrite::ControlKind::Number)),
    Sep,
    C(Cmd::FieldInput),
    C(Cmd::FieldPlaceholder),
    Sep,
    I(Cmd::ControlProps, Icon::Props),
];

const FONTWORK: &[It] = &[
    C(Cmd::Fontwork),
    Sep,
    Xi(X::ObjProps),
    C(Cmd::EditObject),
    Sep,
    C(Cmd::ZFront),
    C(Cmd::ZBack),
    C(Cmd::RotateLeft),
    C(Cmd::RotateRight),
    C(Cmd::FlipH),
    C(Cmd::FlipV),
    Sep,
    M(&ANCHOR),
    M(&WRAP),
];

const FORMDESIGN: &[It] = &[
    C(Cmd::FormDesign),
    C(Cmd::FormNavigator),
    C(Cmd::FormTabOrder),
    Sep,
    I(Cmd::ControlProps, Icon::Props),
    C(Cmd::FormProps),
    C(Cmd::FormReset),
];

const REDACT: &[It] = &[C(Cmd::Redact), C(Cmd::RedactAuto), Sep, C(Cmd::TrackShow), C(Cmd::Find)];

const MEDIA: &[It] = &[C(Cmd::MediaAudio), C(Cmd::MediaVideo), Sep, C(Cmd::MediaPlay), C(Cmd::MediaPause), C(Cmd::MediaStop), C(Cmd::MediaLoop), Sep, C(Cmd::MediaProps)];

const NAV: &[It] = &[Xi(X::Nav)];

const INSERT: &[It] = &[
    C(Cmd::Image),
    C(Cmd::Chart),
    C(Cmd::Formula),
    Xi(X::TableGrid),
    C(Cmd::TextBox),
    Xi(X::Shapes),
    Sep,
    C(Cmd::Link),
    C(Cmd::Bookmark),
    C(Cmd::CrossRef),
    C(Cmd::Footnote),
    C(Cmd::Endnote),
    C(Cmd::Caption),
    Sep,
    C(Cmd::PageBreak),
    C(Cmd::Special),
    M(&FIELDS),
    C(Cmd::Header),
    C(Cmd::Footer),
    C(Cmd::Comment),
];

const MERGE: &[It] = &[
    C(Cmd::MergeData),
    C(Cmd::MergeField),
    C(Cmd::MergePreview),
    C(Cmd::MergeRun),
    Sep,
    C(Cmd::Envelope),
    C(Cmd::Labels),
    C(Cmd::BusinessCards),
];

const TEXTOBJ: &[It] = &[
    C(Cmd::TextBox),
    I(Cmd::FrameDraw, Icon::Frame),
    C(Cmd::Fontwork),
    Sep,
    C(Cmd::Caption),
    M(&ANCHOR),
    M(&WRAP),
    Sep,
    C(Cmd::ZFront),
    C(Cmd::ZBack),
    Sep,
    Xi(X::ObjProps),
];

const LISTS: &[It] = &[
    M(&BULLETS),
    M(&NUMBERS),
    Sep,
    C(Cmd::ListDemote),
    C(Cmd::ListPromote),
    C(Cmd::MoveUp),
    C(Cmd::MoveDown),
    Sep,
    C(Cmd::ListRestart),
    C(Cmd::ListNoNumber),
    C(Cmd::NoList),
    Sep,
    C(Cmd::BulletsDialog),
    C(Cmd::OutlineNumbering),
];

const ALIGN_OBJ: &[It] = &[
    I(Cmd::ObjAlign(0), Icon::AlignLeft),
    I(Cmd::ObjAlign(1), Icon::AlignCenter),
    I(Cmd::ObjAlign(2), Icon::AlignRight),
    Sep,
    C(Cmd::ObjAlign(3)),
    C(Cmd::ObjAlign(4)),
    C(Cmd::ObjAlign(5)),
    Sep,
    C(Cmd::ZFront),
    C(Cmd::ZForward),
    C(Cmd::ZBackward),
    C(Cmd::ZBack),
];

/// Kompakte Oberfläche: das Wichtigste in einer Zeile.
const COMPACT: &[It] = &[
    M(&NEW),
    C(Cmd::Open),
    C(Cmd::Save),
    Sep,
    C(Cmd::Undo),
    C(Cmd::Redo),
    Sep,
    Xi(X::PStyle(130.0)),
    C(Cmd::Bold),
    C(Cmd::Italic),
    Xi(X::Underline),
    Xi(X::Color(0)),
    Sep,
    C(Cmd::AlignLeft),
    C(Cmd::AlignCenter),
    C(Cmd::AlignRight),
    C(Cmd::AlignJustify),
    M(&BULLETS),
    M(&NUMBERS),
    Sep,
    Xi(X::TableGrid),
    C(Cmd::Image),
    C(Cmd::Link),
    Sep,
    C(Cmd::Find),
    C(Cmd::Spelling),
    C(Cmd::Sidebar),
];

/// Registerleiste: Reiter mit Gruppen.
const RIBBON: &[(&str, &[(&str, &[It])])] = &[
    ("Start", &[
        ("Zwischenablage", &[M(&PASTE), C(Cmd::Cut), C(Cmd::Copy), C(Cmd::CloneFormat)]),
        ("Schrift", &[Xi(X::Font), Xi(X::Size), C(Cmd::Bold), C(Cmd::Italic), Xi(X::Underline), C(Cmd::Strike), C(Cmd::Sup), C(Cmd::Sub), C(Cmd::Shadow), Xi(X::Color(0)), Xi(X::Color(1))]),
        ("Absatz", &[C(Cmd::AlignLeft), C(Cmd::AlignCenter), C(Cmd::AlignRight), C(Cmd::AlignJustify), M(&BULLETS), M(&NUMBERS), C(Cmd::Outdent), C(Cmd::Indent), M(&SPACING), Xi(X::Color(2))]),
        ("Vorlagen", &[Xi(X::PStyle(150.0)), C(Cmd::UpdateStyle), C(Cmd::NewStyle), C(Cmd::ClearFormat)]),
        ("Suchen", &[C(Cmd::Find), C(Cmd::Replace)]),
    ]),
    ("Einfügen", &[
        ("Objekte", &[Xi(X::TableGrid), C(Cmd::Image), C(Cmd::Chart), C(Cmd::Formula), C(Cmd::TextBox), Xi(X::Shapes)]),
        ("Verweise", &[C(Cmd::Link), C(Cmd::Bookmark), C(Cmd::CrossRef), C(Cmd::Footnote), C(Cmd::Endnote)]),
        ("Text", &[C(Cmd::Special), M(&FIELDS), C(Cmd::PageBreak), C(Cmd::Header), C(Cmd::Footer), C(Cmd::Comment)]),
    ]),
    ("Seite", &[
        ("Seite", &[C(Cmd::PageDialog), C(Cmd::Columns), C(Cmd::Watermark), C(Cmd::TitlePage)]),
        ("Umbrüche", &[C(Cmd::PageBreak), C(Cmd::ColumnBreak), C(Cmd::BreakDialog)]),
        ("Kopf- und Fußzeile", &[C(Cmd::Header), C(Cmd::Footer), C(Cmd::FieldPage)]),
    ]),
    ("Verweise", &[
        ("Verzeichnisse", &[C(Cmd::Index), C(Cmd::IndexMark), C(Cmd::UpdateIndexes)]),
        ("Noten", &[C(Cmd::Footnote), C(Cmd::Endnote), C(Cmd::NoteSettings)]),
        ("Beschriften", &[C(Cmd::Caption), C(Cmd::CrossRef), C(Cmd::Bookmark), C(Cmd::Cite)]),
    ]),
    ("Überprüfen", &[
        ("Prüfen", &[C(Cmd::Spelling), C(Cmd::AutoSpell), C(Cmd::WordCount), C(Cmd::AccessCheck)]),
        ("Änderungen", &[C(Cmd::TrackRecord), C(Cmd::TrackShow), C(Cmd::TrackPrev), C(Cmd::TrackNext), C(Cmd::TrackAccept), C(Cmd::TrackReject)]),
        ("Kommentare", &[C(Cmd::Comment), C(Cmd::Compare), C(Cmd::Protect)]),
    ]),
    ("Ansicht", &[
        ("Ansicht", &[C(Cmd::ViewNormal), C(Cmd::ViewWeb), C(Cmd::Marks), C(Cmd::FullScreen)]),
        ("Maßstab", &[C(Cmd::ZoomIn), C(Cmd::ZoomOut), C(Cmd::ZoomPage), C(Cmd::ZoomWidth)]),
        ("Fenster", &[C(Cmd::Sidebar), C(Cmd::DeckStyles), C(Cmd::DeckNavigator), C(Cmd::Rulers)]),
    ]),
];

/// Handy: Standard und Formatierungen in einer Leiste unten.
const MOBILE: &[It] = &[
    C(Cmd::Undo),
    Sep,
    C(Cmd::Bold),
    C(Cmd::Italic),
    C(Cmd::Underline),
    Xi(X::Color(0)),
    Xi(X::Color(1)),
    Sep,
    Xi(X::PStyle(130.0)),
    M(&ALIGN),
    C(Cmd::Bullets),
    C(Cmd::Numbers),
    C(Cmd::Outdent),
    C(Cmd::Indent),
    Sep,
    C(Cmd::Image),
    Xi(X::TableGrid),
    Sep,
    C(Cmd::Palette),
];

/// Farbknöpfe: Befehl, Icon, Hinweis, „keine Farbe“-Text.
const COLORS: [(Cmd, Icon, &str, &str); 4] = [
    (Cmd::FontColor, Icon::FontColor, "Schriftfarbe", "Automatisch"),
    (Cmd::Highlight, Icon::HighlightColor, "Hervorheben", "Keine Füllung"),
    (Cmd::ParaBg, Icon::ParaBgColor, "Absatzhintergrund", "Keine Füllung"),
    (Cmd::CellBg, Icon::CellBgColor, "Zellhintergrund", "Keine Füllung"),
];

/// Arten der Unterstreichung.
const UNDERLINES: [(LineKind, &str); 7] = [
    (LineKind::None, "Keine"),
    (LineKind::Single, "Einfach"),
    (LineKind::Double, "Doppelt"),
    (LineKind::Bold, "Fett"),
    (LineKind::Dotted, "Punktiert"),
    (LineKind::Dash, "Gestrichelt"),
    (LineKind::Wave, "Welle"),
];

/// Umrandungen der Zellen.
const BORDERS: [(BorderSet, &str); 10] = [
    (BorderSet::None, "Keine Linien"),
    (BorderSet::Box, "Kasten (nur außen)"),
    (BorderSet::All, "Alle Linien"),
    (BorderSet::Inner, "Nur innen"),
    (BorderSet::InnerH, "Innen waagerecht"),
    (BorderSet::InnerV, "Innen senkrecht"),
    (BorderSet::Top, "Oben"),
    (BorderSet::Bottom, "Unten"),
    (BorderSet::Left, "Links"),
    (BorderSet::Right, "Rechts"),
];

// ------------------------------------------------------------------------------------------------ Leisten

/// Alle sichtbaren Symbolleisten als Leisten oben (am Handy Standard und Formatierungen als eine Leiste unten).
/// Die Benutzeroberfläche (Optionen) wählt: 0 Standard, 1 Registerleiste, 2 Kompakt, 3 nur Seitenleiste.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    if w.view.preview {
        return;
    }
    let phone = narrow(ui.ctx());
    let mode = if phone { 0 } else { w.opts.ui_mode };
    let (std, fmt) = (w.view.bar(Bar::Standard), w.view.bar(Bar::Format));
    if phone {
        if std || fmt {
            panel(w, ui, sh, "w-bar-mobile", MOBILE, true);
        }
    } else {
        match mode {
            0 => {
                if std {
                    place(w, ui, sh, "w-bar-std", "Standard", Some(Bar::Standard), STANDARD);
                }
                if fmt {
                    place(w, ui, sh, "w-bar-fmt", "Formatierungen", Some(Bar::Format), FORMAT);
                }
            }
            1 => ribbon(w, ui, sh),
            2 => {
                if std || fmt {
                    panel(w, ui, sh, "w-bar-compact", COMPACT, false);
                }
            }
            _ => {}
        }
    }
    if mode == 3 {
        return;
    }
    if w.view.bar(Bar::Table) && w.table_ctx().is_some() {
        place(w, ui, sh, "w-bar-tbl", "Tabelle", Some(Bar::Table), TABLE);
    }
    if w.view.bar(Bar::Frame) && w.sel_frame().is_some() {
        place(w, ui, sh, "w-bar-frm", "Bild und Rahmen", Some(Bar::Frame), FRAME);
    }
    for (b, id, name, items) in [
        (Bar::Draw, "w-bar-drw", "Zeichnung", DRAW),
        (Bar::Track, "w-bar-trk", "Änderungen", TRACK),
        (Bar::Form, "w-bar-frf", "Formular", FORM),
        (Bar::Nav, "w-bar-nav", "Navigation", NAV),
        (Bar::Insert, "w-bar-ins", "Einfügen", INSERT),
        (Bar::Merge, "w-bar-mrg", "Serienbrief", MERGE),
        (Bar::TextObj, "w-bar-txo", "Textobjekt", TEXTOBJ),
        (Bar::Lists, "w-bar-lst", "Aufzählungen", LISTS),
        (Bar::Align, "w-bar-aln", "Objekte ausrichten", ALIGN_OBJ),
        (Bar::Fontwork, "w-bar-fwk", "Schriftgrafik", FONTWORK),
        (Bar::FormDesign, "w-bar-fdn", "Formularentwurf", FORMDESIGN),
        (Bar::Redact, "w-bar-red", "Schwärzen", REDACT),
        (Bar::Media, "w-bar-med", "Medienwiedergabe", MEDIA),
    ] {
        if w.view.bar(b) {
            place(w, ui, sh, id, name, Some(b), items);
        }
    }
    // Eigene Leisten
    let own: Vec<super::custom::BarCfg> = w.opts.custom.own().filter(|b| b.on).cloned().collect();
    for cfg in own {
        let items = own_items(&cfg);
        place(w, ui, sh, &cfg.id, &cfg.name, None, &items);
    }
}

/// Setzt eine Leiste dorthin, wo sie angedockt ist (oben, unten, links, rechts, schwebend). Am Handy immer oben.
fn place(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str, name: &str, bar: Option<Bar>, items: &[It]) {
    let dock = if narrow(ui.ctx()) { super::custom::Dock::Top } else { w.opts.custom.dock_of(id) };
    match dock {
        super::custom::Dock::Top => panel(w, ui, sh, id, items, false),
        super::custom::Dock::Bottom => panel(w, ui, sh, id, items, true),
        super::custom::Dock::Left | super::custom::Dock::Right => side_panel(w, ui, sh, id, items, dock == super::custom::Dock::Left),
        super::custom::Dock::Float => float_win(w, ui, sh, id, name, bar, items),
    }
}

/// Senkrechte Leiste am linken oder rechten Rand.
fn side_panel(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str, items: &[It], left: bool) {
    let fr = egui::Frame::new().fill(c(pal().card)).inner_margin(Margin::symmetric(6, 6));
    let pid = format!("{id}-side");
    let p = if left { egui::Panel::left(pid) } else { egui::Panel::right(pid) };
    p.exact_size(82.0).frame(fr).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(("w-side-scroll", id)).auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            grip(w, ui, sh, id, true);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                items_row(w, ui, sh, id, items, true);
            });
        });
    });
}

/// Schwebende Leiste in einem eigenen Fenster; die Lage wird in den Einstellungen gemerkt.
fn float_win(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str, name: &str, bar: Option<Bar>, items: &[It]) {
    let (x, y) = w.opts.custom.cfg(id).map_or((0.0, 0.0), |c| (c.x, c.y));
    let screen = ui.ctx().content_rect();
    let start = if x > 0.0 || y > 0.0 { pos2(x.clamp(0.0, (screen.width() - 60.0).max(0.0)), y.clamp(0.0, (screen.height() - 40.0).max(0.0))) } else { pos2(screen.right() - 420.0, screen.top() + 150.0).max(pos2(10.0, 10.0)) };
    let mut open = true;
    let locked = w.opts.custom.locked;
    let title = if name.is_empty() { "Leiste" } else { name };
    let mut win = egui::Window::new(title).id(egui::Id::unique("w-float").with(id)).open(&mut open).collapsible(false).resizable(false).default_pos(start).default_width(360.0).movable(!locked);
    if locked {
        win = win.fixed_pos(start);
    }
    let r = win.show(ui.ctx(), |ui| {
        ui.set_max_width(360.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 4.0);
            items_row(w, ui, sh, id, items, false);
        });
        if !locked {
            ui.add_space(2.0);
            ui.horizontal(|ui| grip_menu(w, ui, sh, id));
        }
    });
    if let Some(r) = r {
        let min = r.response.rect.min;
        let down = ui.input(|i| i.pointer.any_down());
        if !down && !locked && ((min.x - x).abs() > 1.0 || (min.y - y).abs() > 1.0) {
            let cfg = w.opts.custom.cfg_mut(id);
            cfg.x = min.x.max(0.0);
            cfg.y = min.y.max(0.0);
            w.opts.save(sh);
        }
    }
    if !open {
        match bar {
            Some(b) => w.view.bars[b as usize] = false,
            None => w.opts.custom.cfg_mut(id).on = false,
        }
        w.opts.save(sh);
    }
}

/// Wo eine Leiste landet, wenn man sie am Zeiger `p` loslässt.
pub fn dock_for_drop(screen: Rect, p: egui::Pos2) -> super::custom::Dock {
    use super::custom::Dock;
    let m = 80.0;
    if p.x < screen.left() + m {
        Dock::Left
    } else if p.x > screen.right() - m {
        Dock::Right
    } else if p.y > screen.bottom() - m {
        Dock::Bottom
    } else if p.y < screen.top() + 150.0 {
        Dock::Top
    } else {
        Dock::Float
    }
}

/// Menü zum Andocken (Klick auf den Griff).
fn grip_menu(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str) {
    let cur = w.opts.custom.dock_of(id);
    ui.label(egui::RichText::new("Andocken:").size(fs::SMALL).color(c(pal().dim)));
    for (d, label) in super::custom::Dock::ALL {
        if ui.selectable_label(cur == d, label).clicked() {
            set_dock(w, sh, id, d, None);
        }
    }
}

fn set_dock(w: &mut Writer, sh: &mut Shared, id: &str, d: super::custom::Dock, at: Option<egui::Pos2>) {
    let cfg = w.opts.custom.cfg_mut(id);
    cfg.dock = d;
    if let Some(p) = at {
        cfg.x = p.x.max(0.0);
        cfg.y = p.y.max(0.0);
    }
    w.opts.save(sh);
}

/// Griff am Anfang einer Leiste: ziehen verschiebt (an einen Rand = andocken, sonst schweben), Klick öffnet das
/// Andock-Menü. Gesperrte Leisten haben keinen Griff.
fn grip(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str, vertical: bool) {
    if w.opts.custom.locked {
        return;
    }
    let size = if vertical { vec2(ui.available_width().min(70.0), 10.0) } else { vec2(10.0, BTN) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let col = c(if resp.hovered() || resp.dragged() { pal().dim } else { pal().disabled });
    for k in [-1.0f32, 0.0, 1.0] {
        let (dx, dy) = if vertical { (k * 8.0, 0.0) } else { (0.0, k * 6.0) };
        for j in [-1.0f32, 1.0] {
            let (ex, ey) = if vertical { (0.0, j * 2.0) } else { (j * 2.0, 0.0) };
            ui.painter().circle_filled(rect.center() + vec2(dx + ex, dy + ey), 1.2, col);
        }
    }
    let resp = resp.on_hover_text("Ziehen: Leiste verschieben oder an einen Rand andocken. Klick: Andockmenü");
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if resp.drag_started() {
        w.cu.dragging = Some(id.to_string());
    }
    if w.cu.dragging.as_deref() == Some(id) {
        let screen = ui.ctx().content_rect();
        if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
            let target = dock_for_drop(screen, p);
            let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("w-bar-drag")));
            lp.text(p + vec2(14.0, 10.0), Align2::LEFT_TOP, format!("Andocken: {}", target.label()), FontId::proportional(fs::SMALL), c(pal().accent));
            if !ui.input(|i| i.pointer.any_down()) {
                w.cu.dragging = None;
                set_dock(w, sh, id, target, Some(p));
            }
            ui.ctx().request_repaint();
        } else {
            w.cu.dragging = None;
        }
    }
    let pid = ui.make_persistent_id(("w-grip", id));
    widgets::popup_at(ui, &resp, pid, resp.clicked(), egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_min_width(140.0);
        grip_menu(w, ui, sh, id);
    });
}

/// Registerleiste: oben die Reiter, darunter die Gruppen des gewählten Reiters.
fn ribbon(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let tab_id = egui::Id::unique("w-ribbon-tab");
    let mut tab: usize = ui.ctx().data(|d| d.get_temp(tab_id)).unwrap_or(0).min(RIBBON.len() - 1);
    let fr = egui::Frame::new().fill(c(pal().card)).inner_margin(Margin::symmetric(8, 0));
    egui::Panel::top("w-ribbon").exact_size(BAR_H + 44.0).frame(fr).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            for (i, (name, _)) in RIBBON.iter().enumerate() {
                if style::chip(ui, name, tab == i, 24.0).clicked() {
                    tab = i;
                }
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
        egui::ScrollArea::horizontal().id_salt("w-ribbon-scroll").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (gi, (group, items)) in RIBBON[tab].1.iter().enumerate() {
                    if gi > 0 {
                        sep(ui);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                        ui.allocate_ui(vec2(0.0, BAR_H - 4.0), |ui| {
                            ui.horizontal_centered(|ui| items_row(w, ui, sh, "ribbon", items, false));
                        });
                        ui.label(egui::RichText::new(*group).size(fs::CAPTION).color(c(pal().dim)));
                    });
                }
            });
        });
    });
}

/// Eine Leiste: Fläche, Linie, waagerecht rollbarer Inhalt.
fn panel(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: &str, items: &[It], bottom: bool) {
    let fr = egui::Frame::new().fill(c(pal().card)).inner_margin(Margin::symmetric(8, 0));
    let p = if bottom { egui::Panel::bottom(id.to_string()) } else { egui::Panel::top(id.to_string()) };
    let dockable = id.starts_with("w-bar-") && !matches!(id, "w-bar-mobile" | "w-bar-compact") || id.starts_with("own:");
    p.exact_size(BAR_H).frame(fr).show(ui, |ui| {
        egui::ScrollArea::horizontal().id_salt(("w-bar-scroll", id)).auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                if dockable {
                    grip(w, ui, sh, id, false);
                }
                items_row(w, ui, sh, id, items, false);
            });
        });
    });
}

/// Die Leiste (Ansichtsschalter) zu einer Kennung.
pub fn bar_of(id: &str) -> Option<Bar> {
    Some(match id {
        "w-bar-std" => Bar::Standard,
        "w-bar-fmt" => Bar::Format,
        "w-bar-tbl" => Bar::Table,
        "w-bar-frm" => Bar::Frame,
        "w-bar-drw" => Bar::Draw,
        "w-bar-trk" => Bar::Track,
        "w-bar-frf" => Bar::Form,
        "w-bar-nav" => Bar::Nav,
        "w-bar-ins" => Bar::Insert,
        "w-bar-mrg" => Bar::Merge,
        "w-bar-txo" => Bar::TextObj,
        "w-bar-lst" => Bar::Lists,
        "w-bar-aln" => Bar::Align,
        "w-bar-fwk" => Bar::Fontwork,
        "w-bar-fdn" => Bar::FormDesign,
        "w-bar-red" => Bar::Redact,
        "w-bar-med" => Bar::Media,
        _ => return None,
    })
}

/// Alle Aufklappmenüs der Leisten.
fn all_menus() -> [&'static Menu; 13] {
    [&NEW, &PASTE, &FIELDS, &BULLETS, &NUMBERS, &SPACING, &ALIGN, &SELECT, &SIZING, &ANCHOR, &IMGFX, &IMGFILTER, &WRAP]
}

/// Sonderelemente mit Schlüssel und Beschriftung.
const SPECIALS: [(&str, &str, X); 14] = [
    ("x:Vorlage", "Absatzvorlage (Liste)", X::PStyle(150.0)),
    ("x:Schrift", "Schriftart (Liste)", X::Font),
    ("x:Größe", "Schriftgröße (Liste)", X::Size),
    ("x:Farbe0", "Schriftfarbe", X::Color(0)),
    ("x:Farbe1", "Hervorhebung", X::Color(1)),
    ("x:Farbe2", "Absatzhintergrund", X::Color(2)),
    ("x:Farbe3", "Zellhintergrund", X::Color(3)),
    ("x:Tabelle", "Tabelle einfügen (Raster)", X::TableGrid),
    ("x:Formen", "Formen (Raster)", X::Shapes),
    ("x:Unterstrich", "Unterstreichen mit Arten", X::Underline),
    ("x:Rahmen", "Zellumrandung", X::Borders),
    ("x:Objekt", "Eigenschaften von Bild oder Rahmen", X::ObjProps),
    ("x:Navigation", "Navigation (Art wählen)", X::Nav),
    ("x:Verlauf0", "Rückgängig mit Liste", X::History(false)),
];

/// Schlüssel eines Eintrags für „Symbolleisten anpassen“ (Befehlsname, Menükennung, „x:…“, „|“ = Trenner).
fn item_key(it: &It) -> Option<String> {
    match it {
        It::Sep => Some("|".to_string()),
        It::C(c) | It::I(c, _) => cmd::info(*c).map(|i| i.name.to_string()),
        It::Shape(k) => cmd::info(Cmd::Shape(*k)).map(|i| i.name.to_string()),
        It::M(m) => Some(m.id.to_string()),
        It::X(X::History(true)) => Some("x:Verlauf1".to_string()),
        It::X(x) => SPECIALS.iter().find(|(_, _, y)| std::mem::discriminant(y) == std::mem::discriminant(x) && match (x, y) {
            (X::Color(a), X::Color(b)) => a == b,
            (X::History(a), X::History(b)) => a == b,
            _ => true,
        }).map(|(k, ..)| k.to_string()),
    }
}

/// Eintrag zu einem Schlüssel (Befehlsname, Menükennung, Sonderelement, Trenner).
pub fn resolve_key(key: &str) -> Option<It> {
    if key == "|" {
        return Some(It::Sep);
    }
    if key == "x:Verlauf1" {
        return Some(It::X(X::History(true)));
    }
    if let Some((_, _, x)) = SPECIALS.iter().find(|(k, ..)| *k == key) {
        return Some(It::X(*x));
    }
    if let Some(m) = all_menus().into_iter().find(|m| m.id == key) {
        return Some(It::M(m));
    }
    let c = super::custom::cmd_by_name(key)?;
    Some(match c {
        Cmd::Shape(k) => It::Shape(k),
        c => It::C(c),
    })
}

/// Beschriftung eines Schlüssels für die Listen im Anpassen-Fenster.
pub fn key_label(key: &str) -> String {
    if key == "|" {
        return "——  Trenner  ——".to_string();
    }
    if key == "x:Verlauf1" {
        return "Wiederherstellen mit Liste".to_string();
    }
    if let Some((_, l, _)) = SPECIALS.iter().find(|(k, ..)| *k == key) {
        return l.to_string();
    }
    if let Some(m) = all_menus().into_iter().find(|m| m.id == key) {
        return format!("Menü: {}", if m.label.is_empty() { m.tip } else { m.label });
    }
    super::custom::cmd_by_name(key).map(|c| cmd::label(c).trim_end_matches('…').to_string()).unwrap_or_else(|| key.to_string())
}

/// Alle Schlüssel, die sich in eine Leiste einfügen lassen (Befehle aus `CMDS`, Menüs, Sonderelemente).
pub fn addable_keys() -> Vec<String> {
    let mut v: Vec<String> = SPECIALS.iter().map(|(k, ..)| k.to_string()).collect();
    v.push("x:Verlauf1".into());
    v.extend(all_menus().iter().map(|m| m.id.to_string()));
    v.extend(cmd::CMDS.iter().filter(|i| !matches!(i.cmd, Cmd::OpenRecent(_) | Cmd::WindowDoc(_))).map(|i| i.name.to_string()));
    v
}

/// Vorgabe-Schlüssel einer eingebauten Leiste (mit „|“ für Trenner).
pub fn default_keys(id: &str) -> Vec<String> {
    match base_items(id) {
        Some(items) => items.iter().filter_map(item_key).collect(),
        None => Vec::new(),
    }
}

/// Die eingebaute Tabelle einer Leiste.
fn base_items(id: &str) -> Option<&'static [It]> {
    Some(match id {
        "w-bar-std" => STANDARD,
        "w-bar-fmt" => FORMAT,
        "w-bar-tbl" => TABLE,
        "w-bar-frm" => FRAME,
        "w-bar-drw" => DRAW,
        "w-bar-trk" => TRACK,
        "w-bar-frf" => FORM,
        "w-bar-nav" => NAV,
        "w-bar-ins" => INSERT,
        "w-bar-mrg" => MERGE,
        "w-bar-txo" => TEXTOBJ,
        "w-bar-lst" => LISTS,
        "w-bar-aln" => ALIGN_OBJ,
        "w-bar-fwk" => FONTWORK,
        "w-bar-fdn" => FORMDESIGN,
        "w-bar-red" => REDACT,
        "w-bar-med" => MEDIA,
        "w-bar-compact" => COMPACT,
        _ => return None,
    })
}

/// Einträge einer Leiste nach den Anpassungen: Reihenfolge, zusätzliche Knöpfe, Trenner.
fn bar_items(w: &Writer, id: &str, base: &[It]) -> Vec<It> {
    let Some(cfg) = w.opts.custom.cfg(id).filter(|c| !c.items.is_empty()) else { return base.to_vec() };
    let keys: Vec<String> = base.iter().map(|i| item_key(i).unwrap_or_default()).collect();
    let order = super::custom::arrange(&keys, &cfg.items, |k| k == "|" || resolve_key(k).is_some());
    let mut used = vec![false; base.len()];
    let mut out = Vec::with_capacity(order.len());
    for k in order {
        match keys.iter().enumerate().position(|(i, b)| !used[i] && *b == k) {
            Some(i) => {
                used[i] = true;
                out.push(base[i]);
            }
            None => out.extend(resolve_key(&k)),
        }
    }
    out
}

/// Eintrag einer eigenen Leiste aus ihren Schlüsseln.
fn own_items(cfg: &super::custom::BarCfg) -> Vec<It> {
    cfg.items.iter().filter_map(|k| resolve_key(k)).collect()
}

/// Alle Leisten mit ihren ausblendbaren Knöpfen: (Leisten-Kennung, Titel, [(Schlüssel, Beschriftung)]).
pub fn bar_list() -> Vec<(&'static str, &'static str, Vec<(String, String)>)> {
    fn list(items: &[It]) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = Vec::new();
        for it in items {
            let Some(k) = item_key(it) else { continue };
            let label = match it {
                It::C(c) | It::I(c, _) => cmd::label(*c).trim_end_matches('…').to_string(),
                It::Shape(kd) => cmd::label(Cmd::Shape(*kd)).to_string(),
                It::M(m) => if m.label.is_empty() { m.tip.to_string() } else { m.label.to_string() },
                _ => continue,
            };
            if !v.iter().any(|(x, _)| *x == k) {
                v.push((k, label));
            }
        }
        v
    }
    let mut out = vec![
        ("w-bar-std", "Standard", list(STANDARD)),
        ("w-bar-fmt", "Formatierungen", list(FORMAT)),
        ("w-bar-tbl", "Tabelle", list(TABLE)),
        ("w-bar-frm", "Bild und Rahmen", list(FRAME)),
        ("w-bar-drw", "Zeichnung", list(DRAW)),
        ("w-bar-trk", "Änderungen", list(TRACK)),
        ("w-bar-frf", "Formular", list(FORM)),
        ("w-bar-nav", "Navigation", list(NAV)),
        ("w-bar-ins", "Einfügen", list(INSERT)),
        ("w-bar-mrg", "Serienbrief", list(MERGE)),
        ("w-bar-txo", "Textobjekt", list(TEXTOBJ)),
        ("w-bar-lst", "Aufzählungen und Nummerierung", list(LISTS)),
        ("w-bar-aln", "Objekte ausrichten", list(ALIGN_OBJ)),
        ("w-bar-fwk", "Schriftgrafik", list(FONTWORK)),
        ("w-bar-fdn", "Formularentwurf", list(FORMDESIGN)),
        ("w-bar-red", "Schwärzen", list(REDACT)),
        ("w-bar-med", "Medienwiedergabe", list(MEDIA)),
        ("w-bar-compact", "Kompakte Leiste", list(COMPACT)),
    ];
    let all: Vec<It> = RIBBON.iter().flat_map(|(_, g)| g.iter().flat_map(|(_, i)| i.iter().copied())).collect();
    out.push(("ribbon", "Registerleiste", list(&all)));
    out
}

/// Ist der Eintrag jetzt zu sehen (nicht gesperrt, Bildknöpfe nur bei Bild)?
fn visible(w: &Writer, it: &It) -> bool {
    match it {
        It::Sep => true,
        It::C(c) | It::I(c, _) => !exec::locked(*c) && (!matches!(c, Cmd::Crop | Cmd::OriginalSize | Cmd::ReplaceImage) || w.sel_image().is_some()),
        It::Shape(k) => !exec::locked(Cmd::Shape(*k)),
        It::M(m) => m.main.is_none_or(|c| !exec::locked(c)) && m.rows.iter().any(|r| matches!(r, R::C(c) if !exec::locked(*c))),
        It::X(x) => match x {
            X::TableGrid => !exec::locked(Cmd::Table),
            X::Shapes => SHAPES.iter().any(|k| !exec::locked(Cmd::Shape(*k))),
            X::Underline => !exec::locked(Cmd::Underline),
            X::Borders => !exec::locked(Cmd::CellBorders),
            _ => true,
        },
    }
}

/// Vom Benutzer gewähltes Symbolbild eines Knopfes (Extras ▸ Anpassen ▸ Symbolleisten).
fn bar_icon(w: &Writer, bar: &str, it: &It) -> Option<Icon> {
    let cfg = w.opts.custom.cfg(bar)?;
    if cfg.icons.is_empty() {
        return None;
    }
    cfg.icon_of(&item_key(it)?)
}

/// Zeichnet die Einträge einer Leiste (ohne gesperrte, ohne doppelte oder überstehende Trennlinien).
fn items_row(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, bar: &str, items: &[It], vertical: bool) {
    let items = bar_items(w, bar, items);
    let mut v: Vec<It> = Vec::with_capacity(items.len());
    let wide = |i: &It| matches!(i, It::X(X::PStyle(_) | X::Font | X::Size | X::Nav));
    for it in items.iter().filter(|i| visible(w, i) && !(vertical && wide(i)) && item_key(i).is_none_or(|k| k == "|" || !w.opts.hidden(bar, &k))) {
        if matches!(it, It::Sep) && matches!(v.last(), None | Some(It::Sep)) {
            continue;
        }
        v.push(*it);
    }
    while matches!(v.last(), Some(It::Sep)) {
        v.pop();
    }
    for it in v {
        match it {
            It::Sep => {
                if vertical {
                    ui.end_row();
                } else {
                    sep(ui)
                }
            }
            It::C(cmd) => {
                let own = bar_icon(w, bar, &it);
                cmd_btn(w, ui, sh, cmd, own)
            }
            It::I(cmd, icon) => {
                let own = bar_icon(w, bar, &it);
                cmd_btn(w, ui, sh, cmd, Some(own.unwrap_or(icon)))
            }
            It::Shape(k) => shape_btn(w, ui, sh, k),
            It::M(m) => menu(w, ui, sh, m),
            It::X(x) => match x {
                X::PStyle(width) => pstyle(w, ui, sh, width),
                X::Font => {
                    let mut name = w.fmt().ch.font.clone().unwrap_or_default();
                    ui.add_enabled_ui(!w.read_only(), |ui| {
                        if widgets::font_combo(ui, "w-font", &mut name, 170.0) && !name.trim().is_empty() {
                            w.set_font(name.trim(), sh.now);
                        }
                    });
                }
                X::Size => {
                    let mut s = w.fmt().ch.size.unwrap_or(0.0);
                    ui.add_enabled_ui(!w.read_only(), |ui| {
                        if widgets::size_combo(ui, "w-size", &mut s, 64.0) {
                            w.set_size(s, sh.now);
                        }
                    });
                }
                X::Color(i) => color_btn(w, ui, sh, i),
                X::TableGrid => table_grid(w, ui, sh),
                X::History(redo) => history(w, ui, sh, redo),
                X::Shapes => shapes(w, ui, sh),
                X::Underline => underline(w, ui, sh),
                X::Borders => borders(w, ui, sh),
                X::Nav => nav_pick(w, ui, sh),
                X::ObjProps => {
                    let cmd = if w.sel_image().is_some() { Cmd::ImageProps } else { Cmd::FrameProps };
                    cmd_btn(w, ui, sh, cmd, Some(Icon::Props));
                }
            },
        }
    }
}

// ------------------------------------------------------------------------------------------------ Navigation

/// Arten der Navigationsleiste.
const NAV_KINDS: [(usize, &str); 16] = [(0, "Seite"), (1, "Überschrift"), (2, "Tabelle"), (3, "Rahmen"), (4, "Bild"), (5, "Textmarke"), (6, "Kommentar"), (7, "Feld"), (8, "Änderung"), (9, "Fußnote"), (10, "Endnote"), (11, "Bereich"), (12, "Hyperlink"), (13, "Verzeichnis"), (14, "Zeichnung"), (15, "Querverweis")];

/// Befehl „vorherige/nächste“ der Art `kind` (Index in [`NAV_KINDS`]).
fn nav_cmd(kind: usize, dir: i32) -> Cmd {
    use cmd::NavKind as K;
    match kind {
        0 => if dir > 0 { Cmd::NextPage } else { Cmd::PrevPage },
        1 => Cmd::Nav(K::Heading, dir),
        2 => Cmd::Nav(K::Table, dir),
        3 => Cmd::Nav(K::Frame, dir),
        4 => Cmd::Nav(K::Image, dir),
        5 => Cmd::Nav(K::Bookmark, dir),
        6 => Cmd::Nav(K::Comment, dir),
        7 => Cmd::Nav(K::Field, dir),
        8 => if dir > 0 { Cmd::TrackNext } else { Cmd::TrackPrev },
        9 => Cmd::Nav(K::Footnote, dir),
        10 => Cmd::Nav(K::Endnote, dir),
        11 => Cmd::Nav(K::Section, dir),
        12 => Cmd::Nav(K::Link, dir),
        13 => Cmd::Nav(K::Index, dir),
        14 => Cmd::Nav(K::Drawing, dir),
        _ => Cmd::Nav(K::CrossRef, dir),
    }
}

/// Art wählen und mit zwei Knöpfen zum vorherigen oder nächsten Element springen.
fn nav_pick(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let id = egui::Id::unique("w-nav-kind");
    let mut k: usize = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(1).min(NAV_KINDS.len() - 1);
    if widgets::combo(ui, "w-nav-kind-combo", &mut k, &NAV_KINDS) {
        ui.ctx().data_mut(|d| d.insert_temp(id, k));
    }
    let name = NAV_KINDS[k].1;
    for (dir, icon, tip) in [(-1, Icon::FindPrev, format!("Vorherige/r {name}")), (1, Icon::FindNext, format!("Nächste/r {name}"))] {
        let c = nav_cmd(k, dir);
        if widgets::icon_btn(ui, icon, &tip, false, exec::enabled(w, c)).clicked() {
            w.run(c, sh, ui.ctx());
        }
    }
}

// ------------------------------------------------------------------------------------------------ Knöpfe

/// Hinweistext eines Befehls: Beschriftung und Kürzel in Klammern.
fn tip(i: &Info) -> String {
    if cmd::keys_of(i).is_empty() {
        i.label.to_string()
    } else {
        format!("{} ({})", i.label, cmd::keys_of(i))
    }
}

/// Feine senkrechte Trennlinie.
fn sep(ui: &mut Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, c(pal().line)));
    ui.add_space(4.0);
}

/// Kleines Pfeildreieck nach unten.
fn arrow(p: &Painter, ctr: egui::Pos2, col: Color32) {
    p.add(Shape::convex_polygon(vec![pos2(ctr.x - 3.5, ctr.y - 1.5), pos2(ctr.x + 3.5, ctr.y - 1.5), pos2(ctr.x, ctr.y + 2.0)], col, Stroke::NONE));
}

/// Knopf der Breite `wd` mit selbst gemaltem Inhalt (Zustände wie bei `widgets::icon_btn`).
fn raw_btn(ui: &mut Ui, wd: f32, tip: &str, active: bool, enabled: bool, paint: impl FnOnce(&Painter, Rect, Color32)) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(wd, BTN), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        style::btn_bg(ui, rect, &resp, active);
    }
    paint(ui.painter(), rect, c(if !enabled { p.disabled } else if active { p.accent } else { p.text }));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    resp.on_hover_text(tip)
}

/// Textbreite in der Schrift der Leisten.
fn text_w(ui: &Ui, s: &str) -> f32 {
    ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(fs::BODY), Color32::WHITE).size().x
}

/// Knopf nur mit Text (für Befehle ohne Icon).
fn text_btn(ui: &mut Ui, label: &str, tip: &str, active: bool, enabled: bool) -> Response {
    let wd = text_w(ui, label) + 16.0;
    let label = label.to_string();
    raw_btn(ui, wd, tip, active, enabled, move |pt, r, col| {
        pt.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs::BODY), col);
    })
}

/// Beschriftung für Textknöpfe: ohne „…“ am Ende.
fn short(label: &str) -> &str {
    label.trim_end_matches('…').trim_end()
}

/// Befehlsknopf: Icon (oder Text), Zustand aus `exec`, Klick führt den Befehl aus.
fn cmd_btn(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, cmd: Cmd, icon: Option<Icon>) {
    let Some(i) = cmd::info(cmd) else { return };
    let (act, en) = (exec::checked(w, cmd), exec::enabled(w, cmd));
    let icon = icon.unwrap_or(i.icon);
    let r = if icon != Icon::None { widgets::icon_btn(ui, icon, &tip(i), act, en) } else { text_btn(ui, short(i.label), &tip(i), act, en) };
    if cmd == Cmd::CloneFormat && r.double_clicked() {
        // Doppelklick auf den Pinsel: Mehrfachmodus, bleibt bis Esc aktiv
        if w.brush.is_none() {
            w.run(cmd, sh, ui.ctx());
        }
        w.brush_multi = w.brush.is_some();
    } else if r.clicked() {
        w.run(cmd, sh, ui.ctx());
    }
}

/// Geteilter Knopf: links Icon oder Text (mit Farbbalken `bar`), rechts Pfeil. Ohne `main` ist es ein einziger Knopf, der das Menü öffnet.
/// Liefert (Klick-Antwort des Hauptteils, Antwort des Pfeils bzw. des ganzen Knopfes); das Popup hängt an der zweiten.
#[allow(clippy::too_many_arguments)]
fn split(ui: &mut Ui, salt: &str, icon: Icon, label: &str, bar: Option<Color32>, tip: &str, main: bool, active: bool, enabled: bool) -> (Option<Response>, Response) {
    let p = pal();
    let left = if icon != Icon::None { BTN } else { text_w(ui, label) + 14.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(left + ARW, BTN), Sense::hover());
    let open = egui::Popup::is_id_open(ui.ctx(), ui.make_persistent_id(salt));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let base = ui.scope_id().with(("w-split", salt));
    let col = c(if !enabled { p.disabled } else if active { p.accent } else { p.text });
    let paint_main = |pt: &Painter, r: Rect| {
        if icon != Icon::None {
            let ir = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
            match bar {
                Some(b) => icons::paint_bar(pt, ir, icon, col, b),
                None => icons::paint(pt, ir, icon, col),
            }
        } else {
            pt.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs::BODY), col);
        }
    };
    let acol = c(if enabled { p.dim } else { p.disabled });
    if main {
        let (rm, ra) = (Rect::from_min_size(rect.min, vec2(left, BTN)), Rect::from_min_size(rect.min + vec2(left, 0.0), vec2(ARW, BTN)));
        let (rsm, rsa) = (ui.interact(rm, base.with(0), sense), ui.interact(ra, base.with(1), sense));
        if enabled {
            style::btn_bg(ui, rm, &rsm, active);
            style::btn_bg(ui, ra, &rsa, open);
        }
        paint_main(ui.painter(), rm);
        arrow(ui.painter(), ra.center(), acol);
        rsm.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
        (Some(rsm.on_hover_text(tip)), rsa.on_hover_text("Weitere Optionen"))
    } else {
        let rs = ui.interact(rect, base.with(0), sense);
        if enabled {
            style::btn_bg(ui, rect, &rs, active || open);
        }
        paint_main(ui.painter(), Rect::from_min_size(rect.min, vec2(left, BTN)));
        arrow(ui.painter(), pos2(rect.right() - ARW / 2.0, rect.center().y), acol);
        rs.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
        (None, rs.on_hover_text(tip))
    }
}

/// Zeile in einem Menü: Icon, Text, Kürzel rechts; `selected` hinterlegt sie.
fn row_raw(ui: &mut Ui, label: &str, icon: Icon, selected: bool, enabled: bool, keys: &str) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), if enabled { Sense::click() } else { Sense::hover() });
    if selected {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), c(p.active));
    } else if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), c(p.hover));
    }
    if icon != Icon::None {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0)), icon, c(if !enabled { p.disabled } else if selected { p.accent } else { p.dim }));
    }
    let tc = c(if !enabled { p.disabled } else if selected { p.accent } else { p.text });
    ui.painter().text(pos2(rect.left() + 38.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(fs::BODY), tc);
    if !keys.is_empty() {
        ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, keys, FontId::proportional(fs::SMALL), c(p.dim));
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    resp
}

/// Menüzeile für einen Befehl.
fn row(ui: &mut Ui, w: &Writer, cmd: Cmd) -> Response {
    match cmd::info(cmd) {
        Some(i) => row_raw(ui, i.label, i.icon, exec::checked(w, cmd), exec::enabled(w, cmd), cmd::keys_of(i)),
        None => ui.label(""),
    }
}

/// Aufklappmenü aus Befehlen (ggf. geteilter Knopf).
fn menu(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, m: &'static Menu) {
    let rows: Vec<R> = m.rows.iter().copied().filter(|r| matches!(r, R::Sep) || matches!(r, R::C(c) if !exec::locked(*c))).collect();
    let main_en = m.main.is_some_and(|c| exec::enabled(w, c));
    let enabled = main_en || rows.iter().any(|r| matches!(r, R::C(c) if exec::enabled(w, *c)));
    let active = m.main.is_some_and(|c| exec::checked(w, c));
    let tip_s = m.main.and_then(cmd::info).map(tip).unwrap_or_else(|| m.tip.to_string());
    let (main, arr) = split(ui, m.id, m.icon, m.label, None, &tip_s, m.main.is_some(), active, enabled);
    if let (Some(r), Some(cmd)) = (main, m.main) {
        if r.clicked() {
            w.run(cmd, sh, ui.ctx());
        }
    }
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, m.id, |ui| {
        ui.set_width(MENU_W);
        for r in &rows {
            match r {
                R::Sep => style::separator(ui),
                R::C(cmd) => {
                    if row(ui, w, *cmd).clicked() {
                        w.run(*cmd, sh, &ctx);
                        widgets::close_popup(&ctx);
                    }
                }
            }
        }
    });
}

// ------------------------------------------------------------------------------------------------ Sonderelemente

/// Farbknopf (geteilt): Klick wendet die zuletzt gewählte Farbe an, Pfeil öffnet das Farbraster.
fn color_btn(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, i: usize) {
    let (cmd, icon, tip_s, none) = COLORS[i];
    if exec::locked(cmd) {
        return;
    }
    let cur = w.last_colors[i];
    let bar = if cur == 0 { c(if i == 0 { pal().dim } else { pal().line }) } else { c(cur | 0xFF00_0000) };
    let id = ["w-pop-color-font", "w-pop-color-hi", "w-pop-color-para", "w-pop-color-cell"][i];
    let en = exec::enabled(w, cmd);
    let (main, arr) = split(ui, id, icon, "", Some(bar), tip_s, true, false, en);
    if main.is_some_and(|r| r.clicked()) {
        w.run(cmd, sh, ui.ctx());
    }
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, id, |ui| {
        let mut col = (cur != 0).then_some(cur);
        if widgets::color_grid(ui, id, &mut col, none) {
            let v = col.unwrap_or(0);
            match i {
                0 => w.set_font_color(v, sh.now),
                1 => w.set_highlight(v, sh.now),
                2 => w.set_para_bg(v, sh.now),
                _ => w.set_cell_bg(v, sh.now),
            }
            widgets::close_popup(&ctx);
        }
    });
}

/// Ungefähre Darstellung einer Absatzvorlage: (Größe, fett, kursiv).
fn style_look(w: &Writer, name: &str) -> (f32, bool, bool) {
    let f = w.d.styles.para_style_char(name);
    (f.size.clamp(12.0, 19.0), f.bold, f.italic)
}

/// Text in ungefährer Darstellung (kursiv echt, fett durch doppeltes Zeichnen) links mittig in `r`.
fn paint_styled(pt: &Painter, r: Rect, text: &str, size: f32, bold: bool, italic: bool, col: Color32) {
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat { font_id: FontId::proportional(size), color: col, italics: italic, ..Default::default() });
    job.wrap.max_width = f32::INFINITY;
    let g = pt.layout_job(job);
    let at = pos2(r.left(), r.center().y - g.size().y / 2.0);
    pt.galley(at, g.clone(), col);
    if bold {
        pt.galley(at + vec2(0.6, 0.0), g, col);
    }
}

/// Absatzvorlage: Aufklappliste mit Vorschau jeder Zeile.
fn pstyle(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, width: f32) {
    let p = pal();
    let cur = w.fmt().pstyle.clone().unwrap_or_default();
    let en = !w.read_only();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, BTN), if en { Sense::click() } else { Sense::hover() });
    let open = egui::Popup::is_id_open(ui.ctx(), ui.make_persistent_id("w-pop-pstyle"));
    let edge = if open { p.accent } else if resp.hovered() && en { p.dim } else { p.line };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(style::btn_r()), c(p.sunken));
    ui.painter().rect_stroke(rect, egui::CornerRadius::same(style::btn_r()), Stroke::new(if open { 1.5 } else { 1.0 }, c(edge)), egui::StrokeKind::Inside);
    let clip = ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(rect.right() - 20.0, rect.bottom())));
    clip.text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, &cur, FontId::proportional(fs::BODY), c(if en { p.text } else { p.disabled }));
    arrow(ui.painter(), pos2(rect.right() - 11.0, rect.center().y), c(p.dim));
    let resp = resp.on_hover_text("Absatzvorlage");
    let open_now = std::mem::take(&mut w.cu.focus_style);
    let names: Vec<(String, (f32, bool, bool))> = w.d.styles.para.iter().filter(|s| !s.hidden).map(|s| (s.name.clone(), style_look(w, &s.name))).collect();
    let ctx = ui.ctx().clone();
    let pid = ui.make_persistent_id("w-pop-pstyle");
    widgets::popup_at(ui, &resp, pid, resp.clicked() || open_now, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_width(width.max(220.0));
        egui::ScrollArea::vertical().max_height(360.0).auto_shrink([true, true]).show(ui, |ui| {
            for (name, (size, bold, italic)) in &names {
                let h = (size * 1.6).max(30.0);
                let (r, rs) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                let sel = *name == cur;
                if sel {
                    ui.painter().rect_filled(r, egui::CornerRadius::same(6), c(p.active));
                } else if rs.hovered() || rs.has_focus() {
                    ui.painter().rect_filled(r, egui::CornerRadius::same(6), c(p.hover));
                }
                paint_styled(&ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0))), Rect::from_min_max(r.min + vec2(10.0, 0.0), r.max), name, *size, *bold, *italic, c(if sel { p.accent } else { p.text }));
                rs.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if rs.clicked() {
                    w.set_para_style(name, sh.now);
                    widgets::close_popup(&ctx);
                }
            }
        });
    });
}

/// Linienprobe für die Unterstreichungsarten.
fn paint_ul(pt: &Painter, r: Rect, kind: LineKind, col: Color32) {
    let y = r.center().y;
    let (a, b) = (r.left(), r.right());
    let st = Stroke::new(1.3, col);
    match kind {
        LineKind::None => {}
        LineKind::Single => {
            pt.line_segment([pos2(a, y), pos2(b, y)], st);
        }
        LineKind::Double => {
            pt.line_segment([pos2(a, y - 1.5), pos2(b, y - 1.5)], st);
            pt.line_segment([pos2(a, y + 1.5), pos2(b, y + 1.5)], st);
        }
        LineKind::Bold => {
            pt.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(2.8, col));
        }
        LineKind::Dotted => pt.extend(Shape::dashed_line(&[pos2(a, y), pos2(b, y)], st, 1.3, 3.0)),
        LineKind::Dash => pt.extend(Shape::dashed_line(&[pos2(a, y), pos2(b, y)], st, 6.0, 3.0)),
        _ => {
            let n = ((b - a) / 3.0) as i32;
            let pts: Vec<_> = (0..=n).map(|i| pos2(a + i as f32 * 3.0, y + if i % 2 == 0 { -1.5 } else { 1.5 })).collect();
            pt.add(Shape::line(pts, st));
        }
    }
}

/// Unterstreichen: Klick = einfach, Pfeil = Arten.
fn underline(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let (act, en) = (exec::checked(w, Cmd::Underline) || exec::checked(w, Cmd::UnderlineDouble), exec::enabled(w, Cmd::Underline));
    let tip_s = cmd::info(Cmd::Underline).map(tip).unwrap_or_default();
    let (main, arr) = split(ui, "w-pop-underline", Icon::Underline, "", None, &tip_s, true, act, en);
    if main.is_some_and(|r| r.clicked()) {
        w.run(Cmd::Underline, sh, ui.ctx());
    }
    let cur = w.fmt().ch.underline;
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, "w-pop-underline", |ui| {
        ui.set_width(MENU_W);
        for (kind, name) in UNDERLINES {
            let sel = cur == Some(kind);
            let r = row_raw(ui, name, Icon::None, sel, true, "");
            paint_ul(ui.painter(), Rect::from_min_max(pos2(r.rect.right() - 80.0, r.rect.top()), pos2(r.rect.right() - 12.0, r.rect.bottom())), kind, c(if sel { pal().accent } else { pal().text }));
            if r.clicked() {
                w.set_char(&CharProps { underline: Some(kind), ..Default::default() }, sh.now);
                widgets::close_popup(&ctx);
            }
        }
    });
}

/// Umrandung der markierten Zellen.
fn borders(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let en = exec::enabled(w, Cmd::CellBorders);
    let (_, arr) = split(ui, "w-pop-borders", Icon::Borders, "", None, "Umrandung", false, false, en);
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, "w-pop-borders", |ui| {
        ui.set_width(MENU_W);
        for (set, name) in BORDERS {
            if row_raw(ui, name, Icon::None, false, true, "").clicked() {
                let line = if set == BorderSet::None { Border::NONE } else { Border { w: 0.5, style: BorderStyle::Solid, color: 0xFF000000 } };
                w.set_cell_borders(set, line, sh.now);
                widgets::close_popup(&ctx);
            }
        }
    });
}

/// Fügt eine Tabelle an der Schreibmarke ein (ein Rückgängig-Schritt) und setzt die Schreibmarke in die erste Zelle.
fn insert_grid(w: &mut Writer, rows: usize, cols: usize, now: f64) {
    if w.read_only() {
        return;
    }
    let width = w.text_width();
    w.begin(Edit::Other, now);
    let pos = w.cur;
    let (header, borders) = (w.opts.tbl_header, w.opts.tbl_borders);
    let first = table::insert_table(&mut w.d, pos, rows, cols, &TableOpts { header, style: String::new(), width, borders });
    w.changed(now);
    w.set_cur(first, false);
    w.reveal = true;
}

/// Rückgängig/Wiederherstellen ▾: Klick macht einen Schritt, der Pfeil zeigt die letzten Schritte mit Beschreibung;
/// Auswahl macht alle bis dorthin auf einmal.
fn history(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, redo: bool) {
    let cmd = if redo { Cmd::Redo } else { Cmd::Undo };
    let Some(i) = cmd::info(cmd) else { return };
    let en = exec::enabled(w, cmd);
    let id = if redo { "w-pop-redo" } else { "w-pop-undo" };
    let (main, arr) = split(ui, id, i.icon, "", None, &tip(i), true, false, en);
    if main.is_some_and(|r| r.clicked()) {
        w.run(cmd, sh, ui.ctx());
    }
    let steps = if redo { w.redo_steps() } else { w.undo_steps() };
    let ctx = ui.ctx().clone();
    let hov_id = egui::Id::unique((id, "hov"));
    let hov: Option<usize> = ctx.data(|d| d.get_temp::<Option<usize>>(hov_id)).flatten();
    let mut now_hov: Option<usize> = None;
    let mut pick: Option<usize> = None;
    widgets::popup(ui, &arr, id, |ui| {
        ui.set_width(MENU_W);
        for (n, label) in steps.iter().enumerate().take(40) {
            let r = row_raw(ui, label, Icon::None, hov.is_some_and(|h| n <= h), true, "");
            if r.hovered() {
                now_hov = Some(n);
            }
            if r.clicked() {
                pick = Some(n + 1);
            }
        }
        let k = hov.map_or(0, |h| h + 1);
        let what = if redo { "wiederhergestellt" } else { "rückgängig gemacht" };
        ui.label(style::hint(&if k == 0 { "Schritte wählen".to_string() } else { format!("{k} {} {what}", if k == 1 { "Schritt" } else { "Schritte" }) }));
    });
    ctx.data_mut(|d| d.insert_temp(hov_id, now_hov));
    if let Some(n) = pick {
        if redo {
            w.redo_n(n, sh.now);
        } else {
            w.undo_n(n, sh.now);
        }
        widgets::close_popup(&ctx);
    }
}

/// Tabelle ▾: Raster 10 × 8 zum Überfahren, darunter „Weitere Optionen …“.
fn table_grid(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let en = exec::enabled(w, Cmd::Table);
    let (_, arr) = split(ui, "w-pop-table", Icon::Table, "", None, "Tabelle einfügen", false, false, en);
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, "w-pop-table", |ui| {
        let p = pal();
        const CELL: f32 = 24.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(10.0 * CELL, 8.0 * CELL), Sense::click());
        let at = resp.interact_pointer_pos().or(resp.hover_pos());
        let (hc, hr) = at.map_or((0, 0), |q| (((q.x - rect.left()) / CELL).floor() as i32 + 1, ((q.y - rect.top()) / CELL).floor() as i32 + 1));
        let (hc, hr) = (hc.clamp(0, 10) as usize, hr.clamp(0, 8) as usize);
        for r in 0..8usize {
            for k in 0..10usize {
                let cell = Rect::from_min_size(rect.min + vec2(k as f32 * CELL, r as f32 * CELL), vec2(CELL, CELL)).shrink(1.5);
                let on = k < hc && r < hr;
                ui.painter().rect_filled(cell, egui::CornerRadius::same(3), c(if on { p.accent_soft } else { p.sunken }));
                ui.painter().rect_stroke(cell, egui::CornerRadius::same(3), Stroke::new(if on { 1.5 } else { 1.0 }, c(if on { p.accent } else { p.line })), egui::StrokeKind::Inside);
            }
        }
        ui.add_space(4.0);
        let label = if hc > 0 && hr > 0 { format!("{hr} × {hc} Tabelle") } else { "Zum Einfügen ein Raster wählen".to_string() };
        ui.label(style::hint(&label));
        if resp.clicked() && hc > 0 && hr > 0 {
            insert_grid(w, hr, hc, sh.now);
            widgets::close_popup(&ctx);
        }
        style::separator(ui);
        if row_raw(ui, "Weitere Optionen …", Icon::Table, false, true, "").clicked() {
            w.run(Cmd::Table, sh, &ctx);
            widgets::close_popup(&ctx);
        }
    });
}

/// Malt den Umriss einer Form mittig in `r` (nur Linie).
fn paint_shape(pt: &Painter, r: Rect, kind: ShapeKind, col: Color32) {
    use owndraw_core::tiny_skia::PathSegment as S;
    const N: f32 = 18.0;
    let Some(path) = owndraw_core::ownwrite::objects::shape_path(kind, N, N) else { return };
    let o = r.center() - vec2(N / 2.0, N / 2.0);
    let q = |p: owndraw_core::tiny_skia::Point| pos2(o.x + p.x, o.y + p.y);
    let st = Stroke::new(1.5, col);
    let mut cur: Vec<egui::Pos2> = Vec::new();
    let flush = |cur: &mut Vec<egui::Pos2>, closed: bool| {
        if cur.len() > 1 {
            pt.add(if closed { Shape::closed_line(std::mem::take(cur), st) } else { Shape::line(std::mem::take(cur), st) });
        }
        cur.clear();
    };
    for seg in path.segments() {
        match seg {
            S::MoveTo(a) => {
                flush(&mut cur, false);
                cur.push(q(a));
            }
            S::LineTo(a) => cur.push(q(a)),
            S::QuadTo(a, b) => {
                let s = *cur.last().unwrap_or(&q(a));
                let (a, b) = (q(a), q(b));
                for i in 1..=6 {
                    let t = i as f32 / 6.0;
                    let u = 1.0 - t;
                    cur.push(pos2(u * u * s.x + 2.0 * u * t * a.x + t * t * b.x, u * u * s.y + 2.0 * u * t * a.y + t * t * b.y));
                }
            }
            S::CubicTo(a, b, d) => {
                let s = *cur.last().unwrap_or(&q(a));
                let (a, b, d) = (q(a), q(b), q(d));
                for i in 1..=8 {
                    let t = i as f32 / 8.0;
                    let u = 1.0 - t;
                    let f = |s: f32, a: f32, b: f32, d: f32| u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * d;
                    cur.push(pos2(f(s.x, a.x, b.x, d.x), f(s.y, a.y, b.y, d.y)));
                }
            }
            S::Close => flush(&mut cur, true),
        }
    }
    flush(&mut cur, false);
}

/// Formenknopf der Zeichnungsleiste.
fn shape_btn(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, k: ShapeKind) {
    let cmd = Cmd::Shape(k);
    let Some(i) = cmd::info(cmd) else { return };
    let (act, en) = (exec::checked(w, cmd), exec::enabled(w, cmd));
    if raw_btn(ui, BTN, &tip(i), act, en, |pt, r, col| paint_shape(pt, r, k, col)).clicked() {
        w.run(cmd, sh, ui.ctx());
    }
}

/// Formen ▾: Raster aller Formen mit gemalten Umrissen.
fn shapes(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let en = exec::enabled(w, Cmd::Shape(ShapeKind::Rect));
    let (_, arr) = split(ui, "w-pop-shapes", Icon::ShEllipse, "", None, "Formen", false, false, en);
    let ctx = ui.ctx().clone();
    widgets::popup(ui, &arr, "w-pop-shapes", |ui| {
        const PER_ROW: usize = 7;
        let list: Vec<ShapeKind> = SHAPES.iter().copied().filter(|k| !exec::locked(Cmd::Shape(*k))).collect();
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        for chunk in list.chunks(PER_ROW) {
            ui.horizontal(|ui| {
                for k in chunk {
                    let cmd = Cmd::Shape(*k);
                    let name = cmd::label(cmd);
                    if raw_btn(ui, 34.0, name, false, true, |pt, r, col| paint_shape(pt, r, *k, col)).clicked() {
                        w.run(cmd, sh, &ctx);
                        widgets::close_popup(&ctx);
                    }
                }
            });
        }
    });
}

// ------------------------------------------------------------------------------------------------ Suchleiste

/// Formelleiste (F2 in einer Tabelle): Zellname und Eingabe. „=“ am Anfang startet eine Formel; Enter übernimmt,
/// Esc schließt. Beim Wechsel der Zelle zeigt die Leiste deren Inhalt.
pub fn formula_bar(w: &mut Writer, ui: &mut egui::Ui, _sh: &mut Shared) {
    let Some(fb) = w.formula_bar.clone() else { return };
    let Some(cr) = w.cell() else {
        w.formula_bar = None;
        return;
    };
    let now = ui.input(|i| i.time);
    let p = pal();
    let mut fb = fb;
    if fb.shown != cr.story || fb.cell != (cr.story, cr.b, cr.r, cr.c) && !fb.focus {
        let cp = table::CellPos { story: cr.story, b: cr.b, r: cr.r, c: cr.c };
        fb.cell = (cr.story, cr.b, cr.r, cr.c);
        fb.shown = cr.story;
        let formula = w.d.table(cr.story, cr.b).and_then(|t| t.cell(cr.r, cr.c)).map(|x| x.p.formula.clone()).unwrap_or_default();
        fb.text = if formula.is_empty() { table::cell_text(&w.d, &cp) } else { formula };
    }
    let name = table::cell_name(cr.r, cr.c);
    let (mut close, mut ok) = (false, false);
    let locked = w.read_only();
    let frame = egui::Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(8, 4));
    egui::Panel::top("w-formula").frame(frame).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(name).strong());
            ui.label("Formel");
            let width = (ui.available_width() - 90.0).max(120.0);
            let te = TextEdit::singleline(&mut fb.text).hint_text("Wert oder Formel, zum Beispiel =SUMME(<A1:A4>)").desired_width(width).font(FontId::proportional(fs::BODY)).background_color(c(p.sunken)).margin(Margin::symmetric(8, 5));
            let r = ui.add_enabled(!locked, te);
            if std::mem::take(&mut fb.focus) {
                r.request_focus();
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if r.lost_focus() && enter {
                ok = true;
            }
            if esc && (r.has_focus() || r.lost_focus()) {
                close = true;
            }
            if ui.button("Übernehmen").clicked() {
                ok = true;
            }
            if ui.button("Schließen").clicked() {
                close = true;
            }
        });
    });
    if ok {
        let cp = table::CellPos { story: cr.story, b: cr.b, r: cr.r, c: cr.c };
        let rec = w.d.set.num_recognize;
        let text = fb.text.clone();
        w.begin(Edit::Other, now);
        table::set_cell_content(&mut w.d, &cp, &text, rec);
        w.changed(now);
        fb.shown = 0;
    }
    if close {
        w.formula_bar = None;
        w.refocus = true;
    } else {
        w.formula_bar = Some(fb);
    }
}

/// Suchleiste unten (wenn `w.find.open`): Suchfeld, Treffer, Optionen, „Ersetzen …“.
pub fn find_bar(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    if !w.find.open {
        return;
    }
    let p = pal();
    let phone = narrow(ui.ctx());
    w.update_find();
    let (mut close, mut step, mut typed) = (false, 0, false);
    let fr = egui::Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(8, 4));
    egui::Panel::bottom("w-find").frame(fr).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        ui.horizontal_wrapped(|ui| {
            if raw_btn(ui, BTN, "Schließen (Esc)", false, true, |pt, r, col| {
                let q = Rect::from_center_size(r.center(), vec2(10.0, 10.0));
                pt.line_segment([q.left_top(), q.right_bottom()], Stroke::new(1.6, col));
                pt.line_segment([q.right_top(), q.left_bottom()], Stroke::new(1.6, col));
            })
            .clicked()
            {
                close = true;
            }
            let invalid = w.find.o.regex && !find::regex_ok(&w.find.q);
            let width = if phone { (ui.available_width() - 6.0).max(120.0) } else { 260.0 };
            let mut te = TextEdit::singleline(&mut w.find.q).hint_text("Im Dokument suchen").desired_width(width).font(FontId::proportional(fs::BODY)).background_color(c(p.sunken)).margin(Margin::symmetric(8, 5));
            if invalid {
                te = te.text_color(c(p.danger_text));
            }
            let r = ui.add(te);
            if invalid {
                ui.painter().rect_stroke(r.rect, egui::CornerRadius::same(style::btn_r()), Stroke::new(1.5, c(p.danger)), egui::StrokeKind::Inside);
            }
            if std::mem::take(&mut w.find.focus) {
                r.request_focus();
            }
            if r.changed() {
                typed = true;
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter).then_some(i.modifiers.shift), i.key_pressed(egui::Key::Escape)));
            if r.lost_focus() {
                if let Some(shift) = enter {
                    step = if shift { -1 } else { 1 };
                    r.request_focus();
                }
            }
            if esc && (r.has_focus() || r.lost_focus()) {
                close = true;
            }
            if phone {
                ui.end_row();
            }
            for cmd in [Cmd::FindPrev, Cmd::FindNext] {
                if let Some(i) = cmd::info(cmd) {
                    if widgets::icon_btn(ui, i.icon, &tip(i), false, exec::enabled(w, cmd)).clicked() {
                        step = if cmd == Cmd::FindNext { 1 } else { -1 };
                    }
                }
            }
            let n = w.find.hits.len();
            let (txt, col) = if w.find.q.is_empty() && w.find.o.para_style.is_none() {
                (String::new(), p.dim)
            } else if n == 0 {
                ("Nichts gefunden".to_string(), p.danger_text)
            } else if w.find.hits.get(w.find.at).is_some_and(|h| *h == w.sel()) {
                (format!("{} von {n}", w.find.at + 1), p.dim)
            } else {
                (format!("{n} Treffer"), p.dim)
            };
            ui.label(egui::RichText::new(txt).size(fs::SMALL).color(c(col)));
            let (case_l, word_l, re_l) = if phone { ("Aa", "Wörter", "Regulär") } else { ("Groß-/Kleinschreibung", "Ganze Wörter", "Regulärer Ausdruck") };
            let o = &mut w.find.o;
            for (on, label, tip_s) in [(&mut o.case, case_l, "Groß-/Kleinschreibung beachten"), (&mut o.whole_word, word_l, "Nur ganze Wörter finden"), (&mut o.regex, re_l, "Suchtext als regulären Ausdruck lesen")] {
                if style::chip(ui, label, *on, BTN).on_hover_text(tip_s).clicked() {
                    *on = !*on;
                }
            }
            if let Some(i) = cmd::info(Cmd::Replace) {
                if style::chip(ui, "Ersetzen …", false, BTN).on_hover_text(tip(i)).clicked() {
                    w.run(Cmd::Replace, sh, ui.ctx());
                }
            }
        });
    });
    if typed {
        // Beim Tippen ab dem Anfang der Auswahl suchen, damit der Treffer mitwandert.
        let (a, _) = w.sel();
        w.set_cur(a, false);
        w.find_step(1);
    } else {
        w.update_find();
    }
    if step != 0 && !w.find_step(step) {
        sh.toast("Nichts gefunden");
    }
    if close {
        w.find.open = false;
        // Tastatur zurück ans Blatt
        ui.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        w.refocus = true;
    }
}

// ------------------------------------------------------------------------------------------------ Prüfen

#[cfg(test)]
mod tests {
    use super::*;

    /// Alle Befehle einer Tabelle.
    fn cmds(items: &[It]) -> Vec<Cmd> {
        let mut v = Vec::new();
        for it in items {
            match it {
                It::C(c) | It::I(c, _) => v.push(*c),
                It::Shape(k) => v.push(Cmd::Shape(*k)),
                It::M(m) => {
                    v.extend(m.main);
                    v.extend(m.rows.iter().filter_map(|r| if let R::C(c) = r { Some(*c) } else { None }));
                }
                It::Sep | It::X(_) => {}
            }
        }
        v
    }

    /// Jede Leisten-Tabelle nennt nur Befehle, die in `CMDS` stehen; Popup-Kennungen sind eindeutig.
    #[test]
    fn leisten_nennen_nur_bekannte_befehle() {
        for (name, items) in [("Standard", STANDARD), ("Formatierungen", FORMAT), ("Tabelle", TABLE), ("Rahmen", FRAME), ("Zeichnung", DRAW), ("Änderungen", TRACK), ("Formular", FORM), ("Handy", MOBILE)] {
            for c in cmds(items) {
                assert!(cmd::info(c).is_some(), "{name}: {c:?} fehlt in CMDS");
            }
        }
        for (c, icon, _, _) in COLORS {
            assert!(cmd::info(c).is_some_and(|i| i.icon == icon || icon != Icon::None));
        }
        for k in SHAPES {
            assert!(cmd::info(Cmd::Shape(k)).is_some(), "Form {k:?} fehlt in CMDS");
        }
        let mut ids: Vec<&str> = [STANDARD, FORMAT, TABLE, FRAME, DRAW, TRACK, FORM, MOBILE].iter().flat_map(|l| l.iter()).filter_map(|i| if let It::M(m) = i { Some(m.id) } else { None }).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "doppelte Popup-Kennung");
    }

    /// Rendert die Leisten mit einem Beispieldokument nach `toolbar.png` (nur von Hand: `--ignored`).
    #[test]
    #[ignore]
    fn leisten_bild() {
        use crate::app::App;
        use crate::settings::Settings;
        use crate::softraster::SoftPainter;
        let out = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        for (name, wd, ht, demo) in [("toolbar", 1280.0, 800.0, "wsel,wtable,wfind"), ("toolbar-handy", 390.0, 800.0, "wsel,wtable,wfind")] {
            std::env::set_var("OWNDRAW_DEMO", demo);
            let dir = tempfile::tempdir().unwrap();
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), Settings::default(), None);
            let ctx = egui::Context::default();
            app.open_writer_demo(&ctx, crate::ui::ownwrite::demo::sample(true), false);
            let mut sp = SoftPainter::new();
            let mut last = None;
            for i in 0..6 {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(wd, ht))), time: Some(0.05 * i as f64), focused: true, ..Default::default() };
                let mut o = ctx.run_ui(raw, |ui| app.frame_ui(ui));
                let prims = ctx.tessellate(std::mem::take(&mut o.shapes), o.pixels_per_point);
                sp.paint(wd as usize, ht as usize, Color32::WHITE, &prims, o.pixels_per_point, &mut o.textures_delta);
                last = Some(());
            }
            assert!(last.is_some());
            let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| *p).collect();
            image::RgbaImage::from_raw(wd as u32, ht as u32, flat).unwrap().save(format!("{out}/{name}.png")).unwrap();
        }
    }
}
