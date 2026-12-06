//! Charts: the values a chart shows, read from the cells its series refer
//! to, and a chart made from a range of cells the way spreadsheets guess it.
//!
//! What a chart looks like is up to each front end; the engine keeps the
//! chart (see [`Chart`]) and hands out its data already resolved, so every
//! front end draws the same values.

use serde::{Deserialize, Serialize};

use crate::{
    cell::CellValue,
    data_validation::CellRect,
    expressions::utils::{number_to_column, quote_name},
    model::Model,
    types::{Chart, ChartAnchor, ChartSeries, ChartType},
};

/// A series has at most this many points; the rest of a range is cut.
const MAX_CHART_POINTS: usize = 10_000;

/// A new chart covers this many columns and rows.
const NEW_CHART_COLUMNS: i32 = 5;
const NEW_CHART_ROWS: i32 = 12;

/// The values of one series as a chart shows them.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct ChartSeriesData {
    /// The displayed name; empty if the series has none
    pub name: String,
    pub color: Option<String>,
    /// The displayed categories; 1, 2, 3... if the series has none
    pub categories: Vec<String>,
    /// The categories as numbers where they are numbers (the x values of a
    /// scatter chart)
    pub category_numbers: Vec<Option<f64>>,
    /// One per point; `None` where the cell holds no number
    pub values: Vec<Option<f64>>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct ChartData {
    pub series: Vec<ChartSeriesData>,
}

fn reference(sheet_name: &str, rect: &CellRect) -> String {
    let column = |c: i32| number_to_column(c).unwrap_or_default();
    let start = format!("${}${}", column(rect.column_start), rect.row_start);
    if rect.row_start == rect.row_end && rect.column_start == rect.column_end {
        format!("{}!{start}", quote_name(sheet_name))
    } else {
        format!(
            "{}!{start}:${}${}",
            quote_name(sheet_name),
            column(rect.column_end),
            rect.row_end
        )
    }
}

fn single(row: i32, column: i32) -> CellRect {
    CellRect {
        row_start: row,
        column_start: column,
        row_end: row,
        column_end: column,
    }
}

