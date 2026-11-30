//! XML-Formulardokument (XForms): Datenmodelle mit Instanzen (XML-Baum), Bindungen und Übermittlungen.
//!
//! * Eine **Instanz** ist ein kleiner XML-Baum ([`XNode`]); die Steuerelemente schreiben über ihre Bindung
//!   ([`Control::bind`]) hinein ([`sync_from_controls`]), der Datennavigator ändert Werte direkt ([`set_bind_value`],
//!   danach [`sync_to_controls`]).
//! * Eine **Bindung** verknüpft einen Pfad (kleine XPath-Teilmenge: `/daten/name`, `name`, `adresse/ort`, `@art`,
//!   `../x`, `.`, `[2]`, `instance('Instanz2')/…`) mit Datentyp, Pflicht, Schreibschutz, Bedingung (relevant),
//!   Gültigkeitsbedingung und Berechnung. Ausdrücke wie `. > 0 and ../art = 'privat'` werden in die Ausdrücke von
//!   [`super::cond`] übersetzt; Unbekanntes gilt als erfüllt bzw. leer – nie eine Panik.
//! * Eine **Übermittlung** beschreibt Ziel (Adresse oder Datei), Methode und den übermittelten Teilbaum
//!   ([`XModel::submission_xml`]); nicht relevante Knoten fallen dabei weg.
//! * ODF: `office:forms/xforms:model` lesen ([`from_odf`]) und schreiben ([`to_odf`]).

use super::model::*;
use serde::{Deserialize, Serialize};

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 50_000;

/// Knoten einer Instanz: Element mit Attributen, Text und Kindern.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XNode {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<(String, String)>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kids: Vec<XNode>,
}

impl XNode {
    pub fn elem(name: &str) -> XNode {
        XNode { name: xml_name(name), ..Default::default() }
    }

    fn nth(&self, name: &str, idx: usize) -> Option<&XNode> {
        self.kids.iter().filter(|k| k.name == name).nth(idx.saturating_sub(1))
    }

    fn nth_mut_or_new(&mut self, name: &str, idx: usize) -> &mut XNode {
        let idx = idx.clamp(1, 1000);
        let have = self.kids.iter().filter(|k| k.name == name).count();
        for _ in have..idx {
            self.kids.push(XNode::elem(name));
        }
        let pos = self.kids.iter().enumerate().filter(|(_, k)| k.name == name).nth(idx - 1).map(|(i, _)| i).unwrap_or(0);
        &mut self.kids[pos]
    }

    /// Anzahl der Knoten im Teilbaum (begrenzt die Rekursion bei kaputten Daten nicht – dafür sorgt [`MAX_DEPTH`]).
    pub fn count(&self) -> usize {
        1 + self.kids.iter().map(XNode::count).sum::<usize>()
    }

    /// Schreibt den Teilbaum als XML.
    pub fn write(&self, out: &mut String, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let name = if self.name.is_empty() { "daten".to_string() } else { xml_name(&self.name) };
        out.push('<');
        out.push_str(&name);
        for (k, v) in &self.attrs {
            out.push_str(&format!(" {}=\"{}\"", xml_name(k), esc(v)));
        }
        if self.text.is_empty() && self.kids.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        out.push_str(&esc(&self.text));
        for k in &self.kids {
            k.write(out, depth + 1);
        }
        out.push_str(&format!("</{name}>"));
    }

    pub fn to_xml(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, 0);
        s
    }

    /// Liest einen XML-Text als Baum (Namensräume fallen weg, nur Ortsnamen).
    pub fn parse(xml: &str) -> Result<XNode, String> {
        let opt = roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() };
        let d = roxmltree::Document::parse_with_options(xml, opt).map_err(|e| format!("Kein gültiges XML: {e}"))?;
        let mut n = 0;
        Ok(from_rox(d.root_element(), 0, &mut n))
    }
}

fn from_rox(n: roxmltree::Node, depth: usize, count: &mut usize) -> XNode {
    *count += 1;
    let mut x = XNode { name: n.tag_name().name().to_string(), ..Default::default() };
    for a in n.attributes() {
        x.attrs.push((a.name().to_string(), a.value().to_string()));
    }
    if depth > MAX_DEPTH {
        return x;
    }
    for c in n.children() {
        if c.is_text() {
            let t = c.text().unwrap_or("");
            if !t.trim().is_empty() {
                x.text.push_str(t.trim());
            }
        } else if c.is_element() && *count < MAX_NODES {
            x.kids.push(from_rox(c, depth + 1, count));
        }
    }
    x
}

/// Gültiger XML-Name (Leerzeichen und Sonderzeichen werden „_“, Ziffer am Anfang bekommt „_“ davor).
pub fn xml_name(s: &str) -> String {
    let mut o: String = s.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') { c } else { '_' }).collect();
    if o.is_empty() {
        return "_".into();
    }
    if o.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        o.insert(0, '_');
    }
    o
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Instanz: Kennung und XML-Baum.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XInstance {
    pub id: String,
    pub root: XNode,
    /// Externe Quelle (nur zur Information, wird mitgeschrieben).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub src: String,
}

