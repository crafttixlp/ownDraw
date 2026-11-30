//! Mitgelieferte Vektor-Cliparts (selbst gezeichnet): neun Themen mit je 8–12 Motiven.
//!
//! Jedes Motiv besteht aus Teilen (Füllfarbe, Linienfarbe, Pfad) im Raum 0–100 × 0–100. Pfadschreibweise:
//! `M x y`, `L x y`, `Q cx cy x y`, `C c1x c1y c2x c2y x y`, `Z`, `O mx my rx ry` (Ellipse), `R x y b h` (Rechteck),
//! `P x y x y …` (geschlossenes Vieleck), `T x y x y …` (offener Linienzug). Farben als 0xRRGGBB, 0 = keine.

use crate::canvas::VOp;
use tiny_skia::{Path, PathBuilder, Rect as SkRect, Transform};

/// Ein Teil eines Motivs.
pub struct Part {
    pub fill: u32,
    pub stroke: u32,
    pub d: &'static str,
}

/// Ein Motiv.
pub struct Motif {
    pub name: &'static str,
    pub parts: &'static [Part],
}

/// Ein Thema.
pub struct Theme {
    pub name: &'static str,
    pub motifs: &'static [Motif],
}

const fn p(fill: u32, stroke: u32, d: &'static str) -> Part {
    Part { fill, stroke, d }
}

macro_rules! m {
    ($name:literal, [$( ($f:expr, $s:expr, $d:literal) ),* $(,)?]) => {
        Motif { name: $name, parts: &[ $( p($f, $s, $d) ),* ] }
    };
}

const K: u32 = 0x222222;
const W: u32 = 0xFFFFFF;
const BLUE: u32 = 0x2563EB;
const LBLUE: u32 = 0x9EC5F8;
const RED: u32 = 0xDC2626;
const GREEN: u32 = 0x16A34A;
const LGREEN: u32 = 0x86D18C;
const YEL: u32 = 0xFACC15;
const ORA: u32 = 0xF97316;
const BRN: u32 = 0x8B5A2B;
const GRY: u32 = 0x9CA3AF;
const DGRY: u32 = 0x4B5563;
const SKIN: u32 = 0xF2C9A0;
const PUR: u32 = 0x7C3AED;

