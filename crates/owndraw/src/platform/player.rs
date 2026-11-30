//! Medienwiedergabe am Desktop ohne zusätzliche Bibliothek: ein vorhandenes Wiedergabeprogramm läuft als eigener
//! Prozess und wird von OwnWrite gesteuert.
//!
//! - **mpv** (bevorzugt): Steuerung über die JSON-Schnittstelle `--input-ipc-server` (Unix-Socket bzw. benannte Pipe
//!   unter Windows) – Pause, Fortsetzen, Lautstärke, Wiederholen, Springen; Position und Dauer meldet mpv selbst.
//! - **ffplay** (aus FFmpeg): Pause/Fortsetzen über Prozess-Signale (`kill -STOP/-CONT`, nur Unix); Lautstärke,
//!   Wiederholen und Springen starten das Programm an der aktuellen Stelle neu. Die Position zählt OwnWrite mit, die
//!   Dauer liefert `ffprobe` (falls vorhanden).
//!
//! Ist keines davon installiert (oder unter `OWNDRAW_MEDIA_PLAYER=system`), bleibt es beim Öffnen im Programm des
//! Systems.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::MediaStatus;

/// Art des Wiedergabeprogramms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mpv,
    Ffplay,
}

/// Gefundenes Wiedergabeprogramm.
#[derive(Clone, Debug)]
pub struct Prog {
    pub kind: Kind,
    pub path: PathBuf,
}

/// Sucht ein Programm im Suchpfad.
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for n in [name.to_string(), format!("{name}.exe")] {
            let p = dir.join(&n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Wahl des Programms aus Vorgabe (`OWNDRAW_MEDIA_PLAYER`) und vorhandenen Programmen.
pub fn choose(pref: Option<&str>, has: impl Fn(&str) -> Option<PathBuf>) -> Option<Prog> {
    let order: &[(&str, Kind)] = &[("mpv", Kind::Mpv), ("ffplay", Kind::Ffplay)];
    match pref.map(str::trim) {
        Some("system") | Some("aus") => return None,
        Some(p) if !p.is_empty() => {
            if let Some((n, k)) = order.iter().find(|(n, _)| *n == p) {
                return has(n).map(|path| Prog { kind: *k, path });
            }
        }
        _ => {}
    }
    order.iter().find_map(|(n, k)| has(n).map(|path| Prog { kind: *k, path }))
}

/// Das Wiedergabeprogramm dieses Rechners (einmal gesucht).
pub fn prog() -> Option<&'static Prog> {
    static P: OnceLock<Option<Prog>> = OnceLock::new();
    P.get_or_init(|| choose(std::env::var("OWNDRAW_MEDIA_PLAYER").ok().as_deref(), which)).as_ref()
}

/// Mitlaufende Uhr für Programme, die ihre Position nicht melden.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Position beim letzten Start/Fortsetzen (s).
    base: f32,
    /// Seit wann es läuft (`None` = angehalten).
    since: Option<Instant>,
}

impl Clock {
    pub fn start(at: f32, now: Instant) -> Clock {
        Clock { base: at.max(0.0), since: Some(now) }
    }
    pub fn pos(&self, now: Instant) -> f32 {
        self.base + self.since.map(|s| now.saturating_duration_since(s).as_secs_f32()).unwrap_or(0.0)
    }
    pub fn pause(&mut self, now: Instant) {
        self.base = self.pos(now);
        self.since = None;
    }
    pub fn resume(&mut self, now: Instant) {
        if self.since.is_none() {
            self.since = Some(now);
        }
    }
    pub fn running(&self) -> bool {
        self.since.is_some()
    }
    /// Position innerhalb der Dauer (bei Wiederholen umlaufend, sonst begrenzt).
    pub fn wrapped(&self, now: Instant, dur: f32, repeat: bool) -> f32 {
        let p = self.pos(now);
        if dur > 0.0 && p > dur {
            if repeat {
                p % dur
            } else {
                dur
            }
        } else {
            p
        }
    }
}

