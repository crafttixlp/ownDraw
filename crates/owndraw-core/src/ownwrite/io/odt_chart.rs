//! ODT lesen: Diagramme anderer Programme (`draw:object` mit eingebettetem Chart-Unterdokument, Tabelle `local-table`)
//! als bearbeitbares Diagramm ([`FrameKind::Chart`]) mit Optionen (Stapelung, Achsentitel, Skala, Gitternetz, Legende,
//! Reihenfarben, Datenbeschriftung).

use super::rprops::{at, child, ln, N};
use super::util::{color, len_pt};
use crate::ownwrite::chart::{ChartOpts, DataLabel, LegendPos, Stack};
use crate::ownwrite::model::{ChartKind, FrameKind};
use std::collections::HashMap;

fn text_of(n: N) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_string()
}

/// Eigenschaften der automatischen Formatvorlagen: Name → (Attribute von `chart-properties` und `graphic-properties`).
fn styles(root: N) -> HashMap<String, HashMap<String, String>> {
    let mut m: HashMap<String, HashMap<String, String>> = HashMap::new();
    for s in root.descendants().filter(|d| d.is_element() && ln(*d) == "style") {
        let Some(name) = at(s, "name") else { continue };
        let e = m.entry(name.to_string()).or_default();
        for p in s.children().filter(|c| c.is_element() && matches!(ln(*c), "chart-properties" | "graphic-properties")) {
            for a in p.attributes() {
                e.insert(a.name().to_string(), a.value().to_string());
            }
        }
    }
    m
}

fn truthy(v: Option<&String>) -> bool {
    v.is_some_and(|v| v == "true")
}

/// Spaltenbuchstaben aus einer Adresse wie „local-table.$B$2:.$B$5“ → Spaltennummer ab 0.
fn col_of(addr: &str) -> Option<usize> {
    let a = addr.rsplit('.').next().unwrap_or(addr);
    let a = a.split(':').next().unwrap_or(a).trim_start_matches('$');
    let letters: String = a.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    Some(letters.to_ascii_uppercase().bytes().fold(0usize, |n, b| n * 26 + (b - b'A') as usize + 1) - 1)
}

/// Zellen der Tabelle: Zeilen × Spalten (wiederholte Zellen und Zeilen aufgelöst, Obergrenze 500 × 100).
fn table_rows(t: N) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for r in t.descendants().filter(|d| d.is_element() && ln(*d) == "table-row") {
        let mut row: Vec<String> = Vec::new();
        for c in r.children().filter(|c| c.is_element() && ln(*c) == "table-cell") {
            let rep = at(c, "number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(100);
            let v = match at(c, "value-type") {
                Some("float") | Some("percentage") | Some("currency") => at(c, "value").map(String::from).unwrap_or_else(|| text_of(c)),
                _ => text_of(c),
            };
            for _ in 0..rep {
                if row.len() < 100 {
                    row.push(v.clone());
                }
            }
        }
        let rep = at(r, "number-rows-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(500);
        for _ in 0..rep {
            if rows.len() < 500 {
                rows.push(row.clone());
            }
        }
    }
    // leere Randzeilen und -spalten entfernen
    while rows.last().is_some_and(|r| r.iter().all(String::is_empty)) {
        rows.pop();
    }
    rows
}

/// Diagramm aus dem `content.xml` des Chart-Unterdokuments; `None`, wenn es kein Diagramm mit Tabelle ist.
pub fn chart_from_content(xml: &str) -> Option<(FrameKind, ChartOpts)> {
    let d = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 2_000_000 }).ok()?;
    chart_from_node(d.root_element())
}

