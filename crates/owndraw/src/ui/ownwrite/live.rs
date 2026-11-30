//! Live-Zusammenarbeit im Textdokument (Desktop, Web, Android; Server-Dokumente `srv:<id>`). Protokoll:
//! `docs/web-api.md`, Abschnitt „Kollaboration im Textdokument“; Kern: `owndraw_core::ownwrite::collab`.
//!
//! - Verbindung `GET /api/collab/{id}` wie im Zeichen-Editor (gleiche Anmeldung, Rechte, Einladungslinks, Gäste),
//!   automatische Wiederverbindung. Ohne Verbindung speichert der Autosave wie gewohnt per PUT.
//! - Eigene Änderungen: nach jeder Änderung (`Writer::rev`) Diff gegen den letzten Stand → Operationen `tops`.
//!   Fremde Operationen werden übernommen, ohne Rückgängig-Schritt: die Rückgängig-Stände bekommen sie nachgetragen,
//!   Schreibmarke, Auswahl und fremde Schreibmarken wandern mit.
//! - Präsenz: Teilnehmer in der Statusleiste, fremde Schreibmarken und Auswahlen farbig mit Namen.

use super::Writer;
use crate::app::Shared;
use crate::net::{self as api, SockEv, Socket};
use crate::ui::editor::live::{share_dialog, ShareDlg};
use egui::{Color32, CornerRadius, FontId, Rect, Stroke, Vec2};
use owndraw_core::ownwrite::collab::{self as ow, Client, Outgoing, TOp};
use owndraw_core::ownwrite::{Doc, Pos};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Eigene Schreibmarke höchstens so oft senden (Sekunden).
const CURSOR_EVERY: f64 = 0.08;
/// So viele Rückgängig-Schritte werden bei fremden Änderungen nachgeführt (ältere fallen weg).
const UNDO_KEEP: usize = 100;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Conn {
    Connecting,
    Live,
    Retry(f64),
    /// Kein Zugriff mehr (Dokument gelöscht, entfernt, Funktion gesperrt).
    Gone,
}

/// Teilnehmer mit Schreibmarke.
pub struct Peer {
    pub id: u64,
    pub name: String,
    pub color: Color32,
    pub role: String,
    pub cur: Option<Pos>,
    pub anchor: Option<Pos>,
}

pub struct WLive {
    pub board_id: String,
    sock: Option<Socket>,
    conn: Conn,
    fails: u32,
    client: Client,
    /// Zufälliger Schlüssel dieser Sitzung (Gruppen-Kennung `key-cid` zum Wiedererkennen nach einer Trennung).
    key: String,
    me: Option<u64>,
    pub peers: Vec<Peer>,
    can_write: bool,
    role: String,
    last_rev: u64,
    sent: Option<(Pos, Pos)>,
    cursor_at: f64,
    uploaded: HashSet<String>,
    fetching: HashSet<String>,
    retry: HashMap<String, (u32, f64)>,
    images_in: Rc<RefCell<Vec<(String, Option<Vec<u8>>)>>>,
    share: Option<ShareDlg>,
    view_hint_at: f64,
}

fn color_of(s: &str) -> Color32 {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x3E63DD);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn pos_json(p: Pos) -> Value {
    json!({"s": p.s, "b": p.b, "o": p.o})
}

fn pos_of(v: &Value) -> Option<Pos> {
    let n = |k: &str| v.get(k).and_then(Value::as_u64);
    Some(Pos { s: n("s")?.min(u32::MAX as u64) as u32, b: n("b")? as usize, o: n("o")? as usize })
}

fn peer_of(p: &Value) -> Option<Peer> {
    Some(Peer {
        id: p.get("peer")?.as_u64()?,
        name: p.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Gast").to_string(),
        color: color_of(p.get("color").and_then(Value::as_str).unwrap_or("")),
        role: p.get("role").and_then(Value::as_str).unwrap_or("view").to_string(),
        cur: None,
        anchor: None,
    })
}

/// Bildnamen (`<sha256>.<endung>`) in einem JSON-Baum.
fn image_names(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            if let Some((h, e)) = s.split_once('.') {
                if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) && (1..=5).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    out.push(s.clone());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| image_names(x, out)),
        Value::Object(o) => o.values().for_each(|x| image_names(x, out)),
        _ => {}
    }
}