/// Befehlszeile für mpv.
pub fn mpv_args(file: &Path, ipc: &str, video: bool, volume: f32, repeat: bool, title: &str) -> Vec<String> {
    let mut a = vec!["--no-terminal".to_string(), "--idle=no".into(), format!("--input-ipc-server={ipc}"), format!("--volume={}", (volume.clamp(0.0, 1.0) * 100.0).round() as i32), format!("--title={title}")];
    if repeat {
        a.push("--loop-file=inf".into());
    }
    if video {
        a.push("--force-window=yes".into());
    } else {
        a.push("--no-video".into());
        a.push("--force-window=no".into());
    }
    a.push("--".into());
    a.push(file.display().to_string());
    a
}

/// Befehlszeile für ffplay (Start bei `at` Sekunden).
pub fn ffplay_args(file: &Path, video: bool, volume: f32, repeat: bool, at: f32, title: &str) -> Vec<String> {
    let mut a = vec!["-hide_banner".to_string(), "-loglevel".into(), "quiet".into(), "-volume".into(), ((volume.clamp(0.0, 1.0) * 100.0).round() as i32).to_string(), "-window_title".into(), title.to_string()];
    if !video {
        a.push("-nodisp".into());
    }
    if repeat {
        a.push("-loop".into());
        a.push("0".into());
    } else {
        a.push("-autoexit".into());
    }
    if at > 0.05 {
        a.push("-ss".into());
        a.push(format!("{at:.2}"));
    }
    a.push(file.display().to_string());
    a
}

/// Ein mpv-Befehl als JSON-Zeile.
pub fn mpv_cmd(args: &[serde_json::Value], id: u64) -> String {
    let mut s = serde_json::json!({ "command": args, "request_id": id }).to_string();
    s.push('\n');
    s
}

/// Wert aus den Antwortzeilen von mpv zur Anfrage `id` (Ereigniszeilen werden übersprungen).
pub fn mpv_reply(text: &str, id: u64) -> Option<serde_json::Value> {
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v.get("request_id").and_then(|x| x.as_u64()) == Some(id) {
            if v.get("error").and_then(|e| e.as_str()) != Some("success") {
                return None;
            }
            return v.get("data").cloned();
        }
    }
    None
}

/// Dauer aus der Ausgabe von `ffprobe -show_entries format=duration -of csv=p=0`.
pub fn probe_duration(out: &str) -> f32 {
    out.lines().find_map(|l| l.trim().parse::<f32>().ok()).filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0)
}

/// Eine laufende Wiedergabe.
struct Play {
    kind: Kind,
    child: Child,
    file: PathBuf,
    video: bool,
    volume: f32,
    repeat: bool,
    title: String,
    /// mpv: Adresse der Steuerschnittstelle.
    ipc: String,
    /// ffplay: mitlaufende Position und Dauer.
    clock: Clock,
    dur: f32,
    /// Letzter Zustand (mpv: höchstens alle 200 ms neu abgefragt).
    last: Option<(Instant, MediaStatus)>,
}

/// Alle Wiedergaben des Programms (Schlüssel = Rahmen).
#[derive(Default)]
pub struct Players {
    map: Mutex<HashMap<String, Play>>,
    next: std::sync::atomic::AtomicU64,
}

fn ipc_path(n: u64) -> String {
    let pid = std::process::id();
    if cfg!(windows) {
        format!(r"\\.\pipe\owndraw-mpv-{pid}-{n}")
    } else {
        std::env::temp_dir().join(format!("owndraw-mpv-{pid}-{n}.sock")).display().to_string()
    }
}

/// Schickt einen Befehl an mpv und liest die Antwort (kurze Zeitgrenze, damit die Oberfläche nicht hängt).
fn mpv_send(ipc: &str, args: &[serde_json::Value]) -> Option<serde_json::Value> {
    use std::io::{Read, Write};
    static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let line = mpv_cmd(args, id);
    let mut buf = Vec::new();
    #[cfg(unix)]
    {
        let mut s = std::os::unix::net::UnixStream::connect(ipc).ok()?;
        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(150)));
        let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(150)));
        s.write_all(line.as_bytes()).ok()?;
        let mut chunk = [0u8; 4096];
        let start = Instant::now();
        while start.elapsed().as_millis() < 300 {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(v) = mpv_reply(&String::from_utf8_lossy(&buf), id) {
                        return Some(v);
                    }
                }
                Err(_) => break,
            }
        }
    }
    #[cfg(windows)]
    {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(ipc).ok()?;
        f.write_all(line.as_bytes()).ok()?;
        let mut chunk = [0u8; 4096];
        for _ in 0..8 {
            match f.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(v) = mpv_reply(&String::from_utf8_lossy(&buf), id) {
                        return Some(v);
                    }
                }
                Err(_) => break,
            }
        }
    }
    mpv_reply(&String::from_utf8_lossy(&buf), id)
}