/// Wie [`chart_from_content`], für ein schon gelesenes Element (flache `.fodt`: das Diagramm steht im `draw:object`).
pub fn chart_from_node(root: N) -> Option<(FrameKind, ChartOpts)> {
    let chart = root.descendants().find(|n| n.is_element() && ln(*n) == "chart" && at(*n, "class").is_some())?;
    let st = styles(root);
    let prop = |n: N, k: &str| -> Option<String> { at(n, "style-name").and_then(|s| st.get(s)).and_then(|m| m.get(k)).cloned() };
    let plot = child(chart, "plot-area");
    let plot_st = plot.and_then(|p| at(p, "style-name")).and_then(|s| st.get(s)).cloned().unwrap_or_default();
    let chart_st = at(chart, "style-name").and_then(|s| st.get(s)).cloned().unwrap_or_default();
    let class = at(chart, "class").unwrap_or("").trim_start_matches("chart:").to_string();
    let series: Vec<N> = plot.map(|p| p.children().filter(|c| c.is_element() && ln(*c) == "series").collect()).unwrap_or_default();
    let mut kind = match class.as_str() {
        "bar" => {
            if truthy(plot_st.get("vertical")) || truthy(chart_st.get("vertical")) {
                ChartKind::HBar
            } else {
                ChartKind::Bar
            }
        }
        "line" => ChartKind::Line,
        "area" => ChartKind::Area,
        "circle" => ChartKind::Pie,
        "ring" => ChartKind::Donut,
        "scatter" => ChartKind::Scatter,
        "bubble" => ChartKind::Bubble,
        "radar" | "filled-radar" => ChartKind::Radar,
        "stock" => ChartKind::Stock,
        _ => return None,
    };
    if kind == ChartKind::Bar && series.len() > 1 && series.last().and_then(|s| at(*s, "class")).is_some_and(|c| c.ends_with("line")) && series.iter().take(series.len() - 1).all(|s| at(*s, "class").is_none_or(|c| c.ends_with("bar"))) {
        kind = ChartKind::BarLine;
    }
    let tables: Vec<N> = root.descendants().filter(|n| n.is_element() && ln(*n) == "table").collect();
    let table = tables.iter().find(|n| at(**n, "name").is_some_and(|x| x.contains("local"))).or(tables.first()).copied()?;
    let mut data = table_rows(table);
    if data.len() < 2 {
        return None;
    }
    let ncol = data.iter().map(Vec::len).max().unwrap_or(0);
    if ncol < 2 {
        return None;
    }
    for r in data.iter_mut() {
        r.resize(ncol, String::new());
    }
    // Spalten, die keine Reihe sind, verwerfen: Reihen nennen ihre Wertespalte; ohne Angabe gilt alles
    let cols: Vec<usize> = series.iter().filter_map(|s| at(*s, "values-cell-range-address").and_then(col_of)).collect();
    if !cols.is_empty() && matches!(kind, ChartKind::Bar | ChartKind::HBar | ChartKind::Line | ChartKind::Area | ChartKind::Pie | ChartKind::Donut | ChartKind::Radar | ChartKind::BarLine) {
        let mut keep = vec![0usize];
        for c in &cols {
            if *c < ncol && *c > 0 && !keep.contains(c) {
                keep.push(*c);
            }
        }
        if keep.len() > 1 {
            data = data.into_iter().map(|r| keep.iter().map(|&c| r.get(c).cloned().unwrap_or_default()).collect()).collect();
        }
    }
    // Kopfzeile: erste Zelle leer
    data[0][0] = String::new();
    if matches!(kind, ChartKind::Pie | ChartKind::Donut) {
        for r in data.iter_mut() {
            r.truncate(2);
        }
    }
    let title = child(chart, "title").map(text_of).unwrap_or_default();
    let legend = child(chart, "legend").is_some();
    let mut o = ChartOpts::default();
    if let Some(l) = child(chart, "legend") {
        o.legend_pos = match at(l, "legend-position").unwrap_or("end") {
            "top" | "top-start" | "top-end" => LegendPos::Top,
            "start" | "bottom-start" | "start-top" => LegendPos::Left,
            "bottom" | "bottom-end" => LegendPos::Bottom,
            _ => LegendPos::Right,
        };
    }
    o.stack = if truthy(plot_st.get("percentage")) {
        Stack::Percent
    } else if truthy(plot_st.get("stacked")) {
        Stack::Stacked
    } else {
        Stack::None
    };
    if let Some(p) = plot {
        o.grid_major = false;
        for ax in p.children().filter(|c| c.is_element() && ln(*c) == "axis") {
            let dim = at(ax, "dimension").unwrap_or("");
            let t = child(ax, "title").map(text_of).unwrap_or_default();
            if dim == "x" {
                o.x_title = t;
            } else if dim == "y" {
                o.y_title = t;
                for g in ax.children().filter(|c| c.is_element() && ln(*c) == "grid") {
                    match at(g, "class") {
                        Some("minor") => o.grid_minor = true,
                        _ => o.grid_major = true,
                    }
                }
                let num = |k: &str| prop(ax, k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite());
                o.y_min = num("minimum");
                o.y_max = num("maximum");
                o.y_step = num("interval-major").filter(|s| *s > 0.0);
                o.y_log = prop(ax, "logarithmic").as_deref() == Some("true");
            }
        }
        if !p.children().any(|c| c.is_element() && ln(c) == "axis") {
            o.grid_major = true;
        }
    }
    // Reihenfarben und Beschriftung
    for (i, s) in series.iter().enumerate() {
        let col = prop(*s, "fill-color").or_else(|| prop(*s, "stroke-color")).and_then(|c| color(&c)).filter(|c| *c >> 24 != 0);
        if let Some(c) = col {
            o.colors.resize(o.colors.len().max(i + 1), 0);
            o.colors[i] = c;
        }
        match prop(*s, "data-label-number").as_deref() {
            Some("value") => o.labels = DataLabel::Value,
            Some("percentage") => o.labels = DataLabel::Percent,
            Some("value-and-percentage") => o.labels = DataLabel::Percent,
            _ => {}
        }
        if o.labels == DataLabel::Auto && prop(*s, "data-label-text").as_deref() == Some("true") {
            o.labels = DataLabel::Category;
        }
    }
    // Kreis/Ring: Farben je Stück stehen in den Datenpunkten der Reihe
    if matches!(kind, ChartKind::Pie | ChartKind::Donut) {
        if let Some(s) = series.first() {
            let mut idx = 0usize;
            for dp in s.children().filter(|c| c.is_element() && ln(*c) == "data-point") {
                let rep = at(dp, "repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(500);
                let c = prop(dp, "fill-color").and_then(|c| color(&c)).filter(|c| *c >> 24 != 0);
                for _ in 0..rep {
                    if let Some(c) = c {
                        o.colors.resize(o.colors.len().max(idx + 1), 0);
                        o.colors[idx] = c;
                    }
                    idx += 1;
                }
            }
        }
    }
    let _ = len_pt;
    Some((FrameKind::Chart { kind, title, data, legend }, o))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r##"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:chart="urn:oasis:names:tc:opendocument:xmlns:chart:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
<office:automatic-styles>
 <style:style style:name="ch1" style:family="chart"><style:chart-properties chart:stacked="true"/></style:style>
 <style:style style:name="ch2" style:family="chart"><style:chart-properties chart:minimum="0" chart:maximum="50" chart:interval-major="10"/></style:style>
 <style:style style:name="ch3" style:family="chart"><style:graphic-properties draw:fill-color="#ff0000"/><style:chart-properties chart:data-label-number="value"/></style:style>
 <style:style style:name="ch4" style:family="chart"><style:graphic-properties draw:fill-color="#00ff00"/></style:style>
</office:automatic-styles>
<office:body><office:chart><chart:chart chart:class="chart:bar">
 <chart:title><text:p>Umsatz</text:p></chart:title>
 <chart:legend chart:legend-position="top"/>
 <chart:plot-area chart:style-name="ch1">
  <chart:axis chart:dimension="x" chart:name="primary-x"><chart:title><text:p>Quartal</text:p></chart:title></chart:axis>
  <chart:axis chart:dimension="y" chart:name="primary-y" chart:style-name="ch2"><chart:title><text:p>Euro</text:p></chart:title><chart:grid chart:class="major"/></chart:axis>
  <chart:series chart:values-cell-range-address="local-table.$B$2:.$B$4" chart:label-cell-address="local-table.$B$1" chart:style-name="ch3"/>
  <chart:series chart:values-cell-range-address="local-table.$C$2:.$C$4" chart:label-cell-address="local-table.$C$1" chart:style-name="ch4"/>
 </chart:plot-area></chart:chart>
 <table:table table:name="local-table">
  <table:table-header-rows><table:table-row><table:table-cell><text:p/></table:table-cell><table:table-cell office:value-type="string"><text:p>Nord</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>Süd</text:p></table:table-cell></table:table-row></table:table-header-rows>
  <table:table-rows>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q1</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="10"><text:p>10</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="7.5"><text:p>7,5</text:p></table:table-cell></table:table-row>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q2</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="12"><text:p>12</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="9"><text:p>9</text:p></table:table-cell></table:table-row>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q3</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="8"><text:p>8</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="11"><text:p>11</text:p></table:table-cell></table:table-row>
  </table:table-rows></table:table>
</office:chart></office:body></office:document-content>"##;

    #[test]
    fn fremdes_diagramm_wird_bearbeitbar() {
        let (k, o) = chart_from_content(XML).expect("Diagramm");
        let FrameKind::Chart { kind, title, data, legend } = k else { panic!() };
        assert_eq!(kind, ChartKind::Bar);
        assert_eq!(title, "Umsatz");
        assert!(legend);
        assert_eq!(data.len(), 4);
        assert_eq!(data[0], vec!["", "Nord", "Süd"]);
        assert_eq!(data[1], vec!["Q1", "10", "7.5"]);
        assert_eq!(o.stack, Stack::Stacked);
        assert_eq!(o.legend_pos, LegendPos::Top);
        assert_eq!(o.x_title, "Quartal");
        assert_eq!(o.y_title, "Euro");
        assert_eq!((o.y_min, o.y_max, o.y_step), (Some(0.0), Some(50.0), Some(10.0)));
        assert!(o.grid_major);
        assert_eq!(o.labels, DataLabel::Value);
        assert_eq!(o.colors, vec![0xFFFF0000, 0xFF00FF00]);
    }

    #[test]
    fn diagramm_arten_und_fehler() {
        let ring = XML.replace("chart:bar", "chart:ring");
        assert!(matches!(chart_from_content(&ring), Some((FrameKind::Chart { kind: ChartKind::Donut, .. }, _))));
        let line = XML.replace("chart:class=\"chart:bar\"", "chart:class=\"chart:line\"");
        assert!(matches!(chart_from_content(&line), Some((FrameKind::Chart { kind: ChartKind::Line, .. }, _))));
        assert!(chart_from_content("<kaputt").is_none());
        assert!(chart_from_content("<a/>").is_none());
        let unbekannt = XML.replace("chart:class=\"chart:bar\"", "chart:class=\"chart:gantt\"");
        assert!(chart_from_content(&unbekannt).is_none());
    }
}