/// Bindung: Pfad und Eigenschaften des Knotens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XBind {
    pub id: String,
    /// Pfad des Knotens (`nodeset`).
    pub path: String,
    /// Datentyp (`xsd:string`, `xsd:integer`, `xsd:decimal`, `xsd:boolean`, `xsd:date`, `xsd:time`, `xsd:anyURI`,
    /// `xforms:email` …); leer = Text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub typ: String,
    pub required: bool,
    pub readonly: bool,
    /// Bedingung (relevant): nur wenn erfüllt, zählt der Knoten (leer = immer).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub relevant: String,
    /// Gültigkeitsbedingung (constraint), leer = keine.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub constraint: String,
    /// Berechnung (calculate): der Wert ergibt sich aus dem Ausdruck.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub calculate: String,
}

/// Übermittlung.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XSubmission {
    pub id: String,
    /// Ziel: Adresse (http/https) oder Dateiname.
    pub action: String,
    /// „post“, „put“ oder „get“.
    pub method: String,
    /// Übermittelter Teilbaum (Pfad, leer = ganze Instanz).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Statt `path`: Kennung einer Bindung.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bind: String,
    /// Was mit der Antwort geschieht: „none“, „all“, „instance“.
    pub replace: String,
    /// Instanz, die eine Antwort ersetzt (leer = erste).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instance: String,
}

/// Datenmodell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XModel {
    pub id: String,
    pub instances: Vec<XInstance>,
    pub binds: Vec<XBind>,
    pub subs: Vec<XSubmission>,
}

/// Datentypen für die Auswahl: (Wert, Bezeichnung).
pub const TYPES: [(&str, &str); 10] = [
    ("", "Text"),
    ("xsd:string", "Zeichenkette"),
    ("xsd:integer", "Ganzzahl"),
    ("xsd:decimal", "Dezimalzahl"),
    ("xsd:double", "Gleitkommazahl"),
    ("xsd:boolean", "Wahrheitswert"),
    ("xsd:date", "Datum"),
    ("xsd:time", "Uhrzeit"),
    ("xsd:anyURI", "Adresse (URI)"),
    ("xforms:email", "E-Mail-Adresse"),
];

/// Ort eines Knotens: Instanz, Elementschritte unter der Wurzel (Name, Nummer ab 1), Attribut.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loc {
    pub inst: usize,
    pub els: Vec<(String, usize)>,
    pub attr: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    El(String, usize),
    Attr(String),
    Parent,
    Here,
}

/// Zerlegt einen Pfad: (Instanzkennung, absolut, Schritte).
fn parse_path(s: &str) -> Option<(Option<String>, bool, Vec<Step>)> {
    let mut s = s.trim();
    let mut inst = None;
    if let Some(rest) = s.strip_prefix("instance(") {
        let close = rest.find(')')?;
        let id = rest[..close].trim().trim_matches(|c| c == '\'' || c == '"').to_string();
        inst = Some(id);
        s = &rest[close + 1..];
        // instance('x') zeigt auf die Wurzel; was folgt, ist relativ dazu
        let steps = steps_of(s.trim_start_matches('/'))?;
        return Some((inst, false, steps));
    }
    let abs = s.starts_with('/');
    let mut steps = steps_of(s.trim_start_matches('/'))?;
    if abs && matches!(steps.first(), Some(Step::El(..))) {
        // erster Schritt ist die Wurzel selbst
        steps.remove(0);
    }
    Some((inst, abs, steps))
}

fn steps_of(s: &str) -> Option<Vec<Step>> {
    let mut v = Vec::new();
    for part in s.split('/') {
        let p = part.trim();
        if p.is_empty() || p == "." || p == "text()" {
            if p == "." {
                v.push(Step::Here);
            }
            continue;
        }
        if p == ".." {
            v.push(Step::Parent);
            continue;
        }
        if let Some(a) = p.strip_prefix('@') {
            if a.is_empty() {
                return None;
            }
            v.push(Step::Attr(a.to_string()));
            continue;
        }
        let (name, idx) = match p.find('[') {
            Some(i) => {
                let n = p[i + 1..].trim_end_matches(']').trim().parse::<usize>().ok()?;
                (p[..i].trim(), n.max(1))
            }
            None => (p, 1),
        };
        let name = name.rsplit(':').next().unwrap_or(name);
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '\'' | '"' | '=' | '<' | '>')) {
            return None;
        }
        v.push(Step::El(name.to_string(), idx));
    }
    Some(v)
}

impl XModel {
    /// Neues Modell mit einer Instanz `<daten/>` und einer Übermittlung.
    pub fn new(n: usize) -> XModel {
        XModel {
            id: format!("Modell{n}"),
            instances: vec![XInstance { id: "Instanz1".into(), root: XNode::elem("daten"), src: String::new() }],
            binds: Vec::new(),
            subs: vec![XSubmission { id: "Übermittlung1".into(), action: "daten.xml".into(), method: "post".into(), replace: "none".into(), ..Default::default() }],
        }
    }

    fn inst_index(&self, id: &str) -> Option<usize> {
        self.instances.iter().position(|i| i.id == id)
    }

