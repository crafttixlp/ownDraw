//! Verbunddateien (Compound File Binary, „OLE2“) lesen und schreiben: der Container der alten Word-Dateien (.doc) und
//! der kennwortgeschützten Word-Dateien (.docx mit `EncryptionInfo`/`EncryptedPackage`).
//!
//! Lesen: Kopf, FAT über DIFAT, Verzeichnis, Mini-FAT und Mini-Stream; Ströme werden über ihren Pfad („WordDocument“,
//! „\u{6}DataSpaces/Version“) gefunden. Kaputte Ketten (Schleifen, Verweise ins Leere) führen zu Fehlern, nie zu Abstürzen.
//! Schreiben: Version 3 (512-Byte-Sektoren), kleine Ströme im Mini-Stream, DIFAT für große Dateien.

use std::collections::BTreeMap;

const SIG: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;
const FATSECT: u32 = 0xFFFF_FFFD;
const DIFSECT: u32 = 0xFFFF_FFFC;
const NOSTREAM: u32 = 0xFFFF_FFFF;

/// Beginnt die Datei mit der Kennung einer Verbunddatei?
pub fn is_cfb(b: &[u8]) -> bool {
    b.len() >= 512 && b[..8] == SIG
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).unwrap_or(0)
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0)
}

struct Entry {
    name: String,
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u64,
}

/// Geöffnete Verbunddatei.
pub struct Cfb<'a> {
    b: &'a [u8],
    shift: u32,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    ministream: Vec<u8>,
    entries: Vec<Entry>,
    /// Pfad (mit „/“ getrennt) → Index im Verzeichnis.
    paths: BTreeMap<String, usize>,
}

impl<'a> Cfb<'a> {
    pub fn open(b: &'a [u8]) -> Result<Cfb<'a>, String> {
        if !is_cfb(b) {
            return Err("Keine Verbunddatei".into());
        }
        let shift = u16_at(b, 0x1E) as u32;
        if !(7..=16).contains(&shift) {
            return Err("Verbunddatei: ungültige Sektorgröße".into());
        }
        let ss = 1usize << shift;
        let nsect = (b.len().saturating_sub(ss)) / ss + 1;
        // FAT-Sektoren aus DIFAT
        let mut fat_secs: Vec<u32> = Vec::new();
        for i in 0..109 {
            let s = u32_at(b, 0x4C + 4 * i);
            if s != FREE && s != END {
                fat_secs.push(s);
            }
        }
        let mut dif = u32_at(b, 0x44);
        let mut guard = 0;
        while dif != END && dif != FREE && (dif as usize) < nsect && guard < nsect {
            guard += 1;
            let off = (dif as usize + 1) * ss;
            let n = ss / 4;
            for i in 0..n - 1 {
                let s = u32_at(b, off + 4 * i);
                if s != FREE && s != END {
                    fat_secs.push(s);
                }
            }
            dif = u32_at(b, off + 4 * (n - 1));
        }
        let mut fat = Vec::new();
        for s in fat_secs.iter().take(nsect) {
            let off = (*s as usize + 1) * ss;
            for i in 0..ss / 4 {
                fat.push(u32_at(b, off + 4 * i));
            }
        }
        let mut c = Cfb { b, shift, fat, minifat: Vec::new(), ministream: Vec::new(), entries: Vec::new(), paths: BTreeMap::new() };
        let dir = c.chain(u32_at(b, 0x30), None)?;
        for e in dir.chunks_exact(128) {
            let nl = (u16_at(e, 64) as usize).min(64);
            let units: Vec<u16> = (0..nl / 2).map(|i| u16_at(e, 2 * i)).take_while(|&u| u != 0).collect();
            let size = if shift == 9 { u32_at(e, 120) as u64 } else { u32_at(e, 120) as u64 | ((u32_at(e, 124) as u64) << 32) };
            c.entries.push(Entry { name: String::from_utf16_lossy(&units), kind: e[66], left: u32_at(e, 68), right: u32_at(e, 72), child: u32_at(e, 76), start: u32_at(e, 116), size });
        }
        if c.entries.first().map(|e| e.kind) != Some(5) {
            return Err("Verbunddatei: Stammeintrag fehlt".into());
        }
        let mf = c.chain(u32_at(b, 0x3C), None).unwrap_or_default();
        c.minifat = mf.chunks_exact(4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect();
        let (rs, rl) = (c.entries[0].start, c.entries[0].size);
        c.ministream = c.chain(rs, Some(rl)).unwrap_or_default();
        // Baum durchlaufen
        let mut stack: Vec<(u32, String)> = vec![(c.entries[0].child, String::new())];
        let mut seen = vec![false; c.entries.len()];
        while let Some((i, prefix)) = stack.pop() {
            let Some(e) = c.entries.get(i as usize) else { continue };
            if seen[i as usize] {
                continue;
            }
            seen[i as usize] = true;
            let path = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) };
            stack.push((e.left, prefix.clone()));
            stack.push((e.right, prefix.clone()));
            if e.kind == 1 {
                stack.push((e.child, path.clone()));
            }
            c.paths.insert(path, i as usize);
        }
        Ok(c)
    }

