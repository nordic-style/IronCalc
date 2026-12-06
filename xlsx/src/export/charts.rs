//! Charts: one drawing part for every worksheet with charts and one chart
//! part for every chart (ECMA-376-1:2016 section 20.5, SpreadsheetML
//! drawing, and section 21.2, DrawingML charts). Only what IronCalc keeps of
//! a chart is written; elements follow the order the schemas require.

use ironcalc_base::types::{Chart, ChartGrouping, ChartSeries, ChartType, LegendPosition};

use super::{escape::escape_xml, xml_constants::XML_DECLARATION};

/// English Metric Units per pixel at 96 dpi.
const EMU_PER_PIXEL: f64 = 9525.0;

const CATEGORY_AXIS_ID: u32 = 10;
const VALUE_AXIS_ID: u32 = 100;

fn emu(pixels: f64) -> i64 {
    (pixels.max(0.0) * EMU_PER_PIXEL).round() as i64
}

/// `xl/drawings/drawingN.xml`: one anchored frame per chart; the chart of
/// frame `k` (counting from 1) is relationship `rIdk` of the drawing.
pub(crate) fn get_drawing_xml(charts: &[Chart]) -> String {
    let anchors: Vec<String> = charts
        .iter()
        .enumerate()
        .map(|(index, chart)| {
            let a = &chart.anchor;
            let k = index + 1;
            format!(
                "<xdr:twoCellAnchor>\
<xdr:from><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from>\
<xdr:to><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:to>\
<xdr:graphicFrame macro=\"\">\
<xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Chart {k}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>\
<xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm>\
<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
<c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId{k}\"/>\
</a:graphicData></a:graphic>\
</xdr:graphicFrame>\
<xdr:clientData/>\
</xdr:twoCellAnchor>",
                a.from_column - 1,
                emu(a.from_column_offset),
                a.from_row - 1,
                emu(a.from_row_offset),
                a.to_column - 1,
                emu(a.to_column_offset),
                a.to_row - 1,
                emu(a.to_row_offset),
                k + 1,
            )
        })
        .collect();
    format!(
        "{XML_DECLARATION}\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">{}</xdr:wsDr>",
        anchors.join("")
    )
}

/// `xl/drawings/_rels/drawingN.xml.rels` for charts numbered `numbers` in
/// the workbook (`xl/charts/chartM.xml`).
pub(crate) fn get_drawing_xml_rels(numbers: &[usize]) -> String {
    let relationships: Vec<String> = numbers
        .iter()
        .enumerate()
        .map(|(index, number)| {
            format!(
                "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"../charts/chart{number}.xml\"/>",
                index + 1
            )
        })
        .collect();
    format!(
        "{XML_DECLARATION}\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
        relationships.join("")
    )
}

/// A series name is a reference if it reads like one (`Sheet1!$B$1`,
/// `'My sheet'!B1`); anything else is the name itself.
fn is_reference(text: &str) -> bool {
    let Some((sheet, cell)) = text.rsplit_once('!') else {
        return false;
    };
    let cell = cell.replace('$', "");
    let letters = cell.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let digits = &cell[letters..];
    !sheet.is_empty()
        && (1..=3).contains(&letters)
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
}

fn series_text(series: &ChartSeries) -> String {
    match &series.name {
        Some(name) if is_reference(name) => format!(
            "<c:tx><c:strRef><c:f>{}</c:f></c:strRef></c:tx>",
            escape_xml(name)
        ),
        Some(name) => format!("<c:tx><c:v>{}</c:v></c:tx>", escape_xml(name)),
        None => String::new(),
    }
}

fn solid_fill(color: &str) -> String {
    format!(
        "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
        escape_xml(color)
    )
}

/// The shape properties of a series: filled shapes, a line, or markers only.
fn series_shape(series: &ChartSeries, chart_type: ChartType) -> String {
    match chart_type {
        ChartType::Line => match &series.color {
            Some(color) => format!(
                "<c:spPr><a:ln w=\"28575\" cap=\"rnd\">{}<a:round/></a:ln></c:spPr>",
                solid_fill(color)
            ),
            None => String::new(),
        },
        ChartType::Scatter => format!(
            "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/>{}</c:marker>",
            series
                .color
                .as_ref()
                .map(|color| format!("<c:spPr>{}</c:spPr>", solid_fill(color)))
                .unwrap_or_default()
        ),
        _ => series
            .color
            .as_ref()
            .map(|color| format!("<c:spPr>{}</c:spPr>", solid_fill(color)))
            .unwrap_or_default(),
    }
}

fn series_xml(index: usize, series: &ChartSeries, chart_type: ChartType) -> String {
    let head = format!(
        "<c:idx val=\"{index}\"/><c:order val=\"{index}\"/>{}{}",
        series_text(series),
        series_shape(series, chart_type)
    );
    let values = escape_xml(&series.values);
    let categories = series.categories.as_deref().map(escape_xml);
    match chart_type {
        ChartType::Scatter => format!(
            "<c:ser>{head}{}<c:yVal><c:numRef><c:f>{values}</c:f></c:numRef></c:yVal><c:smooth val=\"0\"/></c:ser>",
            categories
                .map(|f| format!("<c:xVal><c:numRef><c:f>{f}</c:f></c:numRef></c:xVal>"))
                .unwrap_or_default()
        ),
        _ => {
            let invert = if matches!(chart_type, ChartType::Column | ChartType::Bar) {
                "<c:invertIfNegative val=\"0\"/>"
            } else if chart_type == ChartType::Line {
                "<c:marker><c:symbol val=\"none\"/></c:marker>"
            } else {
                ""
            };
            let smooth = if chart_type == ChartType::Line {
                "<c:smooth val=\"0\"/>"
            } else {
                ""
            };
            format!(
                "<c:ser>{head}{invert}{}<c:val><c:numRef><c:f>{values}</c:f></c:numRef></c:val>{smooth}</c:ser>",
                categories
                    .map(|f| format!("<c:cat><c:strRef><c:f>{f}</c:f></c:strRef></c:cat>"))
                    .unwrap_or_default()
            )
        }
    }
}