impl Model<'_> {
    /// Returns the chart `id` of `sheet`.
    pub fn get_chart(&self, sheet: u32, id: u32) -> Result<Chart, String> {
        self.workbook
            .worksheet(sheet)?
            .charts
            .iter()
            .find(|chart| chart.id == id)
            .cloned()
            .ok_or_else(|| format!("Chart {id} not found"))
    }

    /// The cells of a reference in reading order, cut after
    /// [`MAX_CHART_POINTS`]. Empty if the reference cannot be read.
    fn chart_cells(&self, sheet: u32, formula: &str) -> Vec<(u32, i32, i32)> {
        let Some((source_sheet, rect)) = self.reference_rect(sheet, formula) else {
            return vec![];
        };
        let mut cells = Vec::new();
        for row in rect.row_start..=rect.row_end {
            for column in rect.column_start..=rect.column_end {
                cells.push((source_sheet, row, column));
                if cells.len() == MAX_CHART_POINTS {
                    return cells;
                }
            }
        }
        cells
    }

    fn cell_number(&self, sheet: u32, row: i32, column: i32) -> Option<f64> {
        match self.get_cell_value_by_index(sheet, row, column).ok()? {
            CellValue::Number(number) => Some(number),
            _ => None,
        }
    }

    /// Returns what the chart `id` of `sheet` shows: for every series its
    /// name, categories and values as they are in the cells now.
    pub fn get_chart_data(&self, sheet: u32, id: u32) -> Result<ChartData, String> {
        let chart = self.get_chart(sheet, id)?;
        let mut series = Vec::new();
        for chart_series in &chart.series {
            let values: Vec<Option<f64>> = self
                .chart_cells(sheet, &chart_series.values)
                .into_iter()
                .map(|(s, row, column)| self.cell_number(s, row, column))
                .collect();
            let (categories, category_numbers) = match &chart_series.categories {
                Some(formula) => {
                    let mut categories = Vec::new();
                    let mut numbers = Vec::new();
                    for (s, row, column) in self.chart_cells(sheet, formula) {
                        categories.push(self.get_formatted_cell_value(s, row, column)?);
                        numbers.push(self.cell_number(s, row, column));
                    }
                    (categories, numbers)
                }
                None => (1..=values.len())
                    .map(|n| (n.to_string(), Some(n as f64)))
                    .unzip(),
            };
            let name = match &chart_series.name {
                Some(name) => match self.reference_rect(sheet, name) {
                    Some((s, rect)) => {
                        self.get_formatted_cell_value(s, rect.row_start, rect.column_start)?
                    }
                    None => name.clone(),
                },
                None => String::new(),
            };
            series.push(ChartSeriesData {
                name,
                color: chart_series.color.clone(),
                categories,
                category_numbers,
                values,
            });
        }
        Ok(ChartData { series })
    }

    fn holds_text(&self, sheet: u32, row: i32, column: i32) -> bool {
        matches!(
            self.get_cell_value_by_index(sheet, row, column),
            Ok(CellValue::String(_))
        )
    }

    fn holds_number(&self, sheet: u32, row: i32, column: i32) -> bool {
        self.cell_number(sheet, row, column).is_some()
    }

    /// A chart of the cells of an area, laid out the way spreadsheets guess
    /// it: a first row of text names the series, a first column of text
    /// holds the categories, and the series run along the longer side of
    /// the numbers. A scatter chart takes the first column of numbers as its
    /// x values. The chart is placed to the right of the area and has no id
    /// yet.
    pub(crate) fn chart_from_area(
        &self,
        sheet: u32,
        area: &CellRect,
        chart_type: ChartType,
    ) -> Result<Chart, String> {
        let sheet_name = self.workbook.worksheet(sheet)?.get_name();
        let CellRect {
            row_start,
            column_start,
            row_end,
            column_end,
        } = *area;
        // A header row needs text and no numbers right of its first cell,
        // a label column the same below its first cell.
        let header_row = row_end > row_start
            && (column_start + 1..=column_end).any(|c| self.holds_text(sheet, row_start, c))
            && !(column_start + 1..=column_end).any(|c| self.holds_number(sheet, row_start, c));
        let label_column = column_end > column_start
            && (row_start + 1..=row_end).any(|r| self.holds_text(sheet, r, column_start))
            && !(row_start + 1..=row_end).any(|r| self.holds_number(sheet, r, column_start));
        // A header row and a label column meet in the corner cell, which
        // belongs to neither.
        let data_row_start = if header_row { row_start + 1 } else { row_start };
        let mut data_column_start = if label_column {
            column_start + 1
        } else {
            column_start
        };
        let mut x_values = None;
        if chart_type == ChartType::Scatter && !label_column && column_end > column_start {
            x_values = Some(reference(
                &sheet_name,
                &CellRect {
                    row_start: data_row_start,
                    column_start,
                    row_end,
                    column_end: column_start,
                },
            ));
            data_column_start = column_start + 1;
        }
        let data_rows = row_end - data_row_start + 1;
        let data_columns = column_end - data_column_start + 1;
        if data_rows < 1 || data_columns < 1 {
            return Err("The area holds no values for a chart".to_string());
        }
        let in_columns = chart_type == ChartType::Scatter || data_rows >= data_columns;
        let mut series = Vec::new();
        if in_columns {
            let categories = x_values.or_else(|| {
                label_column.then(|| {
                    reference(
                        &sheet_name,
                        &CellRect {
                            row_start: data_row_start,
                            column_start,
                            row_end,
                            column_end: column_start,
                        },
                    )
                })
            });
            for column in data_column_start..=column_end {
                series.push(ChartSeries {
                    name: header_row.then(|| reference(&sheet_name, &single(row_start, column))),
                    categories: categories.clone(),
                    values: reference(
                        &sheet_name,
                        &CellRect {
                            row_start: data_row_start,
                            column_start: column,
                            row_end,
                            column_end: column,
                        },
                    ),
                    color: None,
                });
            }
        } else {
            let categories = header_row.then(|| {
                reference(
                    &sheet_name,
                    &CellRect {
                        row_start,
                        column_start: data_column_start,
                        row_end: row_start,
                        column_end,
                    },
                )
            });
            for row in data_row_start..=row_end {
                series.push(ChartSeries {
                    name: label_column.then(|| reference(&sheet_name, &single(row, column_start))),
                    categories: categories.clone(),
                    values: reference(
                        &sheet_name,
                        &CellRect {
                            row_start: row,
                            column_start: data_column_start,
                            row_end: row,
                            column_end,
                        },
                    ),
                    color: None,
                });
            }
        }
        let from_column = column_end + 2;
        Ok(Chart {
            id: 0,
            chart_type,
            series,
            anchor: ChartAnchor {
                from_row: row_start,
                from_column,
                to_row: row_start + NEW_CHART_ROWS,
                to_column: from_column + NEW_CHART_COLUMNS,
                ..Default::default()
            },
            ..Default::default()
        })
    }
}