    /// Folgt einer Kette der FAT; `len` begrenzt die Länge.
    fn chain(&self, start: u32, len: Option<u64>) -> Result<Vec<u8>, String> {
        let ss = 1usize << self.shift;
        let mut out = Vec::new();
        let mut s = start;
        let mut n = 0usize;
        let max = len.map(|l| l as usize).unwrap_or(usize::MAX);
        while s != END && s != FREE && out.len() < max {
            let off = (s as usize + 1) * ss;
            let Some(chunk) = self.b.get(off..(off + ss).min(self.b.len())) else { return Err("Verbunddatei: Sektor außerhalb der Datei".into()) };
            out.extend_from_slice(chunk);
            n += 1;
            if n > self.fat.len() + 1 {
                return Err("Verbunddatei: Schleife in der FAT".into());
            }
            s = *self.fat.get(s as usize).unwrap_or(&END);
        }
        if let Some(l) = len {
            if (out.len() as u64) < l {
                return Err("Verbunddatei: Strom kürzer als angegeben".into());
            }
            out.truncate(l as usize);
        }
        Ok(out)
    }

    fn mini_chain(&self, start: u32, len: u64) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut s = start;
        let mut n = 0usize;
        while s != END && s != FREE && (out.len() as u64) < len {
            let off = s as usize * 64;
            let Some(chunk) = self.ministream.get(off..(off + 64).min(self.ministream.len())) else { return Err("Verbunddatei: Mini-Sektor außerhalb".into()) };
            out.extend_from_slice(chunk);
            n += 1;
            if n > self.minifat.len() + 1 {
                return Err("Verbunddatei: Schleife in der Mini-FAT".into());
            }
            s = *self.minifat.get(s as usize).unwrap_or(&END);
        }
        if (out.len() as u64) < len {
            return Err("Verbunddatei: Strom kürzer als angegeben".into());
        }
        out.truncate(len as usize);
        Ok(out)
    }

    /// Inhalt eines Stroms (Pfad mit „/“, Groß-/Kleinschreibung egal).
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let i = self.paths.get(path).copied().or_else(|| self.paths.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)).map(|(_, v)| *v))?;
        let e = &self.entries[i];
        if e.kind != 2 {
            return None;
        }
        let cutoff = u32_at(self.b, 0x38).max(1) as u64;
        if e.size < cutoff {
            self.mini_chain(e.start, e.size).ok()
        } else {
            self.chain(e.start, Some(e.size)).ok()
        }
    }

    /// Alle Pfade (Ströme und Speicher).
    pub fn paths(&self) -> Vec<String> {
        self.paths.keys().cloned().collect()
    }
}

// ---------------------------------------------------------------- Schreiben

struct Node {
    name: String,
    kind: u8,
    data: Vec<u8>,
    kids: Vec<usize>,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
}

fn cmp_names(a: &str, b: &str) -> std::cmp::Ordering {
    let (la, lb) = (a.encode_utf16().count(), b.encode_utf16().count());
    la.cmp(&lb).then_with(|| a.to_uppercase().cmp(&b.to_uppercase()))
}

/// Ausgeglichener Binärbaum über die (sortierten) Geschwister; liefert die Wurzel.
fn build_tree(nodes: &mut [Node], ids: &[usize]) -> u32 {
    if ids.is_empty() {
        return NOSTREAM;
    }
    let m = ids.len() / 2;
    let root = ids[m];
    let l = build_tree(nodes, &ids[..m]);
    let r = build_tree(nodes, &ids[m + 1..]);
    nodes[root].left = l;
    nodes[root].right = r;
    root as u32
}