fn axes_ids() -> String {
    format!("<c:axId val=\"{CATEGORY_AXIS_ID}\"/><c:axId val=\"{VALUE_AXIS_ID}\"/>")
}

fn category_axis(position: &str) -> String {
    format!(
        "<c:catAx><c:axId val=\"{CATEGORY_AXIS_ID}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{position}\"/><c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{VALUE_AXIS_ID}\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>"
    )
}

fn value_axis(id: u32, cross: u32, position: &str, gridlines: bool, between: bool) -> String {
    format!(
        "<c:valAx><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{position}\"/>{}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"{}\"/></c:valAx>",
        if gridlines { "<c:majorGridlines/>" } else { "" },
        if between { "between" } else { "midCat" }
    )
}

fn plot_area(chart: &Chart) -> String {
    let series: String = chart
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| series_xml(index, series, chart.chart_type))
        .collect();
    let grouping = |clustered: &str| match chart.grouping {
        ChartGrouping::Clustered => clustered.to_string(),
        ChartGrouping::Stacked => "stacked".to_string(),
        ChartGrouping::PercentStacked => "percentStacked".to_string(),
    };
    let body = match chart.chart_type {
        ChartType::Column | ChartType::Bar => {
            let direction = if chart.chart_type == ChartType::Bar {
                "bar"
            } else {
                "col"
            };
            let overlap = if chart.grouping == ChartGrouping::Clustered {
                ""
            } else {
                "<c:overlap val=\"100\"/>"
            };
            let (category_position, value_position) = if chart.chart_type == ChartType::Bar {
                ("l", "b")
            } else {
                ("b", "l")
            };
            format!(
                "<c:barChart><c:barDir val=\"{direction}\"/><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{series}<c:gapWidth val=\"150\"/>{overlap}{}</c:barChart>{}{}",
                grouping("clustered"),
                axes_ids(),
                category_axis(category_position),
                value_axis(VALUE_AXIS_ID, CATEGORY_AXIS_ID, value_position, true, true)
            )
        }
        ChartType::Line => format!(
            "<c:lineChart><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{series}<c:marker val=\"1\"/>{}</c:lineChart>{}{}",
            grouping("standard"),
            axes_ids(),
            category_axis("b"),
            value_axis(VALUE_AXIS_ID, CATEGORY_AXIS_ID, "l", true, true)
        ),
        ChartType::Area => format!(
            "<c:areaChart><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{series}{}</c:areaChart>{}{}",
            grouping("standard"),
            axes_ids(),
            category_axis("b"),
            value_axis(VALUE_AXIS_ID, CATEGORY_AXIS_ID, "l", true, false)
        ),
        ChartType::Pie => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
        ChartType::Doughnut => format!(
            "<c:doughnutChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/><c:holeSize val=\"50\"/></c:doughnutChart>"
        ),
        ChartType::Scatter => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{series}{}</c:scatterChart>{}{}",
            axes_ids(),
            value_axis(CATEGORY_AXIS_ID, VALUE_AXIS_ID, "b", false, false),
            value_axis(VALUE_AXIS_ID, CATEGORY_AXIS_ID, "l", true, false)
        ),
    };
    format!("<c:plotArea><c:layout/>{body}</c:plotArea>")
}

/// `xl/charts/chartN.xml`
pub(crate) fn get_chart_xml(chart: &Chart) -> String {
    let title = match &chart.title {
        Some(title) => format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>",
            escape_xml(title)
        ),
        None => "<c:autoTitleDeleted val=\"1\"/>".to_string(),
    };
    let legend_position = match chart.legend {
        LegendPosition::None => None,
        LegendPosition::Right => Some("r"),
        LegendPosition::Bottom => Some("b"),
        LegendPosition::Top => Some("t"),
        LegendPosition::Left => Some("l"),
    };
    let legend = legend_position
        .map(|position| {
            format!("<c:legend><c:legendPos val=\"{position}\"/><c:overlay val=\"0\"/></c:legend>")
        })
        .unwrap_or_default();
    format!(
        "{XML_DECLARATION}\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:roundedCorners val=\"0\"/><c:chart>{title}{}{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart></c:chartSpace>",
        plot_area(chart)
    )
}

#[cfg(test)]
mod tests {
    use super::is_reference;

    #[test]
    fn references_and_names() {
        assert!(is_reference("Sheet1!$B$1"));
        assert!(is_reference("'My sheet'!B1"));
        assert!(!is_reference("Umsatz"));
        assert!(!is_reference("Hallo!"));
        assert!(!is_reference("Plan!Ist"));
    }
}