pub const THEMES: &[Theme] = &[
    Theme { name: "Hintergründe", motifs: &[
        m!("Himmel", [(LBLUE, 0, "R 0 0 100 100"), (W, 0, "O 30 35 14 8 O 42 32 12 9 O 55 36 14 7"), (W, 0, "O 70 62 12 6 O 80 60 10 7")]),
        m!("Sonnenuntergang", [(ORA, 0, "R 0 0 100 100"), (YEL, 0, "O 50 70 22 22"), (0x7C2D12, 0, "R 0 70 100 30")]),
        m!("Wiese", [(LBLUE, 0, "R 0 0 100 60"), (GREEN, 0, "R 0 60 100 40"), (YEL, 0, "O 15 25 8 8")]),
        m!("Schachbrett", [(W, 0, "R 0 0 100 100"), (K, 0, "R 0 0 25 25 R 50 0 25 25 R 25 25 25 25 R 75 25 25 25 R 0 50 25 25 R 50 50 25 25 R 25 75 25 25 R 75 75 25 25")]),
        m!("Streifen", [(W, 0, "R 0 0 100 100"), (BLUE, 0, "R 0 0 100 14 R 0 29 100 14 R 0 57 100 14 R 0 86 100 14")]),
        m!("Punkte", [(0xFEF3C7, 0, "R 0 0 100 100"), (ORA, 0, "O 20 20 7 7 O 60 20 7 7 O 40 50 7 7 O 80 50 7 7 O 20 80 7 7 O 60 80 7 7")]),
        m!("Wellen", [(LBLUE, 0, "R 0 0 100 100"), (0, BLUE, "M 0 25 Q 12 10 25 25 T 25 25 Q 37 40 50 25 Q 62 10 75 25 Q 87 40 100 25"), (0, BLUE, "M 0 55 Q 12 40 25 55 Q 37 70 50 55 Q 62 40 75 55 Q 87 70 100 55"), (0, BLUE, "M 0 85 Q 12 70 25 85 Q 37 100 50 85 Q 62 70 75 85 Q 87 100 100 85")]),
        m!("Raster", [(W, 0, "R 0 0 100 100"), (0, GRY, "T 0 25 100 25 M 0 50 L 100 50 M 0 75 L 100 75 M 25 0 L 25 100 M 50 0 L 50 100 M 75 0 L 75 100")]),
        m!("Nachthimmel", [(0x1E1B4B, 0, "R 0 0 100 100"), (YEL, 0, "P 50 12 54 24 66 24 56 31 60 43 50 36 40 43 44 31 34 24 46 24 P 20 60 22 66 28 66 23 70 25 76 20 72 15 76 17 70 12 66 18 66"), (W, 0, "O 80 20 2 2 O 85 70 2 2 O 65 80 2 2 O 15 30 2 2")]),
        m!("Linienpapier", [(0xFFFBEB, 0, "R 0 0 100 100"), (0, LBLUE, "M 0 20 L 100 20 M 0 40 L 100 40 M 0 60 L 100 60 M 0 80 L 100 80"), (0, RED, "M 14 0 L 14 100")]),
        m!("Rautenmuster", [(0xEDE9FE, 0, "R 0 0 100 100"), (PUR, 0, "P 25 0 50 25 25 50 0 25 P 75 50 100 75 75 100 50 75 P 75 0 100 25 75 50 50 25 P 25 50 50 75 25 100 0 75")]),
    ]},
    Theme { name: "Aufzählungszeichen", motifs: &[
        m!("Punkt", [(BLUE, 0, "O 50 50 30 30")]),
        m!("Quadrat", [(BLUE, 0, "R 20 20 60 60")]),
        m!("Raute", [(ORA, 0, "P 50 10 90 50 50 90 10 50")]),
        m!("Pfeil", [(GREEN, 0, "P 10 38 55 38 55 15 92 50 55 85 55 62 10 62")]),
        m!("Haken", [(0, GREEN, "T 15 55 40 80 85 20")]),
        m!("Stern", [(YEL, K, "P 50 8 61 38 93 38 67 57 77 88 50 69 23 88 33 57 7 38 39 38")]),
        m!("Herz", [(RED, 0, "M 50 88 C 10 60 5 35 25 22 C 40 14 50 25 50 32 C 50 25 60 14 75 22 C 95 35 90 60 50 88 Z")]),
        m!("Ring", [(0, BLUE, "O 50 50 30 30")]),
        m!("Dreieck", [(PUR, 0, "P 25 15 85 50 25 85")]),
        m!("Plus", [(RED, 0, "P 38 10 62 10 62 38 90 38 90 62 62 62 62 90 38 90 38 62 10 62 10 38 38 38")]),
        m!("Blume", [(ORA, 0, "O 50 28 14 14 O 50 72 14 14 O 28 50 14 14 O 72 50 14 14"), (YEL, 0, "O 50 50 12 12")]),
        m!("Doppelpfeil", [(BLUE, 0, "P 10 20 45 50 10 80"), (BLUE, 0, "P 50 20 85 50 50 80")]),
    ]},
    Theme { name: "Personen", motifs: &[
        m!("Strichmännchen", [(0, K, "O 50 18 10 10 M 50 28 L 50 62 M 50 38 L 28 52 M 50 38 L 72 52 M 50 62 L 32 90 M 50 62 L 68 90")]),
        m!("Person", [(BLUE, 0, "O 50 25 15 15"), (BLUE, 0, "M 20 90 C 20 55 80 55 80 90 Z")]),
        m!("Gruppe", [(GRY, 0, "O 25 35 10 10 M 8 85 C 8 55 42 55 42 85 Z"), (GRY, 0, "O 75 35 10 10 M 58 85 C 58 55 92 55 92 85 Z"), (BLUE, 0, "O 50 28 13 13 M 30 90 C 30 55 70 55 70 90 Z")]),
        m!("Kind", [(SKIN, K, "O 50 30 16 16"), (RED, 0, "P 36 50 64 50 70 85 30 85"), (BRN, 0, "M 34 26 C 38 8 62 8 66 26 C 58 18 42 18 34 26 Z")]),
        m!("Frau", [(SKIN, 0, "O 50 20 12 13"), (BRN, 0, "M 36 20 C 36 2 64 2 64 20 L 66 45 L 34 45 Z"), (PUR, 0, "P 42 35 58 35 62 55 80 90 20 90 38 55")]),
        m!("Mann", [(SKIN, 0, "O 50 20 12 13"), (K, 0, "M 38 16 C 40 4 60 4 62 16 C 55 10 45 10 38 16 Z"), (DGRY, 0, "P 36 36 64 36 72 90 28 90"), (RED, 0, "P 47 36 53 36 55 60 50 66 45 60")]),
        m!("Läufer", [(BLUE, 0, "O 55 15 9 9"), (0, BLUE, "M 52 28 L 45 55 L 28 70 M 45 55 L 62 68 L 60 90 M 52 28 L 75 38 M 52 28 L 32 36")]),
        m!("Winkende Person", [(SKIN, K, "O 50 25 14 14"), (GREEN, 0, "M 25 90 C 25 55 75 55 75 90 Z"), (0, K, "M 70 60 L 88 35")]),
        m!("Ärztin", [(SKIN, 0, "O 50 22 13 13"), (W, K, "M 22 92 C 22 50 78 50 78 92 Z"), (RED, 0, "P 46 62 54 62 54 70 62 70 62 78 54 78 54 86 46 86 46 78 38 78 38 70 46 70")]),
        m!("Bürokraft", [(SKIN, 0, "O 40 25 12 12"), (BLUE, 0, "M 22 70 C 22 42 58 42 58 70 Z"), (BRN, 0, "R 10 70 80 8 R 14 78 6 18 R 80 78 6 18"), (GRY, K, "R 60 52 28 18")]),
    ]},
    Theme { name: "Umwelt", motifs: &[
        m!("Laubbaum", [(BRN, 0, "R 44 55 12 40"), (GREEN, 0, "O 50 35 30 28 O 32 45 18 16 O 68 45 18 16")]),
        m!("Tanne", [(BRN, 0, "R 45 78 10 18"), (GREEN, 0, "P 50 5 75 38 62 38 82 62 66 62 90 82 10 82 34 62 18 62 38 38 25 38")]),
        m!("Blume", [(LGREEN, 0, "R 48 50 4 46"), (RED, 0, "O 50 22 11 11 O 50 46 11 11 O 38 34 11 11 O 62 34 11 11"), (YEL, 0, "O 50 34 9 9")]),
        m!("Sonne", [(YEL, 0, "O 50 50 22 22"), (YEL, 0, "P 46 4 54 4 50 22 P 46 96 54 96 50 78 P 4 46 4 54 22 50 P 96 46 96 54 78 50")]),
        m!("Wolke", [(LBLUE, 0, "O 35 55 20 18 O 55 42 22 22 O 72 58 18 16 R 35 58 40 15")]),
        m!("Regen", [(GRY, 0, "O 35 35 20 16 O 55 28 22 20 O 72 38 18 14 R 35 38 40 12"), (0, BLUE, "M 30 62 L 26 78 M 48 62 L 44 78 M 66 62 L 62 78 M 39 80 L 35 94 M 57 80 L 53 94")]),
        m!("Berge", [(GRY, 0, "P 5 85 35 25 60 85"), (DGRY, 0, "P 40 85 68 35 95 85"), (W, 0, "P 28 40 35 25 42 40 38 36 33 42")]),
        m!("Wasser", [(LBLUE, 0, "R 0 40 100 60"), (0, BLUE, "M 0 52 Q 12 42 25 52 Q 37 62 50 52 Q 62 42 75 52 Q 87 62 100 52 M 0 72 Q 12 62 25 72 Q 37 82 50 72 Q 62 62 75 72 Q 87 82 100 72")]),
        m!("Blatt", [(GREEN, 0, "M 15 85 C 10 30 50 10 90 12 C 92 55 60 90 15 85 Z"), (0, W, "M 18 82 L 70 30")]),
        m!("Mond", [(YEL, 0, "M 62 10 C 25 15 15 60 45 85 C 20 60 40 25 62 10 Z"), (YEL, 0, "M 62 10 C 90 35 85 75 45 85 C 65 65 70 35 62 10 Z")]),
        m!("Schneeflocke", [(0, LBLUE, "M 50 8 L 50 92 M 14 29 L 86 71 M 14 71 L 86 29 M 42 14 L 50 22 L 58 14 M 42 86 L 50 78 L 58 86")]),
        m!("Erde", [(BLUE, 0, "O 50 50 38 38"), (GREEN, 0, "M 28 30 C 45 22 50 38 42 46 C 34 52 22 48 28 30 Z M 58 52 C 72 46 78 62 66 74 C 56 70 52 60 58 52 Z")]),
    ]},
    Theme { name: "Finanzen", motifs: &[
        m!("Münze", [(YEL, 0xB45309, "O 50 50 36 36"), (0, 0xB45309, "O 50 50 26 26"), (0xB45309, 0, "R 46 32 8 36")]),
        m!("Geldschein", [(LGREEN, GREEN, "R 8 28 84 44"), (0, GREEN, "O 50 50 12 12"), (GREEN, 0, "O 20 50 4 4 O 80 50 4 4")]),
        m!("Sparschwein", [(0xF9A8D4, 0, "O 48 55 34 26"), (0xF9A8D4, 0, "P 70 38 82 28 80 46"), (K, 0, "O 66 50 3 3 R 28 78 8 14 R 58 78 8 14"), (K, 0, "R 42 30 16 4")]),
        m!("Säulendiagramm", [(BLUE, 0, "R 12 55 16 35 R 42 30 16 60 R 72 12 16 78"), (0, K, "T 6 6 6 92 94 92")]),
        m!("Taschenrechner", [(DGRY, 0, "R 22 8 56 84"), (LBLUE, 0, "R 28 14 44 18"), (W, 0, "R 28 40 12 10 R 44 40 12 10 R 60 40 12 10 R 28 56 12 10 R 44 56 12 10 R 60 56 12 10 R 28 72 12 10 R 44 72 12 10"), (ORA, 0, "R 60 72 12 10")]),
        m!("Kreditkarte", [(BLUE, 0, "R 6 22 88 56"), (K, 0, "R 6 34 88 10"), (YEL, 0, "R 14 58 18 12")]),
        m!("Waage", [(0, K, "M 50 15 L 50 85 M 25 85 L 75 85 M 18 28 L 82 28 M 18 28 L 8 52 L 28 52 Z M 82 28 L 72 52 L 92 52 Z")]),
        m!("Tresor", [(GRY, K, "R 12 12 76 76"), (DGRY, 0, "R 20 20 60 60"), (YEL, K, "O 50 50 16 16"), (K, 0, "R 48 38 4 24")]),
        m!("Kursverlauf", [(0, K, "T 6 6 6 92 94 92"), (0, GREEN, "T 12 78 32 55 50 66 72 30 90 18"), (GREEN, 0, "P 90 18 80 20 88 28")]),
        m!("Geldsack", [(BRN, 0, "M 38 22 L 62 22 L 56 34 C 90 52 85 92 50 92 C 15 92 10 52 44 34 Z"), (GRY, 0, "R 38 18 24 8"), (YEL, 0, "R 46 54 8 24")]),
        m!("Prozent", [(0, RED, "M 78 18 L 22 82"), (RED, 0, "O 28 28 12 12 O 72 72 12 12")]),
    ]},
    Theme { name: "Computer", motifs: &[
        m!("Bildschirm", [(DGRY, 0, "R 8 12 84 58"), (LBLUE, 0, "R 14 18 72 46"), (GRY, 0, "R 42 70 16 10 R 28 80 44 6")]),
        m!("Laptop", [(DGRY, 0, "R 18 18 64 44"), (LBLUE, 0, "R 23 23 54 34"), (GRY, 0, "P 6 70 94 70 86 80 14 80")]),
        m!("Maus", [(W, K, "M 50 10 C 82 10 82 52 82 62 C 82 92 18 92 18 62 C 18 52 18 10 50 10 Z"), (0, K, "M 50 10 L 50 40 M 18 40 L 82 40")]),
        m!("Tastatur", [(GRY, K, "R 6 28 88 44"), (W, 0, "R 12 34 8 8 R 24 34 8 8 R 36 34 8 8 R 48 34 8 8 R 60 34 8 8 R 72 34 8 8 R 12 46 8 8 R 24 46 8 8 R 36 46 8 8 R 48 46 8 8 R 60 46 8 8 R 72 46 14 8 R 24 58 52 8")]),
        m!("Festplatte", [(GRY, K, "R 10 30 80 40"), (DGRY, 0, "O 30 50 12 12"), (GREEN, 0, "O 78 60 3 3")]),
        m!("Diskette", [(BLUE, K, "R 12 12 76 76"), (GRY, 0, "R 28 12 44 28"), (W, 0, "R 22 52 56 36")]),
        m!("Smartphone", [(K, 0, "R 30 6 40 88"), (LBLUE, 0, "R 34 16 32 64"), (GRY, 0, "O 50 87 4 4")]),
        m!("Drucker", [(GRY, K, "R 10 38 80 34"), (W, K, "R 26 16 48 24 R 28 58 44 30"), (GREEN, 0, "O 78 48 3 3")]),
        m!("Server", [(DGRY, 0, "R 20 10 60 24 R 20 38 60 24 R 20 66 60 24"), (GREEN, 0, "O 30 22 3 3 O 30 50 3 3 O 30 78 3 3"), (GRY, 0, "R 46 20 28 4 R 46 48 28 4 R 46 76 28 4")]),
        m!("Cloud", [(LBLUE, BLUE, "O 35 58 20 18 O 56 45 22 22 O 74 60 18 16 R 35 60 40 16")]),
        m!("Netzwerk", [(0, K, "M 50 25 L 20 75 M 50 25 L 80 75 M 20 75 L 80 75"), (BLUE, 0, "O 50 22 12 12 O 20 78 12 12 O 80 78 12 12")]),
    ]},
    Theme { name: "Haushalt", motifs: &[
        m!("Haus", [(0xFDE68A, K, "R 20 45 60 45"), (RED, K, "P 10 48 50 12 90 48"), (BRN, 0, "R 42 62 16 28"), (LBLUE, 0, "R 26 56 12 12 R 62 56 12 12")]),
        m!("Tasse", [(W, K, "M 20 28 L 70 28 L 66 78 C 66 86 24 86 24 78 Z"), (0, K, "M 70 38 C 90 36 90 62 68 62"), (BRN, 0, "R 24 28 44 10")]),
        m!("Lampe", [(YEL, K, "P 30 14 70 14 82 52 18 52"), (GRY, 0, "R 46 52 8 30 R 30 82 40 8")]),
        m!("Stuhl", [(BRN, 0, "R 28 10 8 80 R 28 10 40 8 R 28 50 44 8 R 64 50 8 40")]),
        m!("Tisch", [(BRN, 0, "R 10 30 80 10 R 16 40 8 50 R 76 40 8 50")]),
        m!("Bett", [(BRN, 0, "R 8 40 8 46 R 84 52 8 34 R 8 60 84 10"), (W, K, "R 16 44 22 16"), (BLUE, 0, "R 40 48 44 12")]),
        m!("Kochtopf", [(GRY, K, "R 22 36 56 44"), (DGRY, 0, "R 14 40 8 8 R 78 40 8 8 R 18 28 64 8"), (DGRY, 0, "R 46 20 8 8")]),
        m!("Schlüssel", [(YEL, 0xB45309, "O 28 50 18 18"), (K, 0, "O 28 50 7 7"), (YEL, 0xB45309, "R 44 46 46 8 R 70 54 6 12 R 82 54 6 10")]),
        m!("Uhr", [(W, K, "O 50 50 38 38"), (0, K, "M 50 50 L 50 24 M 50 50 L 68 58")]),
        m!("Kühlschrank", [(W, K, "R 26 6 48 88"), (0, K, "M 26 36 L 74 36"), (GRY, 0, "R 32 18 4 12 R 32 44 4 20")]),
        m!("Fenster", [(LBLUE, K, "R 15 12 70 76"), (0, K, "M 50 12 L 50 88 M 15 50 L 85 50")]),
    ]},
    Theme { name: "Transport", motifs: &[
        m!("Auto", [(RED, 0, "M 8 62 L 14 44 L 34 40 L 44 24 L 74 24 L 84 42 L 94 46 L 94 66 Z"), (LBLUE, 0, "P 46 28 72 28 80 42 46 42"), (K, 0, "O 28 68 11 11 O 74 68 11 11"), (GRY, 0, "O 28 68 5 5 O 74 68 5 5")]),
        m!("Bus", [(YEL, K, "R 6 22 88 52"), (LBLUE, 0, "R 12 28 18 18 R 34 28 18 18 R 56 28 18 18 R 78 28 10 18"), (K, 0, "O 26 76 9 9 O 74 76 9 9")]),
        m!("Fahrrad", [(0, K, "O 24 68 18 18 O 76 68 18 18 M 24 68 L 42 40 L 66 40 L 76 68 M 42 40 L 52 68 L 24 68 M 38 32 L 48 32 M 66 40 L 62 28 L 72 28")]),
        m!("Zug", [(BLUE, K, "R 18 12 64 66"), (LBLUE, 0, "R 26 20 48 24"), (YEL, 0, "O 34 62 5 5 O 66 62 5 5"), (K, 0, "R 10 78 80 6")]),
        m!("Flugzeug", [(GRY, K, "M 6 52 L 70 44 C 90 42 96 50 70 56 L 6 60 Z P 38 48 54 14 64 14 56 48 P 38 56 54 90 64 90 56 56 P 6 46 14 34 20 34 18 50")]),
        m!("Schiff", [(RED, K, "P 8 58 92 58 80 80 20 80"), (W, K, "R 32 38 36 20"), (BLUE, 0, "R 44 22 12 16"), (LBLUE, 0, "O 40 48 3 3 O 50 48 3 3 O 60 48 3 3")]),
        m!("Lastwagen", [(ORA, K, "R 6 28 56 46"), (BLUE, K, "P 62 40 82 40 94 56 94 74 62 74"), (K, 0, "O 24 76 9 9 O 78 76 9 9")]),
        m!("Rakete", [(W, K, "M 50 6 C 72 24 72 58 66 72 L 34 72 C 28 58 28 24 50 6 Z"), (RED, 0, "P 34 56 18 78 34 72 P 66 56 82 78 66 72"), (LBLUE, K, "O 50 38 9 9"), (ORA, 0, "P 42 74 58 74 50 96")]),
        m!("Ampel", [(DGRY, 0, "R 34 6 32 76 R 46 82 8 14"), (RED, 0, "O 50 22 9 9"), (YEL, 0, "O 50 44 9 9"), (GREEN, 0, "O 50 66 9 9")]),
        m!("Anker", [(0, DGRY, "O 50 16 8 8 M 50 24 L 50 86 M 36 38 L 64 38 M 18 62 C 20 84 80 84 82 62"), (DGRY, 0, "P 10 66 24 56 24 72 P 90 66 76 56 76 72")]),
        m!("Verkehrsschild", [(RED, 0, "O 50 50 40 40"), (W, 0, "O 50 50 30 30"), (K, 0, "R 38 44 24 12")]),
    ]},
    Theme { name: "Schule", motifs: &[
        m!("Buch", [(BLUE, K, "R 14 12 72 76"), (W, 0, "R 20 18 62 64"), (0, GRY, "M 28 32 L 74 32 M 28 44 L 74 44 M 28 56 L 74 56 M 28 68 L 60 68")]),
        m!("Bleistift", [(YEL, K, "P 66 8 82 24 30 76 14 60"), (SKIN, K, "P 14 60 30 76 8 92"), (K, 0, "P 8 92 12 80 20 88"), (PUR, 0, "P 66 8 82 24 76 30 60 14")]),
        m!("Lineal", [(YEL, K, "R 6 34 88 30"), (0, K, "M 16 34 L 16 48 M 28 34 L 28 44 M 40 34 L 40 48 M 52 34 L 52 44 M 64 34 L 64 48 M 76 34 L 76 44 M 88 34 L 88 48")]),
        m!("Tafel", [(0x14532D, BRN, "R 8 14 84 58"), (W, 0, "R 18 26 36 4 R 18 38 50 4 R 18 50 28 4"), (GRY, 0, "R 8 76 84 6")]),
        m!("Globus", [(LBLUE, K, "O 50 44 32 32"), (GREEN, 0, "M 34 30 C 46 24 50 36 42 44 C 34 48 26 42 34 30 Z M 56 48 C 68 44 72 58 62 66 C 54 62 50 54 56 48 Z"), (DGRY, 0, "R 46 76 8 8 R 32 84 36 6")]),
        m!("Urkunde", [(0xFEF3C7, K, "R 10 18 80 54"), (0, ORA, "M 20 32 L 80 32 M 20 44 L 80 44 M 20 56 L 56 56"), (RED, 0, "O 74 66 10 10 P 66 74 62 94 74 86 86 94 82 74")]),
        m!("Glocke", [(YEL, 0xB45309, "M 50 10 C 76 10 78 50 84 70 L 16 70 C 22 50 24 10 50 10 Z"), (0xB45309, 0, "O 50 80 8 8")]),
        m!("Lupe", [(LBLUE, K, "O 40 40 28 28"), (BRN, 0, "P 58 62 66 54 92 80 84 88")]),
        m!("Zirkel", [(0, DGRY, "M 50 10 L 24 90 M 50 10 L 76 90 M 34 60 L 66 60"), (DGRY, 0, "O 50 12 6 6"), (RED, 0, "P 76 90 72 98 80 92")]),
        m!("Reagenzglas", [(LBLUE, K, "M 36 10 L 64 10 L 64 66 C 64 94 36 94 36 66 Z"), (GREEN, 0, "M 36 56 L 64 56 L 64 66 C 64 94 36 94 36 66 Z")]),
        m!("ABC", [(BLUE, 0, "R 8 20 84 60"), (W, 0, "P 14 70 24 30 34 70 29 70 27 62 21 62 19 70 P 40 30 52 30 56 36 52 48 56 54 52 70 40 70"), (W, 0, "M 62 36 C 62 28 80 28 80 36 L 80 38 L 70 38 Z")]),
    ]},
];