    /// Löst einen Pfad auf; `ctx` = Kontextknoten für relative Pfade (sonst die Wurzel der ersten Instanz).
    pub fn resolve(&self, path: &str, ctx: Option<&Loc>) -> Option<Loc> {
        let (inst, abs, steps) = parse_path(path)?;
        let mut loc = match (&inst, abs, ctx) {
            (Some(id), _, _) => Loc { inst: self.inst_index(id)?, ..Default::default() },
            (None, true, c) => Loc { inst: c.map(|c| c.inst).unwrap_or(0), ..Default::default() },
            (None, false, Some(c)) => c.clone(),
            (None, false, None) => Loc::default(),
        };
        if loc.inst >= self.instances.len() {
            return None;
        }
        for st in steps {
            if loc.attr.is_some() && st != Step::Parent && st != Step::Here {
                return None;
            }
            match st {
                Step::Here => {}
                Step::Parent => {
                    if loc.attr.take().is_none() {
                        loc.els.pop();
                    }
                }
                Step::El(n, i) => {
                    if loc.els.len() >= MAX_DEPTH {
                        return None;
                    }
                    loc.els.push((n, i));
                }
                Step::Attr(a) => loc.attr = Some(a),
            }
        }
        Some(loc)
    }

    fn node(&self, loc: &Loc) -> Option<&XNode> {
        let mut n = &self.instances.get(loc.inst)?.root;
        for (name, i) in &loc.els {
            n = n.nth(name, *i)?;
        }
        Some(n)
    }

    /// Wert am Ort (Text des Elements bzw. Wert des Attributs).
    pub fn value_at(&self, loc: &Loc) -> Option<String> {
        let n = self.node(loc)?;
        match &loc.attr {
            Some(a) => n.attrs.iter().find(|(k, _)| k == a).map(|(_, v)| v.clone()),
            None => Some(n.text.clone()),
        }
    }

    /// Setzt den Wert; fehlende Elemente und Attribute werden angelegt. `false`, wenn die Instanz fehlt.
    pub fn set_at(&mut self, loc: &Loc, v: &str) -> bool {
        let Some(inst) = self.instances.get_mut(loc.inst) else { return false };
        if inst.root.count() > MAX_NODES {
            return false;
        }
        let mut n = &mut inst.root;
        for (name, i) in &loc.els {
            n = n.nth_mut_or_new(name, *i);
        }
        match &loc.attr {
            Some(a) => match n.attrs.iter_mut().find(|(k, _)| k == a) {
                Some(kv) => kv.1 = v.to_string(),
                None => n.attrs.push((xml_name(a), v.to_string())),
            },
            None => n.text = v.to_string(),
        }
        true
    }

    pub fn get(&self, path: &str) -> Option<String> {
        self.value_at(&self.resolve(path, None)?)
    }

    pub fn set(&mut self, path: &str, v: &str) -> bool {
        match self.resolve(path, None) {
            Some(l) => self.set_at(&l, v),
            None => false,
        }
    }

    pub fn bind(&self, id: &str) -> Option<&XBind> {
        self.binds.iter().find(|b| b.id == id)
    }

    /// Ort einer Bindung.
    pub fn bind_loc(&self, b: &XBind) -> Option<Loc> {
        self.resolve(&b.path, None)
    }

    /// Wertet einen Ausdruck im Kontext `ctx` aus (`None` = nicht auswertbar).
    pub fn eval(&self, expr: &str, ctx: &Loc) -> Option<super::cond::Val> {
        let (src, paths) = translate(expr)?;
        let var = |name: &str| -> Option<String> {
            let i: usize = name.strip_prefix("xfv")?.parse().ok()?;
            let p = paths.get(i)?;
            self.resolve(p, Some(ctx)).and_then(|l| self.value_at(&l)).or(Some(String::new()))
        };
        super::cond::eval(&src, &var)
    }

    /// Ist die Bindung relevant (Bedingung leer oder erfüllt)?
    pub fn relevant(&self, b: &XBind) -> bool {
        if b.relevant.trim().is_empty() {
            return true;
        }
        match self.bind_loc(b) {
            Some(l) => self.eval(&b.relevant, &l).is_none_or(|v| v.truthy()),
            None => true,
        }
    }

    /// Berechnungen ausführen (zweimal, damit einfache Abhängigkeiten aufgehen). Rückgabe: geänderte Knoten.
    pub fn recalc(&mut self) -> usize {
        let mut n = 0;
        for _ in 0..2 {
            let binds: Vec<XBind> = self.binds.iter().filter(|b| !b.calculate.trim().is_empty()).cloned().collect();
            for b in binds {
                let Some(l) = self.bind_loc(&b) else { continue };
                let Some(v) = self.eval(&b.calculate, &l) else { continue };
                let t = v.text();
                if self.value_at(&l).as_deref() != Some(t.as_str()) {
                    self.set_at(&l, &t);
                    n += 1;
                }
            }
        }
        n
    }

    /// Prüft Pflicht, Datentyp und Gültigkeitsbedingung aller relevanten Bindungen: (Bindung, Meldung).
    pub fn validate(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for b in &self.binds {
            if !self.relevant(b) {
                continue;
            }
            let Some(l) = self.bind_loc(b) else { continue };
            let v = self.value_at(&l).unwrap_or_default();
            let name = if b.id.is_empty() { b.path.clone() } else { b.id.clone() };
            if b.required && v.trim().is_empty() {
                out.push((name, "Pflichtangabe fehlt".into()));
                continue;
            }
            if !v.trim().is_empty() && !type_ok(&b.typ, v.trim()) {
                let tl = TYPES.iter().find(|(t, _)| *t == b.typ).map(|(_, l)| *l).unwrap_or(b.typ.as_str());
                out.push((name, format!("Kein gültiger Wert ({tl})")));
                continue;
            }
            if !b.constraint.trim().is_empty() && !v.trim().is_empty() && self.eval(&b.constraint, &l).is_some_and(|x| !x.truthy()) {
                out.push((name, "Gültigkeitsbedingung nicht erfüllt".into()));
            }
        }
        out
    }