/// Schreibt eine Verbunddatei aus (Pfad, Daten); Zwischenspeicher entstehen von selbst.
pub fn write(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut nodes: Vec<Node> = vec![Node { name: "Root Entry".into(), kind: 5, data: Vec::new(), kids: Vec::new(), left: NOSTREAM, right: NOSTREAM, child: NOSTREAM, start: END }];
    for (path, data) in streams {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let mut cur = 0usize;
        for (k, part) in parts.iter().enumerate() {
            let last = k + 1 == parts.len();
            let name: String = part.chars().take(31).collect();
            let found = nodes[cur].kids.iter().copied().find(|&i| nodes[i].name == name);
            let id = match found {
                Some(i) => i,
                None => {
                    nodes.push(Node { name, kind: if last { 2 } else { 1 }, data: Vec::new(), kids: Vec::new(), left: NOSTREAM, right: NOSTREAM, child: NOSTREAM, start: END });
                    let i = nodes.len() - 1;
                    nodes[cur].kids.push(i);
                    i
                }
            };
            if last {
                nodes[id].data = data.to_vec();
            }
            cur = id;
        }
    }
    for i in 0..nodes.len() {
        let mut kids = nodes[i].kids.clone();
        kids.sort_by(|a, b| cmp_names(&nodes[*a].name, &nodes[*b].name));
        let root = build_tree(&mut nodes, &kids);
        nodes[i].child = root;
    }
    // Mini-Stream
    let mut ministream: Vec<u8> = Vec::new();
    let mut minifat: Vec<u32> = Vec::new();
    for n in nodes.iter_mut().filter(|n| n.kind == 2) {
        if n.data.len() < 4096 {
            if n.data.is_empty() {
                n.start = END;
                continue;
            }
            let first = (ministream.len() / 64) as u32;
            let cnt = n.data.len().div_ceil(64);
            for k in 0..cnt {
                minifat.push(if k + 1 == cnt { END } else { first + k as u32 + 1 });
            }
            ministream.extend_from_slice(&n.data);
            ministream.resize(ministream.len().div_ceil(64) * 64, 0);
            n.start = first;
        }
    }
    // Blöcke in normalen Sektoren: Verzeichnis, Mini-FAT, Mini-Stream, große Ströme
    let sec = |len: usize| len.div_ceil(512);
    let dir_len = nodes.len().div_ceil(4) * 512;
    let mf_bytes: Vec<u8> = minifat.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut blobs: Vec<Vec<u8>> = vec![Vec::new(); 0];
    let mut big: Vec<usize> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.kind == 2 && n.data.len() >= 4096 {
            big.push(i);
        }
    }
    let data_secs = sec(dir_len) + sec(mf_bytes.len()) + sec(ministream.len()) + big.iter().map(|&i| sec(nodes[i].data.len())).sum::<usize>();
    // FAT- und DIFAT-Sektoren so lange erhöhen, bis alles hineinpasst
    let (mut nfat, mut ndif) = (1usize, 0usize);
    loop {
        let total = data_secs + nfat + ndif;
        let need_fat = total.div_ceil(128);
        let need_dif = if need_fat > 109 { (need_fat - 109).div_ceil(127) } else { 0 };
        if need_fat <= nfat && need_dif <= ndif {
            break;
        }
        nfat = need_fat.max(nfat);
        ndif = need_dif.max(ndif);
    }
    let total = data_secs + nfat + ndif;
    let mut fat = vec![FREE; nfat * 128];
    let mut next = 0u32;
    let mut take = |n: usize, fat: &mut Vec<u32>, mark: Option<u32>| -> u32 {
        let first = next;
        for k in 0..n {
            let s = (first as usize) + k;
            fat[s] = match mark {
                Some(m) => m,
                None => {
                    if k + 1 == n {
                        END
                    } else {
                        s as u32 + 1
                    }
                }
            };
        }
        next += n as u32;
        if n == 0 { END } else { first }
    };
    let fat_start = take(nfat, &mut fat, Some(FATSECT));
    let dif_start = take(ndif, &mut fat, Some(DIFSECT));
    let dir_start = take(sec(dir_len), &mut fat, None);
    let mf_start = take(sec(mf_bytes.len()), &mut fat, None);
    let ms_start = take(sec(ministream.len()), &mut fat, None);
    blobs.push(Vec::new());
    for &i in &big {
        nodes[i].start = take(sec(nodes[i].data.len()), &mut fat, None);
    }
    nodes[0].start = if ministream.is_empty() { END } else { ms_start };
    debug_assert_eq!(next as usize, total);
    // Verzeichnis
    let mut dir = Vec::with_capacity(dir_len);
    for n in &nodes {
        let mut e = vec![0u8; 128];
        let units: Vec<u16> = n.name.encode_utf16().take(31).collect();
        for (k, u) in units.iter().enumerate() {
            e[2 * k..2 * k + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64..66].copy_from_slice(&(((units.len() + 1) * 2) as u16).to_le_bytes());
        e[66] = n.kind;
        e[67] = 1; // schwarz
        e[68..72].copy_from_slice(&n.left.to_le_bytes());
        e[72..76].copy_from_slice(&n.right.to_le_bytes());
        e[76..80].copy_from_slice(&n.child.to_le_bytes());
        let (start, size) = if n.kind == 5 { (n.start, ministream.len() as u64) } else if n.kind == 2 { (n.start, n.data.len() as u64) } else { (0, 0) };
        e[116..120].copy_from_slice(&start.to_le_bytes());
        e[120..124].copy_from_slice(&(size as u32).to_le_bytes());
        dir.extend_from_slice(&e);
    }
    while dir.len() < dir_len {
        let mut e = vec![0u8; 128];
        e[68..80].copy_from_slice(&[0xFF; 12]);
        dir.extend_from_slice(&e);
    }
    // Kopf
    let mut h = vec![0u8; 512];
    h[..8].copy_from_slice(&SIG);
    h[0x18..0x1A].copy_from_slice(&0x3Eu16.to_le_bytes());
    h[0x1A..0x1C].copy_from_slice(&3u16.to_le_bytes());
    h[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes());
    h[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes());
    h[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    h[0x2C..0x30].copy_from_slice(&(nfat as u32).to_le_bytes());
    h[0x30..0x34].copy_from_slice(&dir_start.to_le_bytes());
    h[0x38..0x3C].copy_from_slice(&4096u32.to_le_bytes());
    h[0x3C..0x40].copy_from_slice(&(if minifat.is_empty() { END } else { mf_start }).to_le_bytes());
    h[0x40..0x44].copy_from_slice(&(sec(mf_bytes.len()) as u32).to_le_bytes());
    h[0x44..0x48].copy_from_slice(&(if ndif == 0 { END } else { dif_start }).to_le_bytes());
    h[0x48..0x4C].copy_from_slice(&(ndif as u32).to_le_bytes());
    let fat_ids: Vec<u32> = (0..nfat as u32).map(|k| fat_start + k).collect();
    for i in 0..109 {
        let v = fat_ids.get(i).copied().unwrap_or(FREE);
        h[0x4C + 4 * i..0x50 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    let mut out = h;
    let pad = |out: &mut Vec<u8>| {
        let r = (out.len() - 512) % 512;
        if r != 0 {
            out.resize(out.len() + 512 - r, 0);
        }
    };
    for v in &fat {
        out.extend_from_slice(&v.to_le_bytes());
    }
    // DIFAT-Sektoren
    let rest: Vec<u32> = fat_ids.iter().skip(109).copied().collect();
    for k in 0..ndif {
        for j in 0..127 {
            out.extend_from_slice(&rest.get(k * 127 + j).copied().unwrap_or(FREE).to_le_bytes());
        }
        let nx = if k + 1 == ndif { END } else { dif_start + k as u32 + 1 };
        out.extend_from_slice(&nx.to_le_bytes());
    }
    out.extend_from_slice(&dir);
    out.extend_from_slice(&mf_bytes);
    pad(&mut out);
    out.extend_from_slice(&ministream);
    pad(&mut out);
    for &i in &big {
        out.extend_from_slice(&nodes[i].data);
        pad(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbunddatei_rundreise() {
        let big: Vec<u8> = (0..20000u32).map(|i| (i * 7 % 251) as u8).collect();
        let small = b"klein".to_vec();
        let f = write(&[("EncryptionInfo", &small), ("EncryptedPackage", &big), ("\u{6}DataSpaces/Version", b"v1"), ("\u{6}DataSpaces/TransformInfo/X/\u{6}Primary", &[1, 2, 3])]);
        assert!(is_cfb(&f));
        let c = Cfb::open(&f).unwrap();
        assert_eq!(c.read("EncryptionInfo").unwrap(), small);
        assert_eq!(c.read("EncryptedPackage").unwrap(), big);
        assert_eq!(c.read("\u{6}DataSpaces/Version").unwrap(), b"v1");
        assert_eq!(c.read("\u{6}DataSpaces/TransformInfo/X/\u{6}Primary").unwrap(), vec![1, 2, 3]);
        assert!(c.read("gibtsnicht").is_none());
        assert!(c.paths().len() >= 6);
    }

    #[test]
    fn grosse_verbunddatei_mit_difat() {
        // > 109 FAT-Sektoren: über 7 MB
        let big = vec![0x5Au8; 7 * 1024 * 1024 + 300_000];
        let f = write(&[("A", &big)]);
        let c = Cfb::open(&f).unwrap();
        assert_eq!(c.read("A").unwrap().len(), big.len());
    }

    #[test]
    fn kaputte_verbunddateien_ohne_absturz() {
        assert!(Cfb::open(b"kurz").is_err());
        let f = write(&[("WordDocument", &[7u8; 5000]), ("1Table", b"xy")]);
        for cut in [512, 600, 1500, f.len() - 1] {
            let _ = Cfb::open(&f[..cut]).map(|c| c.read("WordDocument"));
        }
        let mut seed = 1u64;
        for _ in 0..200 {
            let mut g = f.clone();
            for _ in 0..20 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = (seed >> 33) as usize % g.len();
                g[i] = (seed >> 13) as u8;
            }
            if let Ok(c) = Cfb::open(&g) {
                for p in c.paths() {
                    let _ = c.read(&p);
                }
            }
        }
    }
}