impl WLive {
    pub fn new(board_id: &str, w: &Writer) -> WLive {
        WLive {
            board_id: board_id.to_string(),
            sock: None,
            conn: Conn::Retry(0.0),
            fails: 0,
            client: Client::new(w.d.clone()),
            key: format!("{:016x}", owndraw_core::item::new_uid()),
            me: None,
            peers: Vec::new(),
            can_write: true,
            role: api::board(board_id).map(|b| b.role).unwrap_or_default(),
            last_rev: w.rev,
            sent: None,
            cursor_at: 0.0,
            uploaded: w.doc.images.files.keys().cloned().collect(),
            fetching: HashSet::new(),
            retry: HashMap::new(),
            images_in: Rc::default(),
            share: None,
            view_hint_at: -100.0,
        }
    }

    /// Verbunden, aber nur Leserecht.
    pub fn view_only(&self) -> bool {
        self.conn == Conn::Live && !self.can_write
    }

    /// Besitzer mit Lizenz: darf Mitglieder und Links verwalten.
    pub fn can_share(&self) -> bool {
        (self.role == "owner" || api::board(&self.board_id).is_some_and(|b| b.role == "owner")) && api::licensed() && !crate::locks::locked(owndraw_core::features::SHARE)
    }

    /// Kurztext und Farbe für die Statusleiste.
    pub fn status(&self) -> (String, u32, &'static str) {
        let n = self.peers.len();
        match self.conn {
            Conn::Live if !self.can_write => (format!("Live · {} · nur ansehen", n + 1), 0xFF30A46C, "Live verbunden, nur ansehen"),
            Conn::Live => (if n == 0 { "Live".to_string() } else { format!("Live · {}", n + 1) }, 0xFF30A46C, "Live verbunden: Änderungen erscheinen bei allen sofort und werden auf dem Server gespeichert"),
            Conn::Connecting => ("Verbinden …".into(), 0xFFFFC53D, "Live-Verbindung wird aufgebaut"),
            Conn::Retry(_) => ("Offline".into(), 0xFFFFC53D, "Live-Verbindung getrennt. Neuer Versuch läuft, Änderungen werden weiter gespeichert"),
            Conn::Gone => ("Kein Live".into(), 0xFFE5484D, "Kein Live-Zugriff auf dieses Dokument"),
        }
    }

    pub fn open_share(&mut self) {
        api::load_members(&self.board_id);
        api::load_invites(&self.board_id);
        self.share = Some(ShareDlg::default());
    }

    fn send(&self, v: Value) -> bool {
        self.sock.as_ref().is_some_and(|s| s.send(&v))
    }

    fn send_ops(&mut self, w: &Writer, out: Outgoing) {
        // Bilder, auf die die Operationen verweisen, vorher hochladen
        let j = ow::ops_to_json(&out.ops);
        let mut names = Vec::new();
        image_names(&j, &mut names);
        for n in names {
            if !self.uploaded.contains(&n) {
                if let Some(b) = w.doc.images.files.get(&n) {
                    api::upload_image(&self.board_id, &n, b.clone());
                    self.uploaded.insert(n);
                }
            }
        }
        let mut m = json!({"t": "tops", "cid": out.cid, "base": out.base, "key": format!("{}-{}", self.key, out.cid)});
        m["ops"] = j;
        self.send(m);
    }

    fn set_live(&self, on: bool) {
        let id = self.board_id.clone();
        api::with(|n| {
            if on {
                n.live.insert(id);
            } else {
                n.live.remove(&id);
            }
        });
    }

    fn disconnected(&mut self, now: f64, code: u16, reason: &str, sh: &mut Shared) {
        self.sock = None;
        self.set_live(false);
        self.peers.clear();
        self.me = None;
        if self.conn == Conn::Gone {
            return;
        }
        match (code, reason) {
            (4000, "not_found" | "removed" | "feature_off") => {
                self.conn = Conn::Gone;
                return;
            }
            (4000, "account_disabled") => {
                self.conn = Conn::Gone;
                api::check_blocked();
                return;
            }
            (4000, "role_changed" | "resync") => {
                self.conn = Conn::Retry(now);
                return;
            }
            _ => {}
        }
        if self.conn == Conn::Live {
            sh.toast("Live-Verbindung getrennt. Änderungen werden weiter gespeichert.");
        }
        self.fails = (self.fails + 1).min(6);
        self.conn = Conn::Retry(now + (1u32 << (self.fails - 1)).min(30) as f64);
    }