    /// XML der Übermittlung `i` (ohne nicht relevante Knoten). Fehler: die Meldungen von [`XModel::validate`].
    pub fn submission_xml(&self, i: usize) -> Result<String, Vec<(String, String)>> {
        let errs = self.validate();
        if !errs.is_empty() {
            return Err(errs);
        }
        let sub = self.subs.get(i).cloned().unwrap_or_default();
        let mut m = self.clone();
        // nicht relevante Knoten entfernen (tiefste zuerst, damit Nummern stimmen)
        let mut drop: Vec<Loc> = self.binds.iter().filter(|b| !self.relevant(b)).filter_map(|b| self.bind_loc(b)).collect();
        drop.sort_by_key(|l| std::cmp::Reverse(l.els.len()));
        for l in drop {
            m.remove_at(&l);
        }
        let path = if !sub.bind.trim().is_empty() { self.bind(sub.bind.trim()).map(|b| b.path.clone()).unwrap_or_default() } else { sub.path.clone() };
        let node = if path.trim().is_empty() {
            m.instances.first().map(|x| x.root.clone())
        } else {
            m.resolve(&path, None).filter(|l| l.attr.is_none()).and_then(|l| m.node(&l).cloned())
        }
        .unwrap_or_else(|| XNode::elem("daten"));
        Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}\n", node.to_xml()))
    }

    fn remove_at(&mut self, loc: &Loc) {
        let Some(inst) = self.instances.get_mut(loc.inst) else { return };
        let mut n = &mut inst.root;
        if loc.attr.is_none() && loc.els.is_empty() {
            return;
        }
        let upto = if loc.attr.is_some() { loc.els.len() } else { loc.els.len() - 1 };
        for (name, i) in &loc.els[..upto] {
            let Some(pos) = n.kids.iter().enumerate().filter(|(_, k)| k.name == *name).nth(i.saturating_sub(1)).map(|(p, _)| p) else { return };
            n = &mut n.kids[pos];
        }
        match &loc.attr {
            Some(a) => n.attrs.retain(|(k, _)| k != a),
            None => {
                let (name, i) = &loc.els[loc.els.len() - 1];
                if let Some(pos) = n.kids.iter().enumerate().filter(|(_, k)| k.name == *name).nth(i.saturating_sub(1)).map(|(p, _)| p) {
                    n.kids.remove(pos);
                }
            }
        }
    }

    /// Legt ein Element unter der Wurzel der ersten Instanz und eine Bindung dazu an. Rückgabe: Kennung der Bindung.
    pub fn add_field(&mut self, name: &str) -> String {
        if self.instances.is_empty() {
            self.instances.push(XInstance { id: "Instanz1".into(), root: XNode::elem("daten"), src: String::new() });
        }
        let el = xml_name(if name.trim().is_empty() { "feld" } else { name });
        let mut id = el.clone();
        let mut k = 2;
        while self.binds.iter().any(|b| b.id == id) {
            id = format!("{el}{k}");
            k += 1;
        }
        let root = self.instances[0].root.name.clone();
        if !self.instances[0].root.kids.iter().any(|x| x.name == el) && self.instances[0].root.count() < MAX_NODES {
            self.instances[0].root.kids.push(XNode::elem(&el));
        }
        self.binds.push(XBind { id: id.clone(), path: format!("/{root}/{el}"), typ: "xsd:string".into(), ..Default::default() });
        id
    }
}

/// Passt der Wert zum Datentyp?
pub fn type_ok(typ: &str, v: &str) -> bool {
    let t = typ.rsplit(':').next().unwrap_or(typ);
    match t {
        "integer" | "int" | "long" | "short" | "nonNegativeInteger" | "positiveInteger" => {
            let ok = v.trim_start_matches(['-', '+']).chars().all(|c| c.is_ascii_digit()) && v.trim_start_matches(['-', '+']).len() > 0;
            ok && match t {
                "nonNegativeInteger" => !v.starts_with('-'),
                "positiveInteger" => !v.starts_with('-') && v.trim_start_matches(['+', '0']).len() > 0,
                _ => true,
            }
        }
        "decimal" | "double" | "float" => super::cond::parse_num(v).is_some(),
        "boolean" => matches!(v, "true" | "false" | "1" | "0"),
        "date" => {
            let b = v.as_bytes();
            v.len() == 10 && b[4] == b'-' && b[7] == b'-' && v[..4].parse::<u32>().is_ok() && v[5..7].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m)) && v[8..10].parse::<u32>().is_ok_and(|d| (1..=31).contains(&d))
        }
        "time" => {
            let p: Vec<&str> = v.split(':').collect();
            (2..=3).contains(&p.len()) && p[0].parse::<u32>().is_ok_and(|h| h < 24) && p[1].parse::<u32>().is_ok_and(|m| m < 60) && p.get(2).is_none_or(|s| s.split('.').next().unwrap_or("").parse::<u32>().is_ok_and(|s| s < 61))
        }
        "anyURI" => !v.contains(char::is_whitespace),
        "email" => {
            let mut it = v.split('@');
            matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None) if !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.'))
        }
        _ => true,
    }
}