/// Hält ffplay an bzw. lässt es weiterlaufen (Unix-Signale über `kill`).
fn signal(child: &Child, stop: bool) -> bool {
    if cfg!(unix) {
        Command::new("kill").arg(if stop { "-STOP" } else { "-CONT" }).arg(child.id().to_string()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
    } else {
        false
    }
}

fn spawn(prog: &Prog, args: &[String]) -> Result<Child, String> {
    Command::new(&prog.path).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("Das Wiedergabeprogramm ließ sich nicht starten: {e}"))
}

impl Players {
    /// Startet (oder setzt fort) die Wiedergabe `key` der Datei `file`.
    pub fn play(&self, prog: &Prog, key: &str, file: &Path, title: &str, video: bool, volume: f32, repeat: bool) -> Result<(), String> {
        let mut map = self.map.lock().map_err(|_| "Wiedergabe gesperrt".to_string())?;
        if let Some(p) = map.get_mut(key) {
            if matches!(p.child.try_wait(), Ok(None)) && p.file == file {
                // läuft noch: fortsetzen
                p.volume = volume;
                p.repeat = repeat;
                p.last = None;
                match p.kind {
                    Kind::Mpv => {
                        mpv_send(&p.ipc, &[serde_json::json!("set_property"), serde_json::json!("pause"), serde_json::json!(false)]);
                        mpv_send(&p.ipc, &[serde_json::json!("set_property"), serde_json::json!("volume"), serde_json::json!((volume.clamp(0.0, 1.0) * 100.0).round())]);
                    }
                    Kind::Ffplay => {
                        if !p.clock.running() {
                            signal(&p.child, false);
                            p.clock.resume(Instant::now());
                        }
                    }
                }
                return Ok(());
            }
            if let Some(mut old) = map.remove(key) {
                stop_play(&mut old);
            }
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ipc = ipc_path(n);
        let (child, dur) = match prog.kind {
            Kind::Mpv => (spawn(prog, &mpv_args(file, &ipc, video, volume, repeat, title))?, 0.0),
            Kind::Ffplay => {
                let dur = which("ffprobe")
                    .and_then(|pp| Command::new(pp).args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(file).stderr(Stdio::null()).output().ok())
                    .map(|o| probe_duration(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or(0.0);
                (spawn(prog, &ffplay_args(file, video, volume, repeat, 0.0, title))?, dur)
            }
        };
        map.insert(key.to_string(), Play { kind: prog.kind, child, file: file.to_path_buf(), video, volume, repeat, title: title.to_string(), ipc, clock: Clock::start(0.0, Instant::now()), dur, last: None });
        Ok(())
    }

    pub fn pause(&self, key: &str) {
        let Ok(mut map) = self.map.lock() else { return };
        let Some(p) = map.get_mut(key) else { return };
        p.last = None;
        match p.kind {
            Kind::Mpv => {
                mpv_send(&p.ipc, &[serde_json::json!("set_property"), serde_json::json!("pause"), serde_json::json!(true)]);
            }
            Kind::Ffplay => {
                if p.clock.running() && signal(&p.child, true) {
                    p.clock.pause(Instant::now());
                }
            }
        }
    }

    pub fn stop(&self, key: &str) {
        let Ok(mut map) = self.map.lock() else { return };
        if let Some(mut p) = map.remove(key) {
            stop_play(&mut p);
        }
    }

    /// Alle Wiedergaben beenden (beim Schließen).
    pub fn stop_all(&self) {
        let Ok(mut map) = self.map.lock() else { return };
        for (_, mut p) in map.drain() {
            stop_play(&mut p);
        }
    }

    pub fn config(&self, prog: &Prog, key: &str, volume: f32, repeat: bool) {
        let Ok(mut map) = self.map.lock() else { return };
        let Some(p) = map.get_mut(key) else { return };
        if (p.volume - volume).abs() < 0.005 && p.repeat == repeat {
            return;
        }
        p.volume = volume;
        p.repeat = repeat;
        p.last = None;
        match p.kind {
            Kind::Mpv => {
                mpv_send(&p.ipc, &[serde_json::json!("set_property"), serde_json::json!("volume"), serde_json::json!((volume.clamp(0.0, 1.0) * 100.0).round())]);
                mpv_send(&p.ipc, &[serde_json::json!("set_property"), serde_json::json!("loop-file"), serde_json::json!(if repeat { "inf" } else { "no" })]);
            }
            Kind::Ffplay => restart(prog, p, None),
        }
    }

    pub fn seek(&self, prog: &Prog, key: &str, pos: f32) {
        let Ok(mut map) = self.map.lock() else { return };
        let Some(p) = map.get_mut(key) else { return };
        let pos = if pos.is_finite() { pos.max(0.0) } else { 0.0 };
        p.last = None;
        match p.kind {
            Kind::Mpv => {
                mpv_send(&p.ipc, &[serde_json::json!("seek"), serde_json::json!(pos), serde_json::json!("absolute")]);
            }
            Kind::Ffplay => restart(prog, p, Some(pos)),
        }
    }

    pub fn status(&self, key: &str) -> Option<MediaStatus> {
        let mut map = self.map.lock().ok()?;
        let p = map.get_mut(key)?;
        let now = Instant::now();
        let alive = matches!(p.child.try_wait(), Ok(None));
        match p.kind {
            Kind::Ffplay => {
                let dur = p.dur;
                let pos = p.clock.wrapped(now, dur, p.repeat);
                if !alive {
                    return Some(MediaStatus { playing: false, pos: if dur > 0.0 { dur } else { pos }, dur });
                }
                Some(MediaStatus { playing: p.clock.running(), pos, dur })
            }
            Kind::Mpv => {
                if !alive {
                    let last = p.last.map(|l| l.1).unwrap_or_default();
                    return Some(MediaStatus { playing: false, pos: last.dur.max(last.pos), dur: last.dur });
                }
                if let Some((t, s)) = p.last {
                    if now.duration_since(t).as_millis() < 200 {
                        return Some(s);
                    }
                }
                let num = |prop: &str| mpv_send(&p.ipc, &[serde_json::json!("get_property"), serde_json::json!(prop)]).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let paused = mpv_send(&p.ipc, &[serde_json::json!("get_property"), serde_json::json!("pause")]).and_then(|v| v.as_bool()).unwrap_or(false);
                let s = MediaStatus { playing: !paused, pos: num("time-pos"), dur: num("duration") };
                p.last = Some((now, s));
                Some(s)
            }
        }
    }
}

/// ffplay an anderer Stelle bzw. mit neuen Einstellungen neu starten (es hat keine Steuerschnittstelle).
fn restart(prog: &Prog, p: &mut Play, at: Option<f32>) {
    let now = Instant::now();
    let pos = at.unwrap_or_else(|| p.clock.wrapped(now, p.dur, p.repeat));
    let was_running = p.clock.running();
    let _ = p.child.kill();
    let _ = p.child.wait();
    if let Ok(c) = spawn(prog, &ffplay_args(&p.file, p.video, p.volume, p.repeat, pos, &p.title)) {
        p.child = c;
        p.clock = Clock::start(pos, now);
        if !was_running && signal(&p.child, true) {
            p.clock.pause(now);
        }
    }
}

fn stop_play(p: &mut Play) {
    if p.kind == Kind::Mpv {
        mpv_send(&p.ipc, &[serde_json::json!("quit")]);
    } else if !p.clock.running() {
        signal(&p.child, false);
    }
    let _ = p.child.kill();
    let _ = p.child.wait();
    if p.kind == Kind::Mpv && !cfg!(windows) {
        let _ = std::fs::remove_file(&p.ipc);
    }
}

impl Drop for Players {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn programmwahl_nach_vorgabe_und_vorrat() {
        let both = |n: &str| Some(PathBuf::from(format!("/usr/bin/{n}")));
        let only_ff = |n: &str| (n == "ffplay").then(|| PathBuf::from("/usr/bin/ffplay"));
        assert_eq!(choose(None, both).map(|p| p.kind), Some(Kind::Mpv));
        assert_eq!(choose(None, only_ff).map(|p| p.kind), Some(Kind::Ffplay));
        assert_eq!(choose(Some("ffplay"), both).map(|p| p.kind), Some(Kind::Ffplay));
        assert!(choose(Some("system"), both).is_none());
        assert!(choose(None, |_| None).is_none());
        assert_eq!(choose(Some("unbekannt"), only_ff).map(|p| p.kind), Some(Kind::Ffplay));
    }

    #[test]
    fn befehlszeilen() {
        let f = Path::new("/tmp/lied.ogg");
        let a = mpv_args(f, "/tmp/s.sock", false, 0.5, true, "Lied");
        assert!(a.contains(&"--volume=50".to_string()) && a.contains(&"--loop-file=inf".to_string()) && a.contains(&"--no-video".to_string()));
        assert_eq!(a.last().map(String::as_str), Some("/tmp/lied.ogg"));
        let b = ffplay_args(f, true, 2.0, false, 12.5, "Film");
        assert!(b.windows(2).any(|w| w[0] == "-volume" && w[1] == "100"));
        assert!(b.windows(2).any(|w| w[0] == "-ss" && w[1] == "12.50"));
        assert!(b.contains(&"-autoexit".to_string()) && !b.contains(&"-nodisp".to_string()));
        let c = ffplay_args(f, false, 0.3, true, 0.0, "x");
        assert!(c.contains(&"-nodisp".to_string()) && c.windows(2).any(|w| w[0] == "-loop" && w[1] == "0") && !c.contains(&"-ss".to_string()));
    }

    #[test]
    fn mpv_antworten_lesen() {
        let cmd = mpv_cmd(&[serde_json::json!("get_property"), serde_json::json!("time-pos")], 7);
        assert!(cmd.ends_with('\n') && cmd.contains("\"request_id\":7"));
        let text = "{\"event\":\"playback-restart\"}\n{\"data\":12.5,\"error\":\"success\",\"request_id\":7}\n";
        assert_eq!(mpv_reply(text, 7).and_then(|v| v.as_f64()), Some(12.5));
        assert!(mpv_reply(text, 8).is_none());
        assert!(mpv_reply("{\"error\":\"property unavailable\",\"request_id\":3}", 3).is_none());
        assert!(mpv_reply("kaputt", 1).is_none());
        assert_eq!(probe_duration("183.4\n"), 183.4);
        assert_eq!(probe_duration("N/A"), 0.0);
    }

    #[test]
    fn mitlaufende_uhr() {
        let t0 = Instant::now();
        let mut c = Clock::start(5.0, t0);
        assert!((c.pos(t0 + Duration::from_secs(2)) - 7.0).abs() < 1e-3);
        c.pause(t0 + Duration::from_secs(3));
        assert!(!c.running());
        assert!((c.pos(t0 + Duration::from_secs(10)) - 8.0).abs() < 1e-3);
        c.resume(t0 + Duration::from_secs(10));
        assert!((c.pos(t0 + Duration::from_secs(11)) - 9.0).abs() < 1e-3);
        // Dauer 4 s: mit Wiederholen umlaufend, sonst am Ende
        assert!((c.wrapped(t0 + Duration::from_secs(11), 4.0, true) - 1.0).abs() < 1e-3);
        assert!((c.wrapped(t0 + Duration::from_secs(11), 4.0, false) - 4.0).abs() < 1e-3);
    }

    #[test]
    fn steuerung_ohne_wiedergabe_ist_harmlos() {
        let p = Players::default();
        assert!(p.status("m1").is_none());
        p.pause("m1");
        p.stop("m1");
        let prog = Prog { kind: Kind::Ffplay, path: PathBuf::from("/nicht/da/ffplay") };
        p.config(&prog, "m1", 0.5, true);
        p.seek(&prog, "m1", 3.0);
        assert!(p.play(&prog, "m1", Path::new("/tmp/x.ogg"), "x", false, 1.0, false).is_err());
        assert!(p.status("m1").is_none());
    }
}