    /// Pro Bild: Verbindung, Ein- und Ausgang.
    fn frame(&mut self, w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
        let now = sh.now;
        if crate::locks::locked(owndraw_core::features::OFFICE_LIVE) {
            if self.sock.take().is_some() {
                self.set_live(false);
            }
            self.conn = Conn::Gone;
            return;
        }
        if let Conn::Retry(at) = self.conn {
            if now >= at && api::online() {
                match Socket::connect(&self.board_id) {
                    Ok(s) => {
                        self.sock = Some(s);
                        self.conn = Conn::Connecting;
                    }
                    Err(_) => self.disconnected(now, 1006, "", sh),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).clamp(0.05, 30.0)));
            }
        }
        for ev in self.sock.as_ref().map(Socket::take).unwrap_or_default() {
            match ev {
                SockEv::Open => {}
                SockEv::Msg(v) => self.message(w, v, sh),
                SockEv::Closed { code, reason } => self.disconnected(now, code, &reason, sh),
            }
        }
        self.receive_images(w);
        self.retry_images(now);
        if self.conn != Conn::Live {
            return;
        }
        if w.rev != self.last_rev && w.preedit.is_none() {
            self.last_rev = w.rev;
            self.push_local(w, sh);
        }
        self.send_cursor(w, now);
    }

    fn push_local(&mut self, w: &mut Writer, sh: &mut Shared) {
        if !self.can_write {
            let r = self.client.revert_local(&w.d);
            if !r.is_empty() {
                self.apply_remote(w, &r);
                if sh.now - self.view_hint_at > 4.0 {
                    self.view_hint_at = sh.now;
                    sh.toast("Du kannst dieses Dokument nur ansehen");
                }
            }
            return;
        }
        if let Some(out) = self.client.local(&w.d) {
            self.send_ops(w, out);
        }
    }

    fn send_cursor(&mut self, w: &Writer, now: f64) {
        let c = (w.cur, w.anchor);
        if self.sent == Some(c) || now - self.cursor_at < CURSOR_EVERY {
            return;
        }
        self.sent = Some(c);
        self.cursor_at = now;
        self.send(json!({"t": "tcursor", "cur": pos_json(c.0), "anchor": pos_json(c.1)}));
    }

    /// Fremde Operationen in den sichtbaren Stand übernehmen (ohne Rückgängig-Schritt).
    fn apply_remote(&mut self, w: &mut Writer, r: &[TOp]) {
        if r.is_empty() {
            return;
        }
        w.live_rebase_history(r, UNDO_KEEP);
        ow::apply(&mut w.d, r);
        let m = |p: Pos, d: &Doc| ow::clamp_pos(d, ow::map_pos(r, p, false));
        w.cur = m(w.cur, &w.d);
        w.anchor = m(w.anchor, &w.d);
        w.origin = m(w.origin, &w.d);
        for p in &mut self.peers {
            p.cur = p.cur.map(|x| ow::clamp_pos(&w.d, ow::map_pos(r, x, true)));
            p.anchor = p.anchor.map(|x| ow::clamp_pos(&w.d, ow::map_pos(r, x, true)));
        }
        if w.frame.is_some_and(|id| !w.d.frames.contains_key(&id)) {
            w.frame = None;
        }
        w.frame_extra.retain(|id| w.d.frames.contains_key(id));
        if w.cells.is_some_and(|c| w.d.table(c.story, c.b).is_none()) {
            w.cells = None;
        }
        // Invarianten wiederherstellen: das geht beim nächsten Abgleich als eigene Änderung hinaus
        ow::fix(&mut w.d);
        w.fix_sel();
        w.rev += 1;
        let mut names = Vec::new();
        image_names(&ow::ops_to_json(r), &mut names);
        self.want_images(w, names);
    }

    fn message(&mut self, w: &mut Writer, v: Value, sh: &mut Shared) {
        match v.get("t").and_then(Value::as_str).unwrap_or("") {
            "hello" => {
                if v.get("kind").and_then(Value::as_str) != Some("text") {
                    self.conn = Conn::Gone;
                    self.sock = None;
                    return;
                }
                self.me = v.pointer("/you/peer").and_then(Value::as_u64);
                self.can_write = v.get("can_write").and_then(Value::as_bool).unwrap_or(false);
                self.role = v.pointer("/you/role").and_then(Value::as_str).unwrap_or("view").to_string();
                self.peers = v.get("peers").and_then(Value::as_array).map(|a| a.iter().filter_map(peer_of).collect()).unwrap_or_default();
                if let Some(ver) = v.get("version").and_then(Value::as_i64) {
                    let id = self.board_id.clone();
                    api::with(|n| n.versions.insert(id, ver));
                }
                let server = Doc::from_json(v.get("text").unwrap_or(&Value::Null));
                let seq = v.get("seq").and_then(Value::as_u64).unwrap_or(0);
                let applied = self.client.inflight_cid().is_some_and(|c| {
                    let k = format!("{}-{c}", self.key);
                    v.get("cids").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(k.as_str())))
                });
                let (r, out) = self.client.reset(server, seq, &w.d, applied, self.can_write);
                self.apply_remote(w, &r);
                // eigener Kennungsblock: gleichzeitig angelegte Tabellen, Rahmen, Noten bekommen nie dieselbe Kennung
                if let Some(base) = v.get("id_base").and_then(Value::as_u64) {
                    w.d.next_id = w.d.next_id.max(base.min(u32::MAX as u64 - 1) as u32);
                    w.rev += 1;
                }
                self.conn = Conn::Live;
                self.fails = 0;
                self.sent = None;
                self.set_live(true);
                if let Some(out) = out {
                    self.send_ops(w, out);
                }
                let mut names = Vec::new();
                image_names(v.get("text").unwrap_or(&Value::Null), &mut names);
                self.want_images(w, names);
            }
            "tops" => {
                let Some(ops) = v.get("ops").and_then(ow::ops_from_json) else { return };
                let seq = v.get("seq").and_then(Value::as_u64).unwrap_or(self.client.rev + 1);
                let cid = v.get("cid").and_then(Value::as_u64);
                let own = self.me.is_some() && v.get("peer").and_then(Value::as_u64) == self.me && cid.is_some() && cid == self.client.inflight_cid();
                if own {
                    if let Some(out) = self.client.ack(seq, cid.unwrap_or(0), &ops) {
                        self.send_ops(w, out);
                    }
                } else {
                    // eigene, noch nicht erfasste Änderungen zuerst aufnehmen
                    if self.can_write {
                        if let Some(out) = self.client.local(&w.d) {
                            self.send_ops(w, out);
                        }
                        self.last_rev = w.rev;
                    }
                    let r = self.client.remote(seq, &ops);
                    self.apply_remote(w, &r);
                }
            }
            "nack" => {
                if v.get("code").and_then(Value::as_str) == Some("resync") {
                    // Stand zu alt: neu verbinden, das Hello gleicht ab
                    self.sock = None;
                    self.set_live(false);
                    self.conn = Conn::Retry(sh.now);
                    return;
                }
                let r = self.client.reject(&w.d);
                self.apply_remote(w, &r);
                if let Some(m) = v.get("message").and_then(Value::as_str) {
                    sh.toast_for(m, 4.0);
                }
            }
            "join" => {
                if let Some(p) = v.get("peer").and_then(peer_of) {
                    if Some(p.id) != self.me {
                        sh.toast(&format!("{} ist dazugekommen", p.name));
                        self.peers.retain(|q| q.id != p.id);
                        self.peers.push(p);
                    }
                }
            }
            "leave" => {
                let id = v.get("peer").and_then(Value::as_u64);
                self.peers.retain(|p| Some(p.id) != id);
            }
            "tcursor" => {
                let id = v.get("peer").and_then(Value::as_u64);
                if let Some(p) = self.peers.iter_mut().find(|p| Some(p.id) == id) {
                    p.cur = v.get("cur").and_then(pos_of).map(|x| ow::clamp_pos(&w.d, x));
                    p.anchor = v.get("anchor").and_then(pos_of).map(|x| ow::clamp_pos(&w.d, x));
                }
            }
            "access" => {
                self.can_write = v.get("can_write").and_then(Value::as_bool).unwrap_or(false);
                if !self.can_write {
                    sh.toast_for("Die Lizenz für dieses Dokument ist nicht mehr gültig. Es ist nur noch lesbar.", 5.0);
                }
            }
            "saved" => {
                if let Some(ver) = v.get("version").and_then(Value::as_i64) {
                    let id = self.board_id.clone();
                    api::with(|n| n.versions.insert(id, ver));
                }
            }
            "error" => {
                if let Some(m) = v.get("message").and_then(Value::as_str) {
                    sh.toast_for(m, 5.0);
                }
                if matches!(v.get("code").and_then(Value::as_str), Some("not_found" | "removed" | "feature_off")) {
                    self.conn = Conn::Gone;
                }
            }
            _ => {}
        }
    }

    fn want_images(&mut self, w: &Writer, names: Vec<String>) {
        for n in names {
            if w.doc.images.files.contains_key(&n) || self.fetching.contains(&n) {
                continue;
            }
            self.fetch_image(n);
        }
    }

    fn fetch_image(&mut self, name: String) {
        self.fetching.insert(name.clone());
        let inbox = self.images_in.clone();
        let n2 = name.clone();
        api::fetch_image(&self.board_id, &name, move |b| inbox.borrow_mut().push((n2, b)));
    }

    fn receive_images(&mut self, w: &mut Writer) {
        let got = std::mem::take(&mut *self.images_in.borrow_mut());
        for (name, bytes) in got {
            self.fetching.remove(&name);
            match bytes {
                Some(b) => {
                    w.doc.images.files.insert(name.clone(), b);
                    self.uploaded.insert(name.clone());
                    self.retry.remove(&name);
                    w.rev += 1;
                    self.last_rev = w.rev;
                }
                None => {
                    // vermutlich noch nicht hochgeladen (oder gar kein Bild): später erneut, höchstens sechsmal
                    let e = self.retry.entry(name).or_insert((0, 0.0));
                    e.0 += 1;
                    e.1 = -1.0;
                }
            }
        }
    }

    fn retry_images(&mut self, now: f64) {
        let mut due = Vec::new();
        for (n, (tries, at)) in self.retry.iter_mut() {
            if *at < 0.0 {
                *at = now + (*tries as f64).min(8.0);
            } else if now >= *at && *tries <= 6 && !self.fetching.contains(n) {
                *at = f64::INFINITY;
                due.push(n.clone());
            }
        }
        for n in due {
            self.fetch_image(n);
        }
    }

    /// Fremde Schreibmarken und Auswahlen über dem Dokument.
    fn paint(&self, w: &Writer, ctx: &egui::Context) {
        if self.conn != Conn::Live || !w.folds.is_empty() || w.geo.pages.is_empty() {
            return;
        }
        let lay = w.lay();
        let k = w.geo.k;
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("w-live-marken"))).with_clip_rect(w.geo.view);
        for peer in &self.peers {
            let Some(cur) = peer.cur else { continue };
            if let Some(a) = peer.anchor.filter(|a| a.s == cur.s && *a != cur) {
                let (x, y) = if a < cur { (a, cur) } else { (cur, a) };
                let fill = Color32::from_rgba_unmultiplied(peer.color.r(), peer.color.g(), peer.color.b(), 55);
                for (pg, r) in lay.sel_rects(x, y) {
                    let Some(pr) = w.geo.pages.get(pg) else { continue };
                    let rr = Rect::from_min_size(pr.min + Vec2::new(r.x * k, r.y * k), Vec2::new((r.w * k).max(3.0), r.h * k));
                    p.rect_filled(rr, CornerRadius::ZERO, fill);
                }
            }
            let Some(cr) = lay.caret(cur) else { continue };
            let Some(pr) = w.geo.pages.get(cr.page) else { continue };
            let top = pr.min + Vec2::new(cr.x * k, cr.y * k);
            let h = (cr.h * k).max(6.0);
            p.rect_filled(Rect::from_min_size(top - Vec2::new(1.0, 0.0), Vec2::new(2.0, h)), CornerRadius::ZERO, peer.color);
            let g = p.layout_no_wrap(peer.name.clone(), FontId::proportional(11.0), Color32::WHITE);
            let r = Rect::from_min_size(top + Vec2::new(-1.0, -g.size().y - 4.0), g.size() + Vec2::new(8.0, 4.0));
            p.rect_filled(r, CornerRadius::same(3), peer.color);
            p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Inside);
            p.galley(r.min + Vec2::new(4.0, 2.0), g, Color32::WHITE);
        }
    }
}