/// Übersetzt einen XPath-artigen Ausdruck in einen Ausdruck für [`super::cond`]: Pfade werden Variablen `xfv0`, `xfv1` …
fn translate(expr: &str) -> Option<(String, Vec<String>)> {
    let ch: Vec<char> = expr.chars().collect();
    if ch.len() > 4000 {
        return None;
    }
    let mut out = String::new();
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    let path_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | '@' | ':' | '-');
    while i < ch.len() {
        let c = ch[i];
        if c.is_whitespace() {
            out.push(' ');
            i += 1;
            continue;
        }
        if c == '\'' || c == '"' {
            let mut j = i + 1;
            while j < ch.len() && ch[j] != c {
                j += 1;
            }
            let lit: String = ch[(i + 1).min(ch.len())..j.min(ch.len())].iter().collect();
            out.push('"');
            out.push_str(&lit.replace('"', "'"));
            out.push('"');
            i = j + 1;
            continue;
        }
        if c.is_ascii_digit() {
            while i < ch.len() && (ch[i].is_ascii_digit() || ch[i] == '.') {
                out.push(ch[i]);
                i += 1;
            }
            continue;
        }
        match c {
            '(' | ')' | '+' | '*' => {
                out.push(c);
                i += 1;
                continue;
            }
            '=' => {
                out.push_str("==");
                i += 1;
                continue;
            }
            '!' if ch.get(i + 1) == Some(&'=') => {
                out.push_str("!=");
                i += 2;
                continue;
            }
            '<' | '>' => {
                out.push(c);
                if ch.get(i + 1) == Some(&'=') {
                    out.push('=');
                    i += 1;
                }
                i += 1;
                continue;
            }
            '-' => {
                out.push('-');
                i += 1;
                continue;
            }
            '[' | ']' | ',' | '|' | '$' => return None,
            _ => {}
        }
        if !path_char(c) {
            return None;
        }
        // Wort bzw. Pfad (auch instance('…')/…)
        let st = i;
        let mut word = String::new();
        while i < ch.len() && (path_char(ch[i]) || ch[i] == '[' && word.chars().last().is_some_and(|l| l.is_alphanumeric())) {
            if ch[i] == '-' && !(ch.get(i + 1).is_some_and(|n| n.is_alphanumeric()) && word.chars().last().is_some_and(|l| l.is_alphanumeric())) {
                break;
            }
            if ch[i] == '[' {
                while i < ch.len() && ch[i] != ']' {
                    word.push(ch[i]);
                    i += 1;
                }
                if i < ch.len() {
                    word.push(']');
                    i += 1;
                }
                continue;
            }
            word.push(ch[i]);
            i += 1;
        }
        let low = word.to_ascii_lowercase();
        let call = ch.get(i) == Some(&'(');
        match low.as_str() {
            "and" if !call => out.push_str(" AND "),
            "or" if !call => out.push_str(" OR "),
            "div" if !call => out.push_str(" / "),
            "not" if call => out.push_str(" NOT "),
            "true" | "false" if call && ch.get(i + 1) == Some(&')') => {
                out.push_str(if low == "true" { " TRUE " } else { " FALSE " });
                i += 2;
            }
            "instance" if call => {
                let close = ch[i..].iter().position(|c| *c == ')').map(|p| i + p)?;
                let mut p: String = ch[st..=close].iter().collect();
                i = close + 1;
                while i < ch.len() && (path_char(ch[i]) && ch[i] != '-' || ch[i] == '[' || ch[i] == ']') {
                    p.push(ch[i]);
                    i += 1;
                }
                out.push_str(&format!(" xfv{} ", paths.len()));
                paths.push(p);
            }
            _ if call => return None,
            _ => {
                if st == i {
                    return None;
                }
                out.push_str(&format!(" xfv{} ", paths.len()));
                paths.push(word);
            }
        }
    }
    Some((out, paths))
}

// ---------------------------------------------------------------- Dokument

/// Bindung zu einem Schlüssel („Bindung“ im ersten passenden Modell oder „Modell/Bindung“): (Modell, Bindung).
pub fn find_bind(doc: &Doc, key: &str) -> Option<(usize, usize)> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    if let Some((m, b)) = key.split_once('/') {
        if let Some(mi) = doc.xforms.iter().position(|x| x.id == m) {
            if let Some(bi) = doc.xforms[mi].binds.iter().position(|x| x.id == b) {
                return Some((mi, bi));
            }
        }
    }
    doc.xforms.iter().enumerate().find_map(|(mi, m)| m.binds.iter().position(|b| b.id == key).map(|bi| (mi, bi)))
}

/// Wert einer Bindung.
pub fn bind_value(doc: &Doc, key: &str) -> Option<String> {
    let (mi, bi) = find_bind(doc, key)?;
    let m = &doc.xforms[mi];
    m.value_at(&m.bind_loc(&m.binds[bi])?)
}