/// Kennung eines Motivs („Thema/Name“).
pub fn id_of(theme: &Theme, m: &Motif) -> String {
    format!("{}/{}", theme.name, m.name)
}

/// Motiv zu einer Kennung.
pub fn find(id: &str) -> Option<(&'static Theme, &'static Motif)> {
    let (t, n) = id.split_once('/')?;
    let th = THEMES.iter().find(|x| x.name == t)?;
    th.motifs.iter().find(|m| m.name == n).map(|m| (th, m))
}

fn nums(toks: &[&str], i: &mut usize, n: usize) -> Option<Vec<f32>> {
    let mut v = Vec::with_capacity(n);
    for k in 0..n {
        v.push(toks.get(*i + k)?.parse::<f32>().ok()?);
    }
    *i += n;
    Some(v)
}

/// Pfad im Raum 0–100 aus der Schreibweise in der Moduldokumentation.
pub fn parse(d: &str) -> Option<Path> {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let mut pb = PathBuilder::new();
    let mut i = 0;
    let mut last = 'M';
    let mut pts_cmd = false;
    while i < toks.len() {
        let t = toks[i];
        let cmd = if t.len() == 1 && t.chars().all(|c| c.is_ascii_alphabetic()) {
            i += 1;
            t.chars().next()?
        } else {
            if !pts_cmd {
                return None;
            }
            last
        };
        match cmd {
            'M' => {
                let v = nums(&toks, &mut i, 2)?;
                pb.move_to(v[0], v[1]);
            }
            'L' => {
                let v = nums(&toks, &mut i, 2)?;
                pb.line_to(v[0], v[1]);
            }
            'Q' => {
                let v = nums(&toks, &mut i, 4)?;
                pb.quad_to(v[0], v[1], v[2], v[3]);
            }
            'C' => {
                let v = nums(&toks, &mut i, 6)?;
                pb.cubic_to(v[0], v[1], v[2], v[3], v[4], v[5]);
            }
            'Z' => pb.close(),
            'O' => {
                let v = nums(&toks, &mut i, 4)?;
                pb.push_oval(SkRect::from_xywh(v[0] - v[2], v[1] - v[3], v[2] * 2.0, v[3] * 2.0)?);
            }
            'R' => {
                let v = nums(&toks, &mut i, 4)?;
                pb.push_rect(SkRect::from_xywh(v[0], v[1], v[2], v[3])?);
            }
            'P' | 'T' => {
                let mut first = true;
                while i + 1 < toks.len() && toks[i].parse::<f32>().is_ok() {
                    let v = nums(&toks, &mut i, 2)?;
                    if first {
                        pb.move_to(v[0], v[1]);
                        first = false;
                    } else {
                        pb.line_to(v[0], v[1]);
                    }
                }
                if cmd == 'P' {
                    pb.close();
                }
            }
            _ => return None,
        }
        last = cmd;
        pts_cmd = matches!(cmd, 'M' | 'L' | 'Q' | 'C');
        // M gefolgt von Zahlen = weitere Linien
        if cmd == 'M' {
            last = 'L';
        }
    }
    pb.finish()
}

