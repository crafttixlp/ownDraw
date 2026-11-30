//! Druckerwahl und Druckereigenschaften: Druckerliste aus der Ausgabe von `lpstat` (Linux/macOS) bzw. PowerShell
//! (Windows) lesen und die Argumente für `lp` bauen (Drucker, Papierschacht, beidseitig, Farbe). Gestartet werden die
//! Programme von der Plattform; hier steht nur die reine Auswertung, damit sie ohne Drucker testbar ist.

/// Beidseitiger Druck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Duplex {
    /// Einstellung des Druckers.
    #[default]
    Default,
    Off,
    /// Wenden an der langen Kante.
    LongEdge,
    /// Wenden an der kurzen Kante.
    ShortEdge,
}

/// Farbdruck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    /// Einstellung des Druckers.
    #[default]
    Default,
    Color,
    Gray,
}

/// Druckereigenschaften eines Auftrags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrintProps {
    /// Name des Druckers (leer = Standarddrucker des Systems).
    pub printer: String,
    /// Papierschacht aus der Seitenvorlage (leer = Vorgabe des Druckers).
    pub tray: String,
    pub duplex: Duplex,
    pub color: ColorMode,
}

/// Ist der Name als Druckername brauchbar (nicht leer, kein Steuerzeichen, beginnt nicht mit „-“)?
pub fn valid_printer(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && !n.starts_with('-') && n.chars().all(|c| !c.is_control()) && n.chars().count() <= 200
}

/// Die Druckerliste aus `lpstat -a`: je Zeile „Name accepting requests since …“. Zeilen ohne Drucker (Fehler) entfallen.
pub fn parse_lpstat(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in out.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with("lpstat:") {
            continue;
        }
        // Name steht vor „ accepting“ bzw. „ not accepting“ (Namen dürfen kein Leerzeichen enthalten)
        let name = l.split_whitespace().next().unwrap_or("");
        if valid_printer(name) && !v.iter().any(|x| x == name) {
            v.push(name.to_string());
        }
    }
    v
}

/// Der Standarddrucker aus `lpstat -d` („system default destination: Name“; „no system default destination“ = keiner).
pub fn parse_default(out: &str) -> Option<String> {
    out.lines().find_map(|l| l.split_once("default destination:")).map(|(_, n)| n.trim().to_string()).filter(|n| valid_printer(n))
}

/// Eine Druckerliste mit einem Namen je Zeile (PowerShell `Get-Printer`).
pub fn parse_lines(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in out.lines() {
        let n = l.trim();
        if valid_printer(n) && !v.iter().any(|x| x == n) {
            v.push(n.to_string());
        }
    }
    v
}

/// Wert für `InputSlot` aus dem Namen des Papierschachts der Seitenvorlage.
pub fn input_slot(tray: &str) -> Option<String> {
    let t = tray.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_lowercase();
    let slot = if lower.contains("manuell") {
        "Manual".to_string()
    } else if let Some(n) = lower.strip_prefix("schacht ").and_then(|r| r.trim().parse::<u32>().ok()) {
        format!("Tray{n}")
    } else {
        // anderer Name (vom Drucker): nur unbedenkliche Zeichen
        let s: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect();
        if s.is_empty() {
            return None;
        }
        s
    };
    Some(slot)
}

impl PrintProps {
    /// Argumente für `lp` (ohne Dateiname): `-d Drucker`, `-n Exemplare` und `-o …`.
    pub fn lp_args(&self) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        if valid_printer(&self.printer) {
            a.push("-d".into());
            a.push(self.printer.trim().to_string());
        }
        if let Some(s) = input_slot(&self.tray) {
            a.push("-o".into());
            a.push(format!("InputSlot={s}"));
        }
        let sides = match self.duplex {
            Duplex::Default => None,
            Duplex::Off => Some("one-sided"),
            Duplex::LongEdge => Some("two-sided-long-edge"),
            Duplex::ShortEdge => Some("two-sided-short-edge"),
        };
        if let Some(s) = sides {
            a.push("-o".into());
            a.push(format!("sides={s}"));
        }
        let col = match self.color {
            ColorMode::Default => None,
            ColorMode::Color => Some("color"),
            ColorMode::Gray => Some("monochrome"),
        };
        if let Some(c) = col {
            a.push("-o".into());
            a.push(format!("print-color-mode={c}"));
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn druckerliste_aus_lpstat_lesen() {
        let out = "Büro_Laser accepting requests since Mon 01 Jan 2026\nPDF not accepting requests since Tue\nlpstat: Fehler\n\n-evil accepting requests\n";
        assert_eq!(parse_lpstat(out), vec!["Büro_Laser".to_string(), "PDF".to_string()]);
        assert!(parse_lpstat("").is_empty());
    }

    #[test]
    fn standarddrucker_lesen() {
        assert_eq!(parse_default("system default destination: Laser1\n"), Some("Laser1".into()));
        assert_eq!(parse_default("no system default destination\n"), None);
    }

    #[test]
    fn zeilenliste_ohne_doppelte_und_leere() {
        assert_eq!(parse_lines("A\r\n\r\nB\nA\n-x\n"), vec!["A".to_string(), "B".to_string()]);
    }

    #[test]
    fn papierschacht_wird_zu_inputslot() {
        assert_eq!(input_slot("Schacht 2").as_deref(), Some("Tray2"));
        assert_eq!(input_slot("Manueller Einzug").as_deref(), Some("Manual"));
        assert_eq!(input_slot("Upper;rm -rf").as_deref(), Some("Upperrm-rf"));
        assert_eq!(input_slot("  "), None);
        assert_eq!(input_slot("§§"), None);
    }

    #[test]
    fn lp_argumente_vollstaendig() {
        let p = PrintProps { printer: "Laser1".into(), tray: "Schacht 1".into(), duplex: Duplex::LongEdge, color: ColorMode::Gray };
        assert_eq!(p.lp_args(), ["-d", "Laser1", "-o", "InputSlot=Tray1", "-o", "sides=two-sided-long-edge", "-o", "print-color-mode=monochrome"]);
        assert!(PrintProps::default().lp_args().is_empty());
        // ungültiger Name wird nicht übergeben
        assert!(PrintProps { printer: "-x".into(), ..Default::default() }.lp_args().is_empty());
    }
}