/// Setzt den Wert einer Bindung (und rechnet das Modell neu).
pub fn set_bind_value(doc: &mut Doc, key: &str, v: &str) -> bool {
    let Some((mi, bi)) = find_bind(doc, key) else { return false };
    let m = &mut doc.xforms[mi];
    let Some(l) = m.bind_loc(&m.binds[bi].clone()) else { return false };
    let ok = m.set_at(&l, v);
    m.recalc();
    ok
}

/// Alle Bindungen als Schlüssel mit Beschriftung (für die Auswahl am Steuerelement).
pub fn bind_keys(doc: &Doc) -> Vec<String> {
    let many = doc.xforms.len() > 1;
    doc.xforms.iter().flat_map(|m| m.binds.iter().map(move |b| if many { format!("{}/{}", m.id, b.id) } else { b.id.clone() })).collect()
}

/// Steuerelemente ▸ Instanzen: gebundene Steuerelemente schreiben ihren Wert hinein; Pflicht und Schreibschutz der
/// Bindung gehen auf das Steuerelement über; danach werden Berechnungen ausgeführt und deren Ergebnisse an die
/// Steuerelemente zurückgegeben. Rückgabe: Anzahl der geschriebenen Werte.
pub fn sync_from_controls(doc: &mut Doc) -> usize {
    if doc.xforms.is_empty() {
        return 0;
    }
    let mut n = 0;
    for f in super::forms::controls(doc) {
        if f.ctl.bind.trim().is_empty() || !super::forms::has_value(f.ctl.kind) {
            continue;
        }
        let Some((mi, bi)) = find_bind(doc, &f.ctl.bind) else { continue };
        let b = doc.xforms[mi].binds[bi].clone();
        if b.calculate.trim().is_empty() {
            let m = &mut doc.xforms[mi];
            if let Some(l) = m.bind_loc(&b) {
                let v = instance_value(&f.ctl);
                if m.value_at(&l).as_deref() != Some(v.as_str()) && m.set_at(&l, &v) {
                    n += 1;
                }
            }
        }
        if f.ctl.required != b.required || f.ctl.readonly != (b.readonly || !b.calculate.trim().is_empty()) {
            let ro = b.readonly || !b.calculate.trim().is_empty();
            super::forms::edit_control(doc, f.pos, |c| {
                c.required = b.required;
                c.readonly = ro;
            });
        }
    }
    let mut calc = 0;
    for m in &mut doc.xforms {
        calc += m.recalc();
    }
    if calc > 0 || doc.xforms.iter().any(|m| m.binds.iter().any(|b| !b.calculate.trim().is_empty())) {
        sync_to_controls(doc);
    }
    n
}

/// Wert eines Steuerelements für die Instanz (Kästchen „true“/„false“).
fn instance_value(c: &Control) -> String {
    match c.kind {
        ControlKind::Check | ControlKind::Radio => if c.value.trim() == "1" { "true".into() } else { "false".into() },
        _ => c.value.clone(),
    }
}

/// Instanzen ▸ Steuerelemente: Werte der Bindungen in die gebundenen Steuerelemente schreiben. Rückgabe: geänderte.
pub fn sync_to_controls(doc: &mut Doc) -> usize {
    let mut n = 0;
    for f in super::forms::controls(doc) {
        if f.ctl.bind.trim().is_empty() || !super::forms::has_value(f.ctl.kind) {
            continue;
        }
        let Some(v) = bind_value(doc, &f.ctl.bind) else { continue };
        let v = match f.ctl.kind {
            ControlKind::Check | ControlKind::Radio => if matches!(v.trim(), "true" | "1") { "1".to_string() } else { "0".to_string() },
            _ => v,
        };
        if f.ctl.value != v {
            super::forms::edit_control(doc, f.pos, |c| c.value = v.clone());
            n += 1;
        }
    }
    n
}

/// Leeres XML-Formulardokument: ein Modell und ein Hinweisabsatz.
pub fn new_document() -> Doc {
    let mut d = Doc::new();
    d.meta.title = "XML-Formular".into();
    d.xforms.push(XModel::new(1));
    d.set.form.name = "XML-Formular".into();
    d
}

// ---------------------------------------------------------------- ODF

