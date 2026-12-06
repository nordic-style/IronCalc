//! Charts: the drawing part a worksheet refers to and the chart parts the
//! drawing refers to (ECMA-376-1:2016 section 20.5, SpreadsheetML drawing,
//! and section 21.2, DrawingML charts).
//!
//! Kept are the charts IronCalc can show (see [`ChartType`]; the 3D variants
//! become their flat ones), their title, legend position, grouping and
//! series as references. Formatting beyond a series colour, axis settings,
//! data labels, pictures and shapes are not kept. A chart with several
//! kinds in one plot area keeps the first.

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};

use ironcalc_base::types::{
    Chart, ChartAnchor, ChartGrouping, ChartSeries, ChartType, LegendPosition,
};

use crate::error::XlsxError;

use super::xml::XmlNode;

const RELATIONSHIPS_NAMESPACE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// English Metric Units per pixel at 96 dpi.
const EMU_PER_PIXEL: f64 = 9525.0;

/// The path in the archive a relationship target of the part `source`
/// points to (`xl/worksheets/sheet1.xml` and `../drawings/drawing1.xml`
/// make `xl/drawings/drawing1.xml`).
pub(super) fn resolve_part_target(source: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut parts: Vec<&str> = source.split('/').collect();
    parts.pop();
    for segment in target.split('/') {
        match segment {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            segment => parts.push(segment),
        }
    }
    parts.join("/")
}

/// The part as a tree, or `None` if the archive does not have it.
fn read_part<R: Read + Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    path: &str,
) -> Result<Option<XmlNode>, XlsxError> {
    match archive.by_name(path) {
        Ok(file) => Ok(Some(XmlNode::parse(BufReader::new(file))?)),
        Err(_) => Ok(None),
    }
}

/// The relationships of a part: id -> target path.
fn load_part_rels<R: Read + Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    part: &str,
) -> Result<HashMap<String, String>, XlsxError> {
    let (directory, file) = part.rsplit_once('/').unwrap_or(("", part));
    let mut rels = HashMap::new();
    if let Some(doc) = read_part(archive, &format!("{directory}/_rels/{file}.rels"))? {
        for rel in doc.children().filter(|n| n.has_tag_name("Relationship")) {
            if let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) {
                rels.insert(id.to_string(), resolve_part_target(part, target));
            }
        }
    }
    Ok(rels)
}

fn child<'a>(node: &'a XmlNode, name: &str) -> Option<&'a XmlNode> {
    node.children().find(|n| n.has_tag_name(name))
}

/// The `val` attribute of the child `name` (`<c:barDir val="col"/>`).
fn child_value<'a>(node: &'a XmlNode, name: &str) -> Option<&'a str> {
    child(node, name).and_then(|n| n.attribute("val"))
}