/// Vektor-Befehle des Motivs im Kasten (0,0)–(w,h).
pub fn motif_ops(m: &Motif, w: f32, h: f32) -> Vec<VOp> {
    let (w, h) = (if w.is_finite() { w.max(0.1) } else { 100.0 }, if h.is_finite() { h.max(0.1) } else { 100.0 });
    let t = Transform::from_scale(w / 100.0, h / 100.0);
    let k = (w / 100.0 + h / 100.0) / 2.0;
    let mut ops = Vec::new();
    for part in m.parts {
        let Some(path) = parse(part.d).and_then(|p| p.transform(t)) else { continue };
        if part.fill != 0 {
            ops.push(VOp::Fill(path.clone(), 0xFF00_0000 | part.fill));
        }
        if part.stroke != 0 {
            ops.push(VOp::Stroke { path, color: 0xFF00_0000 | part.stroke, width: (3.0 * k).max(0.5), round_cap: true, dash: None });
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neun_themen_mit_je_acht_bis_zwoelf_motiven() {
        assert_eq!(THEMES.len(), 9);
        for t in THEMES {
            assert!((8..=12).contains(&t.motifs.len()), "{} hat {}", t.name, t.motifs.len());
        }
        let names: Vec<&str> = THEMES.iter().map(|t| t.name).collect();
        for n in ["Hintergründe", "Aufzählungszeichen", "Personen", "Umwelt", "Finanzen", "Computer", "Haushalt", "Transport", "Schule"] {
            assert!(names.contains(&n), "{n}");
        }
    }

    #[test]
    fn jedes_motiv_ist_gueltig_und_zeichnet() {
        for t in THEMES {
            let mut ids = Vec::new();
            for m in t.motifs {
                assert!(!m.parts.is_empty(), "{}", m.name);
                for part in m.parts {
                    let p = parse(part.d).unwrap_or_else(|| panic!("{}/{}: {}", t.name, m.name, part.d));
                    let b = p.bounds();
                    assert!(b.left() >= -0.5 && b.top() >= -0.5 && b.right() <= 100.5 && b.bottom() <= 100.5, "{}/{} liegt im Kasten: {b:?}", t.name, m.name);
                    assert!(part.fill != 0 || part.stroke != 0);
                }
                let ops = motif_ops(m, 80.0, 80.0);
                assert!(ops.len() >= m.parts.len(), "{}/{}", t.name, m.name);
                let id = id_of(t, m);
                assert_eq!(find(&id).unwrap().1.name, m.name);
                ids.push(id);
            }
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), t.motifs.len(), "{} eindeutige Namen", t.name);
        }
        assert!(find("x").is_none() && find("Umwelt/gibtesnicht").is_none());
    }

    #[test]
    fn pfadschreibweise() {
        assert!(parse("M 0 0 L 10 10 Z").is_some());
        assert!(parse("P 0 0 10 0 10 10").is_some());
        assert!(parse("O 50 50 10 20").is_some());
        assert!(parse("T 0 0 10 10 20 0").is_some());
        assert!(parse("M 0 0 10 10 20 0").is_some(), "weitere Zahlen nach M = Linien");
        assert!(parse("X 1 2").is_none() && parse("M 1").is_none() && parse("1 2").is_none() && parse("").is_none());
        let ops = motif_ops(&THEMES[1].motifs[0], f32::NAN, 0.0);
        assert!(!ops.is_empty());
    }

    #[test]
    fn sichtbar_gezeichnet() {
        let mut pm = tiny_skia::Pixmap::new(100, 100).unwrap();
        let ops = motif_ops(&THEMES[0].motifs[0], 100.0, 100.0);
        crate::ownwrite::render::raster_ops(&mut pm, &ops, Transform::identity());
        let p = pm.pixel(5, 95).unwrap();
        assert!(p.alpha() == 255 && p.blue() > 200, "Himmel blau");
    }
}