/// `office:forms`-Inhalt mit allen Modellen (leer, wenn es keine gibt).
pub fn to_odf(models: &[XModel]) -> String {
    let mut o = String::new();
    for m in models {
        o.push_str(&format!("<xforms:model xmlns:xforms=\"http://www.w3.org/2002/xforms\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" id=\"{}\">", esc(&m.id)));
        for i in &m.instances {
            let src = if i.src.is_empty() { String::new() } else { format!(" src=\"{}\"", esc(&i.src)) };
            o.push_str(&format!("<xforms:instance id=\"{}\"{src}>", esc(&i.id)));
            // Instanzdaten ohne Namensraum
            let mut x = String::new();
            i.root.write(&mut x, 0);
            let x = match x.find(['/', '>', ' ']) {
                Some(p) => format!("{} xmlns=\"\"{}", &x[..p], &x[p..]),
                None => x,
            };
            o.push_str(&x);
            o.push_str("</xforms:instance>");
        }
        for b in &m.binds {
            let mut a = format!(" id=\"{}\" nodeset=\"{}\"", esc(&b.id), esc(&b.path));
            if !b.typ.is_empty() {
                a.push_str(&format!(" type=\"{}\"", esc(&b.typ)));
            }
            if b.required {
                a.push_str(" required=\"true()\"");
            }
            if b.readonly {
                a.push_str(" readonly=\"true()\"");
            }
            for (k, v) in [("relevant", &b.relevant), ("constraint", &b.constraint), ("calculate", &b.calculate)] {
                if !v.trim().is_empty() {
                    a.push_str(&format!(" {k}=\"{}\"", esc(v)));
                }
            }
            o.push_str(&format!("<xforms:bind{a}/>"));
        }
        for s in &m.subs {
            let mut a = format!(" id=\"{}\" action=\"{}\" method=\"{}\" replace=\"{}\"", esc(&s.id), esc(&s.action), esc(if s.method.is_empty() { "post" } else { &s.method }), esc(if s.replace.is_empty() { "none" } else { &s.replace }));
            if !s.path.is_empty() {
                a.push_str(&format!(" ref=\"{}\"", esc(&s.path)));
            }
            if !s.bind.is_empty() {
                a.push_str(&format!(" bind=\"{}\"", esc(&s.bind)));
            }
            if !s.instance.is_empty() {
                a.push_str(&format!(" instance=\"{}\"", esc(&s.instance)));
            }
            o.push_str(&format!("<xforms:submission{a}/>"));
        }
        o.push_str("</xforms:model>");
    }
    o
}

fn attr<'a>(n: roxmltree::Node<'a, '_>, k: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == k).map(|a| a.value())
}

fn expr_true(v: Option<&str>) -> bool {
    match v.map(str::trim) {
        None | Some("") => false,
        Some(x) => !matches!(x, "false()" | "false" | "0"),
    }
}

/// Liest ein `xforms:model`-Element.
pub fn from_odf(n: roxmltree::Node) -> XModel {
    let mut m = XModel { id: attr(n, "id").unwrap_or("Modell1").to_string(), ..Default::default() };
    for c in n.children().filter(|c| c.is_element()) {
        match c.tag_name().name() {
            "instance" => {
                let mut cnt = 0;
                let root = c.children().find(|x| x.is_element()).map(|r| from_rox(r, 0, &mut cnt)).unwrap_or_else(|| XNode::elem("daten"));
                let id = attr(c, "id").map(str::to_string).unwrap_or_else(|| format!("Instanz{}", m.instances.len() + 1));
                m.instances.push(XInstance { id, root, src: attr(c, "src").unwrap_or("").to_string() });
            }
            "bind" => m.binds.push(XBind {
                id: attr(c, "id").unwrap_or("").to_string(),
                path: attr(c, "nodeset").or_else(|| attr(c, "ref")).unwrap_or("").to_string(),
                typ: attr(c, "type").unwrap_or("").to_string(),
                required: expr_true(attr(c, "required")),
                readonly: expr_true(attr(c, "readonly")),
                relevant: attr(c, "relevant").unwrap_or("").to_string(),
                constraint: attr(c, "constraint").unwrap_or("").to_string(),
                calculate: attr(c, "calculate").unwrap_or("").to_string(),
            }),
            "submission" => m.subs.push(XSubmission {
                id: attr(c, "id").unwrap_or("").to_string(),
                action: attr(c, "action").or_else(|| attr(c, "resource")).unwrap_or("").to_string(),
                method: attr(c, "method").unwrap_or("post").to_string(),
                path: attr(c, "ref").unwrap_or("").to_string(),
                bind: attr(c, "bind").unwrap_or("").to_string(),
                replace: attr(c, "replace").unwrap_or("none").to_string(),
                instance: attr(c, "instance").unwrap_or("").to_string(),
            }),
            _ => {}
        }
    }
    m
}

