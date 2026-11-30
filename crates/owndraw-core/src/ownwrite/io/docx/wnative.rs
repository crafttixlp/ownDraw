//! Word schreiben, nativer Teil: Diagramme als `c:chart` (mit eingebetteter Tabelle), Formeln als OMML, Schriftgrafik als
//! WordArt-Form (DrawingML-Textverformung) statt als Bild.

use super::util::*;
use crate::math::{Acc, Node};
use crate::ownwrite::chart::{ChartOpts, DataLabel, LegendPos, Stack};
use crate::ownwrite::model::ChartKind;
use std::io::{Cursor, Write};

// ---------------------------------------------------------------- OMML

fn run(text: &str, sty: Option<&str>, nor: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut pr = String::new();
    if nor {
        pr.push_str("<m:nor/>");
    } else if let Some(s) = sty {
        pr.push_str(&format!(r#"<m:sty m:val="{s}"/>"#));
    }
    let rpr = if pr.is_empty() { String::new() } else { format!("<m:rPr>{pr}</m:rPr>") };
    format!(r#"<m:r>{rpr}<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t xml:space="preserve">{}</m:t></m:r>"#, esc(text))
}

fn e(inner: String) -> String {
    format!("<m:e>{inner}</m:e>")
}

fn delim_val(c: char) -> String {
    if c == '\0' {
        String::new()
    } else {
        c.to_string()
    }
}

fn is_nary(n: &Node) -> bool {
    matches!(n, Node::Op { big: true, .. }) || matches!(n, Node::Scripts { base, .. } if matches!(**base, Node::Op { big: true, .. }))
}

fn is_func(n: &Node) -> bool {
    matches!(n, Node::Op { big: false, limits: false, .. })
}

fn nary(op: &str, sub: Option<&Node>, sup: Option<&Node>, body: String) -> String {
    let limloc = if matches!(op, "∑" | "∏" | "∐" | "⋃" | "⋂") { "undOvr" } else { "subSup" };
    let mut pr = format!(r#"<m:chr m:val="{op}"/><m:limLoc m:val="{limloc}"/>"#);
    if sub.is_none() {
        pr.push_str(r#"<m:subHide m:val="1"/>"#);
    }
    if sup.is_none() {
        pr.push_str(r#"<m:supHide m:val="1"/>"#);
    }
    let s = sub.map(node).unwrap_or_default();
    let p = sup.map(node).unwrap_or_default();
    format!("<m:nary><m:naryPr>{pr}</m:naryPr><m:sub>{s}</m:sub><m:sup>{p}</m:sup>{}</m:nary>", e(body))
}

/// Eine Knotenfolge; große Operatoren und Funktionsnamen nehmen das nächste Glied als Operanden.
fn list(nodes: &[Node]) -> String {
    let mut o = String::new();
    let mut i = 0;
    while i < nodes.len() {
        let n = &nodes[i];
        i += 1;
        if is_nary(n) || is_func(n) {
            let body = match nodes.get(i) {
                Some(next) if !matches!(next, Node::Sym { cls: crate::math::Cls::Bin | crate::math::Cls::Rel, .. }) => {
                    i += 1;
                    node(next)
                }
                _ => String::new(),
            };
            match n {
                Node::Op { s, big: true, .. } => o.push_str(&nary(s, None, None, body)),
                Node::Scripts { base, sup, sub } => {
                    if let Node::Op { s, .. } = &**base {
                        o.push_str(&nary(s, sub.as_deref(), sup.as_deref(), body));
                    }
                }
                Node::Op { s, .. } => o.push_str(&format!(r#"<m:func><m:fName>{}</m:fName>{}</m:func>"#, run(s, Some("p"), false), e(body))),
                _ => {}
            }
        } else {
            o.push_str(&node(n));
        }
    }
    o
}

fn node(n: &Node) -> String {
    match n {
        Node::Sym { s, f, .. } => run(
            s,
            match f {
                crate::math::Fnt::It => None,
                crate::math::Fnt::Up => Some("p"),
                crate::math::Fnt::Bold => Some("b"),
            },
            false,
        ),
        Node::Text(t) => run(t, None, true),
        Node::Group(v) => list(v),
        Node::Frac(a, b) => format!("<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>", node(a), node(b)),
        Node::Sqrt(deg, body) => {
            let (hide, d) = match deg {
                Some(d) => ("", node(d)),
                None => (r#"<m:degHide m:val="1"/>"#, String::new()),
            };
            format!("<m:rad><m:radPr>{hide}</m:radPr><m:deg>{d}</m:deg>{}</m:rad>", e(node(body)))
        }
        Node::Scripts { base, sup, sub } => {
            let b = e(node(base));
            if let Node::Op { s, big, limits } = &**base {
                if *big {
                    return nary(s, sub.as_deref(), sup.as_deref(), String::new());
                }
                if *limits {
                    let name = e(run(s, Some("p"), false));
                    return match (sub, sup) {
                        (Some(l), None) => format!("<m:limLow>{name}<m:lim>{}</m:lim></m:limLow>", node(l)),
                        (None, Some(u)) => format!("<m:limUpp>{name}<m:lim>{}</m:lim></m:limUpp>", node(u)),
                        (Some(l), Some(u)) => format!("<m:limUpp>{}<m:lim>{}</m:lim></m:limUpp>", e(format!("<m:limLow>{name}<m:lim>{}</m:lim></m:limLow>", node(l))), node(u)),
                        (None, None) => run(s, Some("p"), false),
                    };
                }
            }
            match (sub, sup) {
                (Some(l), Some(u)) => format!("<m:sSubSup>{b}<m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>", node(l), node(u)),
                (Some(l), None) => format!("<m:sSub>{b}<m:sub>{}</m:sub></m:sSub>", node(l)),
                (None, Some(u)) => format!("<m:sSup>{b}<m:sup>{}</m:sup></m:sSup>", node(u)),
                (None, None) => node(base),
            }
        }
        Node::Op { s, big, .. } => {
            if *big {
                nary(s, None, None, String::new())
            } else {
                run(s, Some("p"), false)
            }
        }
        Node::Delim { l, r, body } => format!(r#"<m:d><m:dPr><m:begChr m:val="{}"/><m:endChr m:val="{}"/></m:dPr>{}</m:d>"#, esc(&delim_val(*l)), esc(&delim_val(*r)), e(node(body))),
        Node::Matrix { rows, l, r, .. } => {
            let mut m = String::from("<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"1\"/><m:mcJc m:val=\"center\"/></m:mcPr></m:mc></m:mcs></m:mPr>");
            for row in rows {
                m.push_str("<m:mr>");
                for c in row {
                    m.push_str(&e(node(c)));
                }
                m.push_str("</m:mr>");
            }
            m.push_str("</m:m>");
            if *l == '\0' && *r == '\0' {
                m
            } else {
                format!(r#"<m:d><m:dPr><m:begChr m:val="{}"/><m:endChr m:val="{}"/></m:dPr>{}</m:d>"#, esc(&delim_val(*l)), esc(&delim_val(*r)), e(m))
            }
        }
        Node::Accent(a, body) => {
            let chr = match a {
                Acc::Vec => "\u{20D7}",
                Acc::Hat => "\u{302}",
                Acc::Tilde => "\u{303}",
                Acc::Dot => "\u{307}",
                Acc::Ddot => "\u{308}",
                Acc::Bar | Acc::Under => "",
            };
            if chr.is_empty() {
                let pos = if *a == Acc::Under { "bot" } else { "top" };
                format!(r#"<m:bar><m:barPr><m:pos m:val="{pos}"/></m:barPr>{}</m:bar>"#, e(node(body)))
            } else {
                format!(r#"<m:acc><m:accPr><m:chr m:val="{chr}"/></m:accPr>{}</m:acc>"#, e(node(body)))
            }
        }
        Node::Space(em) => {
            if *em >= 0.5 {
                run("\u{2003}", None, true)
            } else if *em > 0.0 {
                run("\u{2009}", None, true)
            } else {
                String::new()
            }
        }
        Node::Err(s) => run(s, None, true),
    }
}

/// Quelltext einer Formel (LaTeX-Teilmenge) als `m:oMath`; `None` bei leerer Formel.
pub fn formula_omml(src: &str) -> Option<String> {
    let p = crate::math::parse(src);
    let inner = node(&p.root);
    if inner.is_empty() {
        None
    } else {
        Some(format!("<m:oMath>{inner}</m:oMath>"))
    }
}

// ---------------------------------------------------------------- Diagramme

const NS_C: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

fn col_letter(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s
}

fn num(s: &str) -> Option<f64> {
    let v = s.trim().replace(',', ".").parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

/// Tabelle des Diagramms als kleine `.xlsx`-Arbeitsmappe (Blatt „Sheet1“), damit Word „Daten bearbeiten“ anbieten kann.
pub fn chart_xlsx(data: &[Vec<String>]) -> Vec<u8> {
    let mut sheet = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#);
    for (r, row) in data.iter().enumerate().take(1000) {
        sheet.push_str(&format!(r#"<row r="{}">"#, r + 1));
        for (c, v) in row.iter().enumerate().take(200) {
            let at = format!("{}{}", col_letter(c), r + 1);
            if v.is_empty() {
                continue;
            }
            match (r > 0 && c > 0).then(|| num(v)).flatten() {
                Some(x) => sheet.push_str(&format!(r#"<c r="{at}"><v>{x}</v></c>"#)),
                None => sheet.push_str(&format!(r#"<c r="{at}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, esc(v))),
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    let files: [(&str, String); 5] = [
        ("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string()),
        ("xl/workbook.xml", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_string()),
        ("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_string()),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (n, d) in files {
        if z.start_file(n, opt).is_err() || z.write_all(d.as_bytes()).is_err() {
            return Vec::new();
        }
    }
    z.finish().map(|c| c.into_inner()).unwrap_or_default()
}

fn sp_fill(c: u32) -> String {
    format!(r#"<c:spPr><a:solidFill><a:srgbClr val="{}"/></a:solidFill></c:spPr>"#, hex6(c))
}

fn str_cache(vals: &[String]) -> String {
    let mut s = format!(r#"<c:strCache><c:ptCount val="{}"/>"#, vals.len());
    for (i, v) in vals.iter().enumerate() {
        s.push_str(&format!(r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#, esc(v)));
    }
    s.push_str("</c:strCache>");
    s
}

fn num_cache(vals: &[String]) -> String {
    let mut s = format!(r#"<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{}"/>"#, vals.len());
    for (i, v) in vals.iter().enumerate() {
        if let Some(x) = num(v) {
            s.push_str(&format!(r#"<c:pt idx="{i}"><c:v>{x}</c:v></c:pt>"#));
        }
    }
    s.push_str("</c:numCache>");
    s
}

fn title_xml(t: &str, size: u32) -> String {
    format!(r#"<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{size}" b="0"/></a:pPr><a:r><a:rPr lang="de-DE" sz="{size}" b="0"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>"#, esc(t))
}

/// Das Diagramm als `chartN.xml`. `with_data` = Verweis auf die eingebettete Tabelle (Beziehung `rId1`).
pub fn chart_xml(kind: ChartKind, title: &str, data: &[Vec<String>], legend: bool, o: &ChartOpts, with_data: bool) -> String {
    let nrow = data.len().saturating_sub(1);
    let ncol = data.iter().map(Vec::len).max().unwrap_or(0);
    let cell = |r: usize, c: usize| data.get(r).and_then(|x| x.get(c)).cloned().unwrap_or_default();
    let cats: Vec<String> = (1..=nrow).map(|r| cell(r, 0)).collect();
    let col_vals = |c: usize| -> Vec<String> { (1..=nrow).map(|r| cell(r, c)).collect() };
    let last = nrow + 1;
    let cat_ref = |numeric: bool| -> String {
        let f = format!("Sheet1!$A$2:$A${last}");
        if numeric {
            format!("<c:xVal><c:numRef><c:f>{f}</c:f>{}</c:numRef></c:xVal>", num_cache(&cats))
        } else {
            format!("<c:cat><c:strRef><c:f>{f}</c:f>{}</c:strRef></c:cat>", str_cache(&cats))
        }
    };
    let ser_tx = |c: usize| format!("<c:tx><c:strRef><c:f>Sheet1!${}$1</c:f>{}</c:strRef></c:tx>", col_letter(c), str_cache(&[cell(0, c)]));
    let val_ref = |c: usize, tag: &str| format!("<c:{tag}><c:numRef><c:f>Sheet1!${l}$2:${l}${last}</c:f>{}</c:numRef></c:{tag}>", num_cache(&col_vals(c)), l = col_letter(c));
    let dl = |kind: ChartKind| -> String {
        let (v, p, c) = match o.labels {
            DataLabel::Value => (1, 0, 0),
            DataLabel::Percent => (0, 1, 0),
            DataLabel::Category => (0, 0, 1),
            DataLabel::Auto if matches!(kind, ChartKind::Pie | ChartKind::Donut) => (0, 1, 0),
            _ => (0, 0, 0),
        };
        format!(r#"<c:dLbls><c:showLegendKey val="0"/><c:showVal val="{v}"/><c:showCatName val="{c}"/><c:showSerName val="0"/><c:showPercent val="{p}"/><c:showBubbleSize val="0"/></c:dLbls>"#)
    };
    let ser = |idx: usize, c: usize, k: ChartKind, extra: &str| -> String {
        let color = o.color(idx);
        let mut s = format!(r#"<c:ser><c:idx val="{idx}"/><c:order val="{idx}"/>{}"#, ser_tx(c));
        match k {
            ChartKind::Line | ChartKind::Radar | ChartKind::Stock => s.push_str(&format!(r#"<c:spPr><a:ln w="28575" cap="rnd"><a:solidFill><a:srgbClr val="{}"/></a:solidFill><a:round/></a:ln></c:spPr>"#, hex6(color))),
            ChartKind::Scatter => s.push_str(&format!(r#"<c:spPr><a:ln w="19050"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln></c:spPr>"#, hex6(color))),
            _ => s.push_str(&sp_fill(color)),
        }
        if matches!(k, ChartKind::Bar | ChartKind::HBar | ChartKind::BarLine) {
            s.push_str(r#"<c:invertIfNegative val="0"/>"#);
        }
        if matches!(k, ChartKind::Pie | ChartKind::Donut) {
            for r in 0..nrow {
                s.push_str(&format!(r#"<c:dPt><c:idx val="{r}"/><c:bubble3D val="0"/>{}</c:dPt>"#, sp_fill(o.color(r))));
            }
        }
        s.push_str(extra);
        if matches!(k, ChartKind::Scatter | ChartKind::Bubble) {
            s.push_str(&cat_ref(true));
            s.push_str(&val_ref(c, "yVal"));
        } else {
            s.push_str(&cat_ref(false));
            s.push_str(&val_ref(c, "val"));
        }
        s.push_str("</c:ser>");
        s
    };
    let grouping = |bar: bool| match o.stack {
        Stack::None => if bar { "clustered" } else { "standard" },
        Stack::Stacked => "stacked",
        Stack::Percent => "percentStacked",
    };
    let (cat_id, val_id) = (111_111u32, 222_222u32);
    let ax_ids = format!(r#"<c:axId val="{cat_id}"/><c:axId val="{val_id}"/>"#);
    let mut plot = String::from("<c:layout/>");
    let mut axes = true;
    match kind {
        ChartKind::Bar | ChartKind::HBar | ChartKind::BarLine => {
            let nser = ncol.saturating_sub(1);
            let bars = if kind == ChartKind::BarLine { nser.saturating_sub(1).max(1) } else { nser };
            let mut s = String::new();
            for i in 0..bars.min(nser) {
                s.push_str(&ser(i, i + 1, ChartKind::Bar, ""));
            }
            let overlap = if o.stack == Stack::None { "" } else { r#"<c:overlap val="100"/>"# };
            plot.push_str(&format!(r#"<c:barChart><c:barDir val="{}"/><c:grouping val="{}"/><c:varyColors val="0"/>{s}{}<c:gapWidth val="150"/>{overlap}{ax_ids}</c:barChart>"#, if kind == ChartKind::HBar { "bar" } else { "col" }, grouping(true), dl(kind)));
            if kind == ChartKind::BarLine && nser >= 2 {
                plot.push_str(&format!(r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>{}<c:marker val="1"/>{ax_ids}</c:lineChart>"#, ser(nser - 1, nser, ChartKind::Line, r#"<c:marker><c:symbol val="circle"/><c:size val="5"/></c:marker>"#)));
            }
        }
        ChartKind::Line | ChartKind::Stock => {
            let s: String = (1..ncol).map(|c| ser(c - 1, c, ChartKind::Line, r#"<c:marker><c:symbol val="none"/></c:marker>"#)).collect();
            if kind == ChartKind::Stock {
                plot.push_str(&format!(r#"<c:stockChart>{s}<c:hiLowLines/>{ax_ids}</c:stockChart>"#));
            } else {
                plot.push_str(&format!(r#"<c:lineChart><c:grouping val="{}"/><c:varyColors val="0"/>{s}{}<c:marker val="1"/>{ax_ids}</c:lineChart>"#, grouping(false), dl(kind)));
            }
        }
        ChartKind::Area => {
            let s: String = (1..ncol).map(|c| ser(c - 1, c, ChartKind::Area, "")).collect();
            plot.push_str(&format!(r#"<c:areaChart><c:grouping val="{}"/><c:varyColors val="0"/>{s}{}{ax_ids}</c:areaChart>"#, grouping(false), dl(kind)));
        }
        ChartKind::Pie | ChartKind::Donut => {
            axes = false;
            let s = ser(0, 1, kind, "");
            if kind == ChartKind::Pie {
                plot.push_str(&format!(r#"<c:pieChart><c:varyColors val="1"/>{s}{}<c:firstSliceAng val="0"/></c:pieChart>"#, dl(kind)));
            } else {
                plot.push_str(&format!(r#"<c:doughnutChart><c:varyColors val="1"/>{s}{}<c:firstSliceAng val="0"/><c:holeSize val="50"/></c:doughnutChart>"#, dl(kind)));
            }
        }
        ChartKind::Scatter => {
            let s: String = (1..ncol).map(|c| ser(c - 1, c, ChartKind::Scatter, r#"<c:marker><c:symbol val="circle"/><c:size val="5"/></c:marker>"#)).collect();
            plot.push_str(&format!(r#"<c:scatterChart><c:scatterStyle val="lineMarker"/><c:varyColors val="0"/>{s}{}{ax_ids}</c:scatterChart>"#, dl(kind)));
        }
        ChartKind::Bubble => {
            let mut s = String::new();
            let mut c = 1;
            let mut idx = 0;
            while c < ncol {
                let mut x = ser(idx, c, ChartKind::Bubble, "");
                let size = if c + 1 < ncol { val_ref(c + 1, "bubbleSize") } else { String::new() };
                if let Some(p) = x.rfind("</c:ser>") {
                    x.insert_str(p, &format!("{size}<c:bubble3D val=\"0\"/>"));
                }
                s.push_str(&x);
                c += 2;
                idx += 1;
            }
            plot.push_str(&format!(r#"<c:bubbleChart><c:varyColors val="0"/>{s}{}<c:bubbleScale val="100"/>{ax_ids}</c:bubbleChart>"#, dl(kind)));
        }
        ChartKind::Radar => {
            let s: String = (1..ncol).map(|c| ser(c - 1, c, ChartKind::Radar, r#"<c:marker><c:symbol val="none"/></c:marker>"#)).collect();
            plot.push_str(&format!(r#"<c:radarChart><c:radarStyle val="marker"/><c:varyColors val="0"/>{s}{ax_ids}</c:radarChart>"#));
        }
    }
    if axes {
        let numeric_x = matches!(kind, ChartKind::Scatter | ChartKind::Bubble);
        let hbar = kind == ChartKind::HBar;
        let (cpos, vpos) = if hbar { ("l", "b") } else { ("b", "l") };
        let xt = if o.x_title.is_empty() { String::new() } else { title_xml(&o.x_title, 1000) };
        let yt = if o.y_title.is_empty() { String::new() } else { title_xml(&o.y_title, 1000) };
        if numeric_x {
            plot.push_str(&format!(r#"<c:valAx><c:axId val="{cat_id}"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/>{xt}<c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="{val_id}"/><c:crosses val="autoZero"/><c:crossBetween val="midCat"/></c:valAx>"#));
        } else {
            plot.push_str(&format!(r#"<c:catAx><c:axId val="{cat_id}"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="{cpos}"/>{xt}<c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="{val_id}"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx>"#));
        }
        let mut sc = String::new();
        if o.y_log {
            sc.push_str(r#"<c:logBase val="10"/>"#);
        }
        sc.push_str(r#"<c:orientation val="minMax"/>"#);
        if let Some(m) = o.y_max {
            sc.push_str(&format!(r#"<c:max val="{m}"/>"#));
        }
        if let Some(m) = o.y_min {
            sc.push_str(&format!(r#"<c:min val="{m}"/>"#));
        }
        let mut grid = String::new();
        if o.grid_major {
            grid.push_str(r#"<c:majorGridlines/>"#);
        }
        if o.grid_minor {
            grid.push_str(r#"<c:minorGridlines/>"#);
        }
        let step = o.y_step.map(|s| format!(r#"<c:majorUnit val="{s}"/>"#)).unwrap_or_default();
        let between = if numeric_x { "midCat" } else { "between" };
        plot.push_str(&format!(r#"<c:valAx><c:axId val="{val_id}"/><c:scaling>{sc}</c:scaling><c:delete val="0"/><c:axPos val="{vpos}"/>{grid}{yt}<c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="{cat_id}"/><c:crosses val="autoZero"/><c:crossBetween val="{between}"/>{step}</c:valAx>"#));
    }
    let lp = match o.legend_pos {
        LegendPos::Top => "t",
        LegendPos::Bottom => "b",
        LegendPos::Left => "l",
        LegendPos::Right => "r",
    };
    let legend_xml = if legend { format!(r#"<c:legend><c:legendPos val="{lp}"/><c:overlay val="0"/></c:legend>"#) } else { String::new() };
    let ttl = if title.is_empty() { r#"<c:autoTitleDeleted val="1"/>"#.to_string() } else { format!(r#"{}<c:autoTitleDeleted val="0"/>"#, title_xml(title, 1400)) };
    let ext = if with_data { r#"<c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData>"# } else { "" };
    format!(r#"{XML_HEAD}<c:chartSpace {NS_C}><c:roundedCorners val="0"/><c:chart>{ttl}<c:plotArea>{plot}</c:plotArea>{legend_xml}<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart>{ext}</c:chartSpace>"#)
}

// ---------------------------------------------------------------- Schriftgrafik

/// DrawingML-Textverformung zur Krümmung (−1..1): (Vorgabe, Winkel in 60000stel Grad).
pub fn warp_of(curve: f32) -> (&'static str, i64) {
    if !curve.is_finite() || curve.abs() < 0.02 {
        ("textPlain", 0)
    } else if curve > 0.0 {
        ("textArchUp", (curve.clamp(0.0, 1.5) as f64 * 10_800_000.0).round() as i64)
    } else {
        ("textArchDown", (curve.abs().clamp(0.0, 1.5) as f64 * 10_800_000.0).round() as i64)
    }
}

/// Umkehrung von [`warp_of`].
pub fn curve_of(prst: &str, adj: Option<f64>) -> Option<f32> {
    let a = adj.unwrap_or(10_800_000.0) / 10_800_000.0;
    Some(match prst {
        "textPlain" | "textStop" => 0.0,
        "textArchUp" | "textArchUpPour" | "textCircle" | "textCirclePour" => a as f32,
        "textArchDown" | "textArchDownPour" => -(a as f32),
        _ => return None,
    })
}
