//! Audio und Video im Dokument: Art und Medientyp bestimmen, Dauer aus der Datei lesen (WAV, MP3, MP4/M4A/MOV,
//! Ogg Vorbis/Opus) und das Platzhalterbild zeichnen. Abgespielt wird über die Plattform (siehe Oberfläche).

use serde::{Deserialize, Serialize};

/// Art des Mediums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    #[default]
    Audio,
    Video,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Audio => "Audio",
            MediaKind::Video => "Video",
        }
    }
}

/// Eigenschaften eines Medienrahmens (Wiedergabe-Voreinstellungen werden im Dokument gespeichert).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaOpts {
    /// Beim Öffnen/Anzeigen automatisch abspielen (nur Web-Export).
    pub autoplay: bool,
    /// Wiederholen.
    pub repeat: bool,
    /// Lautstärke 0..1.
    pub volume: f32,
    /// Bedienleiste im Web-Export zeigen.
    pub controls: bool,
}

impl Default for MediaOpts {
    fn default() -> Self {
        MediaOpts { autoplay: false, repeat: false, volume: 1.0, controls: true }
    }
}

/// Endungen: (Endung, Art, Medientyp).
const TYPES: [(&str, MediaKind, &str); 20] = [
    ("mp3", MediaKind::Audio, "audio/mpeg"),
    ("wav", MediaKind::Audio, "audio/wav"),
    ("ogg", MediaKind::Audio, "audio/ogg"),
    ("oga", MediaKind::Audio, "audio/ogg"),
    ("opus", MediaKind::Audio, "audio/ogg"),
    ("flac", MediaKind::Audio, "audio/flac"),
    ("m4a", MediaKind::Audio, "audio/mp4"),
    ("aac", MediaKind::Audio, "audio/aac"),
    ("mid", MediaKind::Audio, "audio/midi"),
    ("weba", MediaKind::Audio, "audio/webm"),
    ("mp4", MediaKind::Video, "video/mp4"),
    ("m4v", MediaKind::Video, "video/mp4"),
    ("mov", MediaKind::Video, "video/quicktime"),
    ("webm", MediaKind::Video, "video/webm"),
    ("ogv", MediaKind::Video, "video/ogg"),
    ("mkv", MediaKind::Video, "video/x-matroska"),
    ("avi", MediaKind::Video, "video/x-msvideo"),
    ("mpg", MediaKind::Video, "video/mpeg"),
    ("mpeg", MediaKind::Video, "video/mpeg"),
    ("3gp", MediaKind::Video, "video/3gpp"),
];

/// Endungen, die der Auswahldialog anbietet.
pub fn extensions(kind: MediaKind) -> Vec<&'static str> {
    TYPES.iter().filter(|t| t.1 == kind).map(|t| t.0).collect()
}

fn ext_of(name: &str) -> String {
    let n = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let n = n.split(['?', '#']).next().unwrap_or(n);
    n.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Endung eines Dateinamens (klein, ohne Punkt; Vorgabe `bin`).
pub fn ext_of_name(name: &str) -> String {
    let e = ext_of(name);
    if e.is_empty() || e.len() > 5 || !e.bytes().all(|b| b.is_ascii_alphanumeric()) {
        "bin".into()
    } else {
        e
    }
}

/// Art nach Dateiname (`None` = kein bekanntes Medium).
pub fn kind_of(name: &str) -> Option<MediaKind> {
    let e = ext_of(name);
    TYPES.iter().find(|t| t.0 == e).map(|t| t.1)
}

/// Medientyp nach Dateiname (Vorgabe `application/octet-stream`).
pub fn mime_of(name: &str) -> &'static str {
    let e = ext_of(name);
    TYPES.iter().find(|t| t.0 == e).map(|t| t.2).unwrap_or("application/octet-stream")
}

/// Passende Endung zu einem Medientyp (für Dateien aus ODT/DOCX).
pub fn ext_for_mime(mime: &str) -> &'static str {
    let m = mime.trim().to_ascii_lowercase();
    TYPES.iter().find(|t| t.2 == m).map(|t| t.0).unwrap_or("bin")
}

/// Art anhand der Anfangsbytes, wenn der Name nichts verrät (Audio bei MP3/WAV/Ogg, Video bei MP4-Familie mit `vide`).
pub fn sniff_kind(b: &[u8]) -> Option<MediaKind> {
    if b.len() < 12 {
        return None;
    }
    if &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" || &b[0..3] == b"ID3" || &b[0..4] == b"OggS" || &b[0..4] == b"fLaC" || (b[0] == 0xFF && b[1] & 0xE0 == 0xE0) {
        return Some(MediaKind::Audio);
    }
    if &b[4..8] == b"ftyp" {
        let brand = &b[8..12];
        return Some(if brand == b"M4A " || brand == b"M4B " { MediaKind::Audio } else { MediaKind::Video });
    }
    if &b[0..4] == b"RIFF" && &b[8..12] == b"AVI " || b[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Some(MediaKind::Video);
    }
    None
}