/// Alle Modelle unter `office:forms` eines ODF-Inhalts.
pub fn read_odf(root: roxmltree::Node) -> Vec<XModel> {
    root.descendants().filter(|n| n.is_element() && n.tag_name().name() == "model" && n.parent().is_some_and(|p| p.tag_name().name() == "forms")).take(32).map(from_odf).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modell() -> XModel {
        let mut m = XModel::new(1);
        m.instances[0].root = XNode::parse("<daten><name>Anna</name><adresse art=\"privat\"><ort>Bonn</ort></adresse><alter>30</alter><summe/></daten>").unwrap();
        m.binds.push(XBind { id: "name".into(), path: "/daten/name".into(), required: true, ..Default::default() });
        m.binds.push(XBind { id: "alter".into(), path: "alter".into(), typ: "xsd:integer".into(), constraint: ". >= 18".into(), ..Default::default() });
        m.binds.push(XBind { id: "ort".into(), path: "adresse/ort".into(), relevant: "../@art = 'privat'".into(), ..Default::default() });
        m.binds.push(XBind { id: "summe".into(), path: "summe".into(), calculate: "../alter * 2".into(), ..Default::default() });
        m
    }

    #[test]
    fn pfade_lesen_und_schreiben() {
        let mut m = modell();
        assert_eq!(m.get("/daten/name").as_deref(), Some("Anna"));
        assert_eq!(m.get("adresse/ort").as_deref(), Some("Bonn"));
        assert_eq!(m.get("adresse/@art").as_deref(), Some("privat"));
        assert!(m.set("neu/unter[2]", "x"));
        assert_eq!(m.get("neu/unter[2]").as_deref(), Some("x"));
        assert_eq!(m.get("neu/unter[1]").as_deref(), Some(""));
        assert!(m.set("adresse/@plz", "53111"));
        assert_eq!(m.get("/daten/adresse/@plz").as_deref(), Some("53111"));
        assert_eq!(m.get("instance('Instanz1')/name").as_deref(), Some("Anna"));
        assert!(m.get("instance('fehlt')/name").is_none());
        for kaputt in ["", "/", "a[", "a[x]", "@", "a/@b/c", "((", "a b", "instance(", "../../.."] {
            let _ = m.get(kaputt);
            let _ = m.set(kaputt, "v");
        }
    }

    #[test]
    fn pruefen_berechnen_bedingung() {
        let mut m = modell();
        assert_eq!(m.recalc() > 0, true);
        assert_eq!(m.get("summe").as_deref(), Some("60"));
        assert!(m.validate().is_empty(), "{:?}", m.validate());
        m.set("name", "");
        m.set("alter", "zwölf");
        let e = m.validate();
        assert_eq!(e.len(), 2, "{e:?}");
        m.set("alter", "12");
        assert!(m.validate().iter().any(|(b, t)| b == "alter" && t.contains("Gültigkeit")));
        m.set("adresse/@art", "firma");
        assert!(!m.relevant(&m.binds[2].clone()));
        m.set("name", "Bert");
        m.set("alter", "40");
        let x = m.submission_xml(0).unwrap();
        assert!(x.contains("<name>Bert</name>") && !x.contains("<ort>"), "{x}");
        assert!(type_ok("xsd:date", "2026-11-30") && !type_ok("xsd:date", "30.11.2026"));
        assert!(type_ok("xforms:email", "a@b.de") && !type_ok("xforms:email", "a@b"));
        assert!(type_ok("xsd:boolean", "true") && !type_ok("xsd:boolean", "ja"));
        assert!(type_ok("xsd:time", "12:30") && !type_ok("xsd:time", "25:00"));
        for e in ["", "(", "true()", "not(. = 1)", "string-length(.) > 3", "a[1] = 'x' or b != 2", "'offen", "instance('x')", "1 div 0", "$x"] {
            let _ = m.eval(e, &Loc::default());
        }
        assert!(m.eval("true() and not(false())", &Loc::default()).unwrap().truthy());
    }

    #[test]
    fn steuerelemente_schreiben_in_die_instanz() {
        let mut d = new_document();
        d.xforms[0] = modell();
        let ctl = Control { kind: ControlKind::Text, name: "n".into(), bind: "name".into(), value: "Clara".into(), ..Default::default() };
        let ctl2 = Control { kind: ControlKind::Check, name: "c".into(), bind: "aktiv".into(), value: "1".into(), ..Default::default() };
        d.xforms[0].binds.push(XBind { id: "aktiv".into(), path: "aktiv".into(), typ: "xsd:boolean".into(), ..Default::default() });
        let ctl3 = Control { kind: ControlKind::Number, name: "s".into(), bind: "summe".into(), ..Default::default() };
        let p = d.para_mut(Pos::new(BODY, 0, 0)).unwrap();
        p.runs = vec![Run::inline(Inline::Control(ctl), Attr::default()), Run::inline(Inline::Control(ctl2), Attr::default()), Run::inline(Inline::Control(ctl3), Attr::default())];
        d.repair();
        sync_from_controls(&mut d);
        assert_eq!(bind_value(&d, "name").as_deref(), Some("Clara"));
        assert_eq!(bind_value(&d, "aktiv").as_deref(), Some("true"));
        assert_eq!(bind_value(&d, "Modell1/summe").as_deref(), Some("60"));
        let cs = crate::ownwrite::forms::controls(&d);
        assert_eq!(cs[2].ctl.value, "60");
        assert!(cs[2].ctl.readonly && cs[0].ctl.required);
        assert!(set_bind_value(&mut d, "name", "Dora"));
        sync_to_controls(&mut d);
        assert_eq!(crate::ownwrite::forms::controls(&d)[0].ctl.value, "Dora");
        assert!(!set_bind_value(&mut d, "gibtsnicht", "x"));
        assert_eq!(bind_keys(&d).len(), 5);
    }

    #[test]
    fn odf_rundreise() {
        let mut m = modell();
        m.binds[0].readonly = true;
        m.subs[0].path = "/daten/adresse".into();
        let x = format!("<r xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"><office:forms>{}</office:forms></r>", to_odf(&[m.clone()]));
        let d = roxmltree::Document::parse(&x).unwrap();
        let v = read_odf(d.root_element());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].instances[0].root, m.instances[0].root);
        assert_eq!(v[0].binds, m.binds);
        assert_eq!(v[0].subs, m.subs);
        assert!(XNode::parse("<a><b>").is_err());
        let mut f = XModel::new(2);
        let id = f.add_field("Vor Name");
        assert_eq!(id, "Vor_Name");
        assert_eq!(f.add_field("Vor Name"), "Vor_Name2");
        assert!(f.get("Vor_Name").is_some());
    }
}