impl Drop for WLive {
    fn drop(&mut self) {
        self.set_live(false);
    }
}

/// Pro Bild aus `Writer::ui`: Live-Sitzung für Server-Dokumente anlegen, abgleichen, fremde Marken zeichnen,
/// Teilen-Dialog zeigen.
pub fn frame(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    let Some(id) = w.file().and_then(api::srv_id).map(String::from) else { return };
    let mut lv = match w.live.take() {
        Some(l) if l.board_id == id => l,
        _ => WLive::new(&id, w),
    };
    lv.frame(w, ctx, sh);
    lv.paint(w, ctx);
    let title = "Dokument teilen";
    share_dialog(&mut lv.share, &id, title, ctx, sh);
    w.live = Some(lv);
}

/// Datei ▸ Teilen und einladen: am Server den Teilen-Dialog öffnen, sonst das Dokument auf den Server laden.
pub fn share_cmd(w: &mut Writer, sh: &mut Shared) {
    if crate::locks::locked(owndraw_core::features::OFFICE_LIVE) {
        sh.toast_for("Live-Zusammenarbeit wurde vom Administrator ausgeschaltet.", 4.0);
        return;
    }
    if let Some(lv) = w.live.as_mut() {
        if lv.can_share() {
            lv.open_share();
        } else {
            sh.toast_for("Mitglieder und Einladungslinks verwaltet die Besitzerin bzw. der Besitzer des Dokuments.", 4.0);
        }
        return;
    }
    if w.file().and_then(api::srv_id).is_some() {
        sh.toast("Die Live-Verbindung wird gerade aufgebaut …");
        return;
    }
    if !api::logged_in() {
        sh.toast_for("Zum Teilen melde dich auf der Startseite an. Danach liegt das Dokument auf dem Server und andere können live mitschreiben.", 5.0);
        return;
    }
    if !api::licensed() {
        sh.toast_for("Zum Teilen brauchst du eine gültige Lizenz (Konto ▸ Lizenz einlösen).", 5.0);
        return;
    }
    let mut d = w.snapshot_doc();
    d.meta.read_only = false;
    match crate::session::serialize(&d) {
        Ok(bytes) => {
            api::create_board(w.name(), bytes);
            sh.toast_for("Das Dokument wird als Kopie auf den Server geladen und geöffnet. Dort lädst du über Datei ▸ Teilen und einladen andere ein.", 6.0);
        }
        Err(e) => sh.toast_for(&e, 4.0),
    }
}

/// Angaben für die Statusleiste: Text, Farbe, Hinweis und Teilnehmer (Name, Farbe, Rolle).
pub fn status(w: &Writer) -> Option<(String, u32, &'static str, Vec<(String, Color32, String)>)> {
    let lv = w.live.as_ref()?;
    let (t, col, tip) = lv.status();
    Some((t, col, tip, lv.peers.iter().map(|p| (p.name.clone(), p.color, p.role.clone())).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bildnamen_werden_gefunden() {
        let h = "a".repeat(64);
        let v = json!([{"k": "frame:3", "v": {"kind": {"image": {"file": format!("{h}.png")}}}}, "kurz.png", format!("{h}.toolong")]);
        let mut out = Vec::new();
        image_names(&v, &mut out);
        assert_eq!(out, vec![format!("{h}.png")]);
    }

    #[test]
    fn positionen_als_json() {
        let p = Pos { s: 3, b: 4, o: 5 };
        assert_eq!(pos_of(&pos_json(p)), Some(p));
        assert_eq!(pos_of(&json!({"s": 1})), None);
    }
}