fn u32le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u32be(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u64be(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

fn wav_duration(b: &[u8]) -> Option<f32> {
    if b.get(0..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut i, mut rate, mut data) = (12usize, 0u32, None);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32le(b, i + 4)? as usize;
        if id == b"fmt " {
            rate = u32le(b, i + 12)?; // Byterate
        } else if id == b"data" {
            data = Some(n.min(b.len().saturating_sub(i + 8)));
            break;
        }
        i = i.checked_add(8)?.checked_add(n)?.checked_add(n & 1)?;
    }
    if rate == 0 {
        return None;
    }
    Some(data? as f32 / rate as f32)
}

fn mp3_duration(b: &[u8]) -> Option<f32> {
    let mut i = 0usize;
    if b.get(0..3)? == b"ID3" {
        let s = b.get(6..10)?;
        i = 10 + (((s[0] & 0x7F) as usize) << 21 | ((s[1] & 0x7F) as usize) << 14 | ((s[2] & 0x7F) as usize) << 7 | (s[3] & 0x7F) as usize);
    }
    // erstes gültiges Rahmenkopf-Byte suchen
    let end = b.len().min(i.saturating_add(1 << 16));
    while i + 4 <= end {
        if b[i] == 0xFF && b[i + 1] & 0xE0 == 0xE0 {
            let h = u32be(b, i)?;
            let ver = (h >> 19) & 3; // 3 = MPEG1, 2 = MPEG2, 0 = 2.5
            let layer = (h >> 17) & 3; // 1 = III
            let br = ((h >> 12) & 15) as usize;
            let sr = ((h >> 10) & 3) as usize;
            if ver != 1 && layer != 0 && br != 0 && br != 15 && sr != 3 {
                const BR1: [[u32; 15]; 3] = [
                    [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
                    [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
                    [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
                ];
                const BR2: [[u32; 15]; 2] = [[0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256], [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]];
                let mpeg1 = ver == 3;
                let kbps = if mpeg1 { BR1[(3 - layer) as usize % 3][br] } else { BR2[if layer == 3 { 0 } else { 1 }][br] };
                let rates: [u32; 3] = match ver {
                    3 => [44100, 48000, 32000],
                    2 => [22050, 24000, 16000],
                    _ => [11025, 12000, 8000],
                };
                let rate = rates[sr];
                // Xing/Info: Anzahl der Rahmen
                let spf = if layer == 3 { 384 } else if layer == 2 || mpeg1 { 1152 } else { 576 };
                let side = if mpeg1 { if (h >> 6) & 3 == 3 { 17 } else { 32 } } else if (h >> 6) & 3 == 3 { 9 } else { 17 };
                if let Some(tag) = b.get(i + 4 + side..i + 8 + side) {
                    if tag == b"Xing" || tag == b"Info" {
                        let flags = u32be(b, i + 8 + side)?;
                        if flags & 1 != 0 {
                            let frames = u32be(b, i + 12 + side)? as f32;
                            return Some(frames * spf as f32 / rate as f32);
                        }
                    }
                }
                if kbps == 0 {
                    return None;
                }
                let audio = b.len().saturating_sub(i) as f32;
                return Some(audio * 8.0 / (kbps as f32 * 1000.0));
            }
        }
        i += 1;
    }
    None
}

/// Dauer aus `moov/mvhd` (MP4, M4A, MOV).
fn mp4_duration(b: &[u8]) -> Option<f32> {
    fn walk(b: &[u8], mut i: usize, end: usize, depth: u8) -> Option<f32> {
        while i + 8 <= end.min(b.len()) {
            let mut size = u32be(b, i)? as u64;
            let ty = b.get(i + 4..i + 8)?;
            let mut hdr = 8usize;
            if size == 1 {
                size = u64be(b, i + 8)?;
                hdr = 16;
            } else if size == 0 {
                size = (end - i) as u64;
            }
            if size < hdr as u64 {
                return None;
            }
            let next = i.checked_add(size as usize)?;
            if ty == b"moov" && depth < 3 {
                if let Some(d) = walk(b, i + hdr, next, depth + 1) {
                    return Some(d);
                }
            } else if ty == b"mvhd" {
                let ver = *b.get(i + hdr)?;
                let (ts, dur) = if ver == 1 { (u32be(b, i + hdr + 20)?, u64be(b, i + hdr + 24)? as f64) } else { (u32be(b, i + hdr + 12)?, u32be(b, i + hdr + 16)? as f64) };
                if ts == 0 {
                    return None;
                }
                return Some((dur / ts as f64) as f32);
            }
            i = next;
        }
        None
    }
    if b.get(4..8)? != b"ftyp" && b.get(4..8)? != b"moov" && b.get(4..8)? != b"free" && b.get(4..8)? != b"wide" {
        return None;
    }
    walk(b, 0, b.len(), 0)
}

fn ogg_duration(b: &[u8]) -> Option<f32> {
    if b.get(0..4)? != b"OggS" {
        return None;
    }
    // Abtastrate aus dem ersten Paket (Vorbis: 1 + "vorbis" + Version(4) + Kanäle(1) + Rate(4); Opus: 48000)
    let nseg = *b.get(26)? as usize;
    let p = 27 + nseg;
    let rate = if b.get(p..p + 7)? == b"\x01vorbis" { u32le(b, p + 12)? } else if b.get(p..p + 8)? == b"OpusHead" { 48000 } else { return None };
    if rate == 0 {
        return None;
    }
    // letzte Seite suchen
    let tail = b.len().saturating_sub(65536);
    let mut last = None;
    let mut i = tail;
    while i + 14 <= b.len() {
        if &b[i..i + 4] == b"OggS" {
            last = Some(i);
        }
        i += 1;
    }
    let i = last?;
    let gp = u64::from_le_bytes(b.get(i + 6..i + 14)?.try_into().ok()?);
    if gp == u64::MAX {
        return None;
    }
    Some(gp as f32 / rate as f32)
}

/// Dauer in Sekunden, wenn die Datei sie verrät.
pub fn duration(b: &[u8]) -> Option<f32> {
    let d = wav_duration(b).or_else(|| ogg_duration(b)).or_else(|| mp4_duration(b)).or_else(|| mp3_duration(b))?;
    if d.is_finite() && d > 0.0 && d < 360_000.0 {
        Some(d)
    } else {
        None
    }
}

/// Neuer Medienrahmen. `file` = Schlüssel im Dateispeicher (leer bei Verknüpfung), `src` = Pfad/Adresse der
/// verknüpften Datei, `bytes` = Inhalt (für Dauer und Medientyp).
pub fn frame(kind: MediaKind, file: &str, src: &str, name: &str, bytes: Option<&[u8]>) -> super::model::Frame {
    use super::model::{Frame, FrameKind};
    use super::props::Anchor;
    let key = if file.is_empty() { src } else { file };
    let mut mime = mime_of(if name.is_empty() { key } else { name }).to_string();
    if mime == "application/octet-stream" {
        mime = if kind == MediaKind::Video { "video/mp4" } else { "audio/mpeg" }.into();
    }
    let dur = bytes.and_then(duration).unwrap_or(0.0);
    let (w, h) = if kind == MediaKind::Video { (320.0, 180.0) } else { (260.0, 44.0) };
    let name = if name.is_empty() { base_name(key) } else { name.to_string() };
    Frame { kind: FrameKind::Media { kind, file: file.into(), src: src.into(), name: name.clone(), mime, dur, opts: MediaOpts::default() }, w, h, anchor: Anchor::AsChar, alt: name, ..Default::default() }
}

/// Dauer als „m:ss“ bzw. „h:mm:ss“.
pub fn time_text(sec: f32) -> String {
    let s = if sec.is_finite() { sec.max(0.0).round() as u64 } else { 0 };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Dateiname ohne Verzeichnis.
pub fn base_name(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(secs: u32) -> Vec<u8> {
        let rate = 8000u32;
        let n = rate * secs;
        let mut v = b"RIFF".to_vec();
        v.extend((36 + n).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(8u16.to_le_bytes());
        v.extend(b"data");
        v.extend(n.to_le_bytes());
        v.extend(vec![128u8; n as usize]);
        v
    }

    #[test]
    fn wav_dauer_wird_gelesen() {
        assert_eq!(duration(&wav(3)).map(|d| d.round() as u32), Some(3));
        assert_eq!(sniff_kind(&wav(1)), Some(MediaKind::Audio));
    }

    #[test]
    fn mp4_dauer_aus_mvhd() {
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&5000u32.to_be_bytes());
        let mut moov = Vec::new();
        moov.extend(((8 + 8 + mvhd.len()) as u32).to_be_bytes());
        moov.extend(b"moov");
        moov.extend(((8 + mvhd.len()) as u32).to_be_bytes());
        moov.extend(b"mvhd");
        moov.extend(&mvhd);
        let mut f = Vec::new();
        f.extend(16u32.to_be_bytes());
        f.extend(b"ftypisom\0\0\0\0");
        f.extend(&moov);
        assert_eq!(duration(&f).map(|d| d.round() as u32), Some(5));
        assert_eq!(sniff_kind(&f), Some(MediaKind::Video));
    }

    #[test]
    fn unsinnige_daten_stuerzen_nicht_ab() {
        for n in 0..64usize {
            let junk: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let _ = duration(&junk);
            let _ = sniff_kind(&junk);
        }
        let mut f = b"RIFF\xff\xff\xff\xffWAVEdata\xff\xff\xff\xff".to_vec();
        f.extend([0u8; 4]);
        let _ = duration(&f);
        let _ = duration(b"OggS\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xff");
    }

    #[test]
    fn art_und_typ_nach_name() {
        assert_eq!(kind_of("Lied.MP3"), Some(MediaKind::Audio));
        assert_eq!(kind_of("a/b/film.mp4"), Some(MediaKind::Video));
        assert_eq!(kind_of("bild.png"), None);
        assert_eq!(mime_of("x.webm"), "video/webm");
        assert_eq!(ext_for_mime("audio/mpeg"), "mp3");
        assert_eq!(time_text(75.0), "1:15");
        assert_eq!(time_text(3725.0), "1:02:05");
    }
}