fn child_number(node: &XmlNode, name: &str) -> f64 {
    child(node, name)
        .and_then(|n| n.text())
        .and_then(|text| text.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The first formula (`<c:f>`) below `node`.
fn formula(node: &XmlNode) -> Option<String> {
    node.descendants()
        .find(|n| n.has_tag_name("f"))
        .and_then(|n| n.text())
        .map(|text| text.trim().trim_start_matches('=').to_string())
        .filter(|text| !text.is_empty())
}

/// `<xdr:from>` or `<xdr:to>`: column and row from 0, offsets in EMU.
fn read_marker(marker: Option<&XmlNode>) -> (i32, i32, f64, f64) {
    match marker {
        Some(marker) => (
            child_number(marker, "row") as i32 + 1,
            child_number(marker, "col") as i32 + 1,
            child_number(marker, "rowOff") / EMU_PER_PIXEL,
            child_number(marker, "colOff") / EMU_PER_PIXEL,
        ),
        None => (1, 1, 0.0, 0.0),
    }
}

/// A chart's anchor. A `oneCellAnchor` gives a size (`<xdr:ext>`) instead
/// of the second cell; its anchor ends in the first cell and comes back with
/// the size in pixels, for [`end_anchor`] once the sheet's columns and rows
/// are known.
fn read_anchor(anchor: &XmlNode) -> (ChartAnchor, Option<(f64, f64)>) {
    let (from_row, from_column, from_row_offset, from_column_offset) =
        read_marker(child(anchor, "from"));
    if anchor.has_tag_name("oneCellAnchor") {
        let size = child(anchor, "ext").map(|ext| {
            let length = |name| {
                ext.attribute(name)
                    .and_then(|value| value.parse::<f64>().ok())
                    .unwrap_or(0.0)
                    / EMU_PER_PIXEL
            };
            (length("cx"), length("cy"))
        });
        let anchor = ChartAnchor {
            from_row,
            from_column,
            from_row_offset,
            from_column_offset,
            to_row: from_row,
            to_column: from_column,
            to_row_offset: from_row_offset,
            to_column_offset: from_column_offset,
        };
        return (anchor, size);
    }
    let (to_row, to_column, to_row_offset, to_column_offset) = read_marker(child(anchor, "to"));
    let anchor = ChartAnchor {
        from_row,
        from_column,
        from_row_offset,
        from_column_offset,
        to_row: to_row.max(from_row),
        to_column: to_column.max(from_column),
        to_row_offset,
        to_column_offset,
    };
    (anchor, None)
}

/// Moves the end of `anchor`, which starts and ends in the same point, by
/// `width` and `height` pixels across columns and rows of the given sizes.
pub(super) fn end_anchor(
    anchor: &mut ChartAnchor,
    (width, height): (f64, f64),
    column_width: impl Fn(i32) -> f64,
    row_height: impl Fn(i32) -> f64,
) {
    let mut column = anchor.from_column;
    let mut x = anchor.from_column_offset + width;
    while column < 16_384 && x >= column_width(column) && column_width(column) > 0.0 {
        x -= column_width(column);
        column += 1;
    }
    let mut row = anchor.from_row;
    let mut y = anchor.from_row_offset + height;
    while row < 1_048_576 && y >= row_height(row) && row_height(row) > 0.0 {
        y -= row_height(row);
        row += 1;
    }
    anchor.to_column = column;
    anchor.to_column_offset = x;
    anchor.to_row = row;
    anchor.to_row_offset = y;
}

fn series_color(series: &XmlNode) -> Option<String> {
    let from_shape = child(series, "spPr")
        .and_then(|shape| shape.descendants().find(|n| n.has_tag_name("srgbClr")));
    let from_marker = child(series, "marker")
        .and_then(|marker| child(marker, "spPr"))
        .and_then(|shape| shape.descendants().find(|n| n.has_tag_name("srgbClr")));
    from_shape
        .or(from_marker)
        .and_then(|color| color.attribute("val"))
        .map(|value| value.to_uppercase())
}

fn read_series(series: &XmlNode, chart_type: ChartType) -> Option<ChartSeries> {
    let (categories_tag, values_tag) = if chart_type == ChartType::Scatter {
        ("xVal", "yVal")
    } else {
        ("cat", "val")
    };
    let values = formula(child(series, values_tag)?)?;
    let name = child(series, "tx").and_then(|tx| {
        formula(tx).or_else(|| {
            child(tx, "v")
                .and_then(|v| v.text())
                .map(|text| text.to_string())
        })
    });
    Some(ChartSeries {
        name,
        categories: child(series, categories_tag).and_then(formula),
        values,
        color: series_color(series),
    })
}

/// A chart part, or `None` if it holds no kind of chart IronCalc keeps.
pub(super) fn read_chart(doc: &XmlNode) -> Option<Chart> {
    let chart = child(doc, "chart")?;
    let plot_area = child(chart, "plotArea")?;
    let (kind, chart_type) = plot_area.children().find_map(|node| {
        let chart_type = match node.tag_name() {
            "barChart" | "bar3DChart" => {
                if child_value(node, "barDir") == Some("bar") {
                    ChartType::Bar
                } else {
                    ChartType::Column
                }
            }
            "lineChart" | "line3DChart" => ChartType::Line,
            "areaChart" | "area3DChart" => ChartType::Area,
            "pieChart" | "pie3DChart" | "ofPieChart" => ChartType::Pie,
            "doughnutChart" => ChartType::Doughnut,
            "scatterChart" => ChartType::Scatter,
            _ => return None,
        };
        Some((node, chart_type))
    })?;
    let grouping = match child_value(kind, "grouping") {
        Some("stacked") => ChartGrouping::Stacked,
        Some("percentStacked") => ChartGrouping::PercentStacked,
        _ => ChartGrouping::Clustered,
    };
    let series = kind
        .children()
        .filter(|n| n.has_tag_name("ser"))
        .filter_map(|series| read_series(series, chart_type))
        .collect();
    let title = child(chart, "title").and_then(|title| {
        let text: String = title
            .descendants()
            .filter(|n| n.has_tag_name("t"))
            .filter_map(|n| n.text())
            .collect();
        (!text.is_empty()).then_some(text)
    });
    let legend = match child(chart, "legend") {
        None => LegendPosition::None,
        Some(legend) => match child_value(legend, "legendPos") {
            Some("b") => LegendPosition::Bottom,
            Some("t") => LegendPosition::Top,
            Some("l") => LegendPosition::Left,
            _ => LegendPosition::Right,
        },
    };
    Some(Chart {
        id: 0,
        chart_type,
        grouping,
        title,
        legend,
        series,
        anchor: ChartAnchor::default(),
    })
}

/// A chart of a drawing, not numbered yet, with the size in pixels of a
/// one-cell anchor (see [`read_anchor`]).
pub(super) type DrawingChart = (Chart, Option<(f64, f64)>);

/// The charts of the drawing part at `drawing_path`, in the order of their
/// frames, each with the size of a one-cell anchor (see [`read_anchor`]).
/// Their ids are 0; the workbook numbers them.
pub(super) fn load_drawing_charts<R: Read + Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    drawing_path: &str,
) -> Result<Vec<DrawingChart>, XlsxError> {
    let rels = load_part_rels(archive, drawing_path)?;
    let Some(drawing) = read_part(archive, drawing_path)? else {
        return Ok(vec![]);
    };
    let mut charts = Vec::new();
    for anchor in drawing
        .children()
        .filter(|n| n.has_tag_name("twoCellAnchor") || n.has_tag_name("oneCellAnchor"))
    {
        let Some(path) = anchor
            .descendants()
            .find(|n| n.has_tag_name("chart"))
            .and_then(|n| n.attribute_ns(RELATIONSHIPS_NAMESPACE, "id"))
            .and_then(|id| rels.get(id))
        else {
            continue;
        };
        let Some(doc) = read_part(archive, path)? else {
            continue;
        };
        if let Some(mut chart) = read_chart(&doc) {
            let (anchor, size) = read_anchor(anchor);
            chart.anchor = anchor;
            charts.push((chart, size));
        }
    }
    Ok(charts)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn targets_resolve_against_their_part() {
        assert_eq!(
            resolve_part_target("xl/worksheets/sheet1.xml", "../drawings/drawing1.xml"),
            "xl/drawings/drawing1.xml"
        );
        assert_eq!(
            resolve_part_target("xl/drawings/drawing1.xml", "/xl/charts/chart3.xml"),
            "xl/charts/chart3.xml"
        );
    }

    #[test]
    fn a_stacked_bar_chart_with_title_and_colours() {
        let xml = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<c:chart>
  <c:title><c:tx><c:rich><a:p><a:r><a:t>Umsatz </a:t></a:r><a:r><a:t>2026</a:t></a:r></a:p></c:rich></c:tx></c:title>
  <c:plotArea><c:layout/>
    <c:barChart><c:barDir val="bar"/><c:grouping val="stacked"/>
      <c:ser><c:idx val="0"/><c:order val="0"/>
        <c:tx><c:strRef><c:f>Daten!$B$1</c:f><c:strCache><c:pt idx="0"><c:v>Nord</c:v></c:pt></c:strCache></c:strRef></c:tx>
        <c:spPr><a:solidFill><a:srgbClr val="4472c4"/></a:solidFill></c:spPr>
        <c:cat><c:strRef><c:f>Daten!$A$2:$A$5</c:f></c:strRef></c:cat>
        <c:val><c:numRef><c:f>Daten!$B$2:$B$5</c:f></c:numRef></c:val>
      </c:ser>
      <c:ser><c:tx><c:v>Plan</c:v></c:tx><c:val><c:numLit/></c:val></c:ser>
    </c:barChart>
  </c:plotArea>
  <c:legend><c:legendPos val="b"/></c:legend>
</c:chart></c:chartSpace>"#;
        let chart = read_chart(&XmlNode::parse_str(xml).unwrap()).unwrap();
        assert_eq!(chart.chart_type, ChartType::Bar);
        assert_eq!(chart.grouping, ChartGrouping::Stacked);
        assert_eq!(chart.title.as_deref(), Some("Umsatz 2026"));
        assert_eq!(chart.legend, LegendPosition::Bottom);
        // A series of literal values has no cells to refer to
        assert_eq!(chart.series.len(), 1);
        assert_eq!(chart.series[0].name.as_deref(), Some("Daten!$B$1"));
        assert_eq!(chart.series[0].color.as_deref(), Some("4472C4"));
        assert_eq!(
            chart.series[0].categories.as_deref(),
            Some("Daten!$A$2:$A$5")
        );
    }

    #[test]
    fn a_one_cell_anchor_ends_after_its_size() {
        let xml = r#"<wsDr><oneCellAnchor><from><col>3</col><colOff>0</colOff><row>1</row><rowOff>95250</rowOff></from><ext cx="2857500" cy="952500"/></oneCellAnchor></wsDr>"#;
        let doc = XmlNode::parse_str(xml).unwrap();
        let (mut anchor, size) = read_anchor(doc.children().next().unwrap());
        assert_eq!(anchor.from_column, 4);
        assert_eq!(anchor.from_row_offset, 10.0);
        assert_eq!(size, Some((300.0, 100.0)));
        // Columns of 100 px, rows of 20 px
        end_anchor(&mut anchor, size.unwrap(), |_| 100.0, |_| 20.0);
        assert_eq!((anchor.to_column, anchor.to_column_offset), (7, 0.0));
        assert_eq!((anchor.to_row, anchor.to_row_offset), (7, 10.0));
    }

    #[test]
    fn a_chart_kind_ironcalc_does_not_show_is_skipped() {
        let xml = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:radarChart/></c:plotArea></c:chart></c:chartSpace>"#;
        assert!(read_chart(&XmlNode::parse_str(xml).unwrap()).is_none());
    }
}
