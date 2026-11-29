//! Dialog „Tastenkürzel“: Kürzel suchen, ändern, entfernen und zurücksetzen. Die Änderungen werden gespeichert und
//! gelten sofort für Tastatur, Menüs und Hinweistexte.

use super::*;
use super::super::super::exec;
use egui::{Key, Modifiers};

/// Schreibt ein Kürzel im Format der Befehlsliste („Strg+Umschalt+F3“); `None`, wenn es als Kürzel nicht taugt
/// (Buchstabe ohne Zusatztaste, Enter/Tab/Esc ohne Zusatztaste).
pub fn format_shortcut(m: Modifiers, key: Key) -> Option<String> {
    let name = match key {
        Key::Plus => "+".to_string(),
        Key::Equals => "+".to_string(),
        Key::Minus => "-".to_string(),
        Key::OpenBracket => "[".to_string(),
        Key::CloseBracket => "]".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Escape => "Esc".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Space => "Leertaste".to_string(),
        Key::ArrowDown => "Unten".to_string(),
        Key::ArrowUp => "Oben".to_string(),
        Key::ArrowLeft => "Links".to_string(),
        Key::ArrowRight => "Rechts".to_string(),
        Key::PageUp => "Bild↑".to_string(),
        Key::PageDown => "Bild↓".to_string(),
        Key::Backspace => "Rücktaste".to_string(),
        Key::Delete => "Entf".to_string(),
        Key::Insert => "Einfg".to_string(),
        Key::Home => "Pos1".to_string(),
        Key::End => "Ende".to_string(),
        k => k.name().to_string(),
    };
    let fkey = name.len() >= 2 && name.starts_with('F') && name[1..].chars().all(|c| c.is_ascii_digit());
    let any = m.command || m.ctrl || m.alt || m.shift;
    if !any && !fkey {
        return None;
    }
    if m.shift && !m.command && !m.ctrl && !m.alt && !fkey {
        // Umschalt allein ergibt nur Großbuchstaben
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    if m.command || m.ctrl {
        parts.push("Strg");
    }
    if m.shift {
        parts.push("Umschalt");
    }
    if m.alt {
        parts.push("Alt");
    }
    let mut s = parts.join("+");
    if !s.is_empty() {
        s.push('+');
    }
    s.push_str(&name);
    exec::parse_keys(&s).map(|_| s)
}

#[derive(Default)]
pub struct ShortcutsDlg {
    q: String,
    sel: Option<&'static str>,
    recording: bool,
    /// Zuletzt aufgenommenes Kürzel, das mit einem anderen Befehl kollidiert: (Kürzel, anderer Befehlsname).
    clash: Option<(String, &'static str)>,
}

/// Wem gehört das Kürzel `keys` (außer `except`)?
fn owner_of(keys: &str, except: &str) -> Option<&'static cmd::Info> {
    cmd::CMDS.iter().find(|i| i.name != except && cmd::keys_of(i).eq_ignore_ascii_case(keys) && !keys.is_empty())
}

fn apply(w: &mut Writer, sh: &mut Shared, name: &str, keys: Option<&str>) {
    w.opts.set_key(name, keys);
    cmd::set_key_overrides(&w.opts.keys);
    w.opts.save(sh);
}

impl Dialog for ShortcutsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        // Aufnahme: nächste Taste mit Zusatztaste
        if self.recording {
            let hit = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }));
            if let (Some((k, m)), Some(name)) = (hit, self.sel) {
                if k == Key::Escape && !m.any() {
                    self.recording = false;
                } else if let Some(s) = format_shortcut(m, k) {
                    match owner_of(&s, name) {
                        Some(o) => self.clash = Some((s, o.name)),
                        None => {
                            apply(w, sh, name, Some(&s));
                            self.clash = None;
                        }
                    }
                    self.recording = false;
                }
            }
        }
        let q = self.q.trim().to_lowercase();
        let mut chosen: Option<&'static str> = None;
        let mut action: Option<(&'static str, Option<String>)> = None;
        let mut reset_all = false;
        let mut start_rec = false;
        let done = widgets::Dlg::new("w-shortcuts", "Tastenkürzel").width(super::help_width(ctx, 640.0)).ok("").cancel("Schließen").extra(&["Alle zurücksetzen"]).show(ctx, |ui| {
            widgets::text(ui, &mut self.q, "Befehl oder Kürzel suchen, z. B. „fett“ oder „Strg+H“");
            egui::ScrollArea::vertical().id_salt("w-keys-list").max_height(260.0).show(ui, |ui| {
                let mut n = 0;
                for i in cmd::CMDS.iter() {
                    let keys = cmd::keys_of(i);
                    if !q.is_empty() && !(i.name.to_lowercase().contains(&q) || keys.to_lowercase().contains(&q) || i.find.contains(&q)) {
                        continue;
                    }
                    n += 1;
                    if n > 250 {
                        dim(ui, "Weitere Befehle: Suche eingrenzen …");
                        break;
                    }
                    let on = self.sel == Some(i.name);
                    let changed = w.opts.key_of(i.name).is_some();
                    ui.horizontal(|ui| {
                        if ui.selectable_label(on, RichText::new(i.name).size(fs::BODY)).clicked() {
                            chosen = Some(i.name);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let t = if keys.is_empty() { "–" } else { keys };
                            ui.label(RichText::new(t).size(fs::BODY).strong().color(c(if changed { pal().accent } else { pal().dim })));
                        });
                    });
                }
                if n == 0 {
                    widgets::hint(ui, "Kein Befehl gefunden.");
                }
            });
            if let Some(name) = self.sel {
                widgets::group(ui, name, |ui| {
                    let cur = cmd::CMDS.iter().find(|i| i.name == name).map(cmd::keys_of).unwrap_or("");
                    let def = cmd::CMDS.iter().find(|i| i.name == name).map(|i| i.keys).unwrap_or("");
                    ui.label(RichText::new(format!("Aktuell: {}   Vorgabe: {}", if cur.is_empty() { "kein Kürzel" } else { cur }, if def.is_empty() { "keines" } else { def })).size(fs::SMALL).color(c(pal().dim)));
                    if self.recording {
                        ui.label(RichText::new("Drücke jetzt die gewünschte Tastenkombination (Esc bricht ab) …").size(fs::BODY).color(c(pal().accent)));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if style::outline_btn(ui, if self.recording { "Aufnahme läuft" } else { "Neues Kürzel aufnehmen" }, 30.0).clicked() {
                            start_rec = true;
                        }
                        if style::outline_btn(ui, "Entfernen", 30.0).clicked() {
                            action = Some((name, Some(String::new())));
                        }
                        if style::outline_btn(ui, "Zurücksetzen", 30.0).clicked() {
                            action = Some((name, None));
                        }
                    });
                    if let Some((k, other)) = &self.clash {
                        ui.label(RichText::new(format!("„{k}“ gehört schon zu „{other}“.")).size(fs::SMALL).color(c(pal().danger_text)));
                        if style::danger_btn(ui, "Trotzdem hierher verschieben", 30.0).clicked() {
                            action = Some((name, Some(k.clone())));
                        }
                    }
                });
            } else {
                widgets::hint(ui, "Wähle einen Befehl, um sein Kürzel zu ändern. Geänderte Kürzel sind farbig. Sie gelten für alle OwnWrite-Dokumente.");
            }
        });
        if let Some(n) = chosen {
            self.sel = Some(n);
            self.recording = false;
            self.clash = None;
        }
        if start_rec {
            self.recording = !self.recording;
            self.clash = None;
        }
        if let Some((name, k)) = action {
            if let (Some(keys), Some((ck, _))) = (&k, &self.clash) {
                // Kollision auflösen: das Kürzel beim anderen Befehl entfernen
                if keys == ck {
                    if let Some(o) = owner_of(keys, name) {
                        apply(w, sh, o.name, Some(""));
                    }
                }
            }
            apply(w, sh, name, k.as_deref());
            self.clash = None;
        }
        match done {
            widgets::Done::Extra(_) => {
                reset_all = true;
                true
            }
            widgets::Done::Open => true,
            _ => false,
        }
        .then(|| {
            if reset_all {
                w.opts.keys.clear();
                cmd::set_key_overrides(&w.opts.keys);
                w.opts.save(sh);
            }
        })
        .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kuerzel_schreiben_und_lesen() {
        assert_eq!(format_shortcut(Modifiers::COMMAND, Key::B).as_deref(), Some("Strg+B"));
        assert_eq!(format_shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::F3).as_deref(), Some("Strg+Umschalt+F3"));
        assert_eq!(format_shortcut(Modifiers::NONE, Key::F7).as_deref(), Some("F7"));
        assert_eq!(format_shortcut(Modifiers::NONE, Key::A), None);
        assert_eq!(format_shortcut(Modifiers::SHIFT, Key::A), None);
        assert_eq!(format_shortcut(Modifiers::ALT, Key::Num1).as_deref(), Some("Alt+1"));
        assert_eq!(format_shortcut(Modifiers::COMMAND, Key::Plus).as_deref(), Some("Strg++"));
        // alle Vorgaben lassen sich schreiben und wieder lesen
        for i in cmd::CMDS.iter().filter(|i| !i.keys.is_empty()) {
            if let Some(k) = exec::parse_keys(i.keys) {
                let back = format_shortcut(k.modifiers, k.logical_key);
                if let Some(b) = back {
                    assert_eq!(exec::parse_keys(&b), Some(k), "{}", i.keys);
                }
            }
        }
    }
}
