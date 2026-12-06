use crate::{
    charts::ChartData,
    data_validation::CellRect,
    expressions::types::Area,
    types::{Chart, ChartType},
};

use super::{common::UserModel, history::Diff};

impl UserModel<'_> {
    /// Returns the charts of `sheet`.
    pub fn get_charts(&self, sheet: u32) -> Result<Vec<Chart>, String> {
        Ok(self.model.workbook.worksheet(sheet)?.charts.clone())
    }

    /// Returns what the chart shows, see [crate::Model::get_chart_data].
    pub fn get_chart_data(&self, sheet: u32, id: u32) -> Result<ChartData, String> {
        self.model.get_chart_data(sheet, id)
    }

    /// Adds `chart` to `sheet` and returns the id it got (any id in `chart`
    /// is replaced). One entry in the undo/redo history.
    pub fn add_chart(&mut self, sheet: u32, mut chart: Chart) -> Result<u32, String> {
        check_anchor(&chart)?;
        let id = self
            .model
            .workbook
            .worksheets
            .iter()
            .flat_map(|worksheet| worksheet.charts.iter().map(|chart| chart.id))
            .max()
            .unwrap_or(0)
            + 1;
        chart.id = id;
        let mut charts = self.get_charts(sheet)?;
        charts.push(chart);
        self.set_charts(sheet, charts)?;
        Ok(id)
    }

    /// Adds a chart of the cells of `area`, laid out as
    /// [crate::Model::chart_from_area] guesses it, and returns its id.
    pub fn add_chart_from_area(
        &mut self,
        area: &Area,
        chart_type: ChartType,
    ) -> Result<u32, String> {
        if area.width < 1 || area.height < 1 {
            return Err("Invalid area".to_string());
        }
        let rect = CellRect {
            row_start: area.row,
            column_start: area.column,
            row_end: area.row + area.height - 1,
            column_end: area.column + area.width - 1,
        };
        let chart = self.model.chart_from_area(area.sheet, &rect, chart_type)?;
        self.add_chart(area.sheet, chart)
    }

    /// Replaces the chart with the id of `chart`. One entry in the undo/redo
    /// history.
    pub fn update_chart(&mut self, sheet: u32, chart: Chart) -> Result<(), String> {
        check_anchor(&chart)?;
        let mut charts = self.get_charts(sheet)?;
        let index = charts
            .iter()
            .position(|old| old.id == chart.id)
            .ok_or_else(|| format!("Chart {} not found", chart.id))?;
        charts[index] = chart;
        self.set_charts(sheet, charts)
    }

    /// Removes the chart `id` from `sheet`. One entry in the undo/redo history.
    pub fn delete_chart(&mut self, sheet: u32, id: u32) -> Result<(), String> {
        let mut charts = self.get_charts(sheet)?;
        let count = charts.len();
        charts.retain(|chart| chart.id != id);
        if charts.len() == count {
            return Err(format!("Chart {id} not found"));
        }
        self.set_charts(sheet, charts)
    }

    fn set_charts(&mut self, sheet: u32, new_value: Vec<Chart>) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        if worksheet.charts == new_value {
            return Ok(());
        }
        let old_value = std::mem::replace(&mut worksheet.charts, new_value.clone());
        self.push_diff_list(vec![Diff::SetCharts {
            sheet,
            old_value,
            new_value,
        }]);
        Ok(())
    }
}

fn check_anchor(chart: &Chart) -> Result<(), String> {
    let anchor = &chart.anchor;
    if anchor.from_row < 1
        || anchor.from_column < 1
        || anchor.to_row < anchor.from_row
        || anchor.to_column < anchor.from_column
    {
        return Err("Invalid chart anchor".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{
        expressions::types::Area,
        test::util::new_empty_model,
        types::{ChartType, LegendPosition},
        UserModel,
    };

    fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
        Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        }
    }

    /// Quarter, Nord, Süd in rows 1..=4.
    fn sales() -> UserModel<'static> {
        let mut model = UserModel::from_model(new_empty_model());
        for (row, values) in [
            ["", "Nord", "Süd"],
            ["Q1", "10", "7"],
            ["Q2", "12", "9"],
            ["Q3", "8", "11"],
        ]
        .iter()
        .enumerate()
        {
            for (column, value) in values.iter().enumerate() {
                model
                    .set_user_input(0, row as i32 + 1, column as i32 + 1, value)
                    .unwrap();
            }
        }
        model
    }

    #[test]
    fn a_chart_from_a_table_with_headers() {
        let mut model = sales();
        let id = model
            .add_chart_from_area(&area(1, 1, 3, 4), ChartType::Column)
            .unwrap();
        let chart = &model.get_charts(0).unwrap()[0];
        assert_eq!(chart.id, id);
        assert_eq!(chart.series.len(), 2);
        assert_eq!(chart.series[0].values, "Sheet1!$B$2:$B$4");
        assert_eq!(chart.series[0].name.as_deref(), Some("Sheet1!$B$1"));
        assert_eq!(
            chart.series[1].categories.as_deref(),
            Some("Sheet1!$A$2:$A$4")
        );
        assert_eq!(chart.anchor.from_column, 5);

        let data = model.get_chart_data(0, id).unwrap();
        assert_eq!(data.series[1].name, "Süd");
        assert_eq!(data.series[0].categories, vec!["Q1", "Q2", "Q3"]);
        assert_eq!(
            data.series[1].values,
            vec![Some(7.0), Some(9.0), Some(11.0)]
        );

        // The chart follows the cells
        model.set_user_input(0, 3, 3, "20").unwrap();
        let data = model.get_chart_data(0, id).unwrap();
        assert_eq!(data.series[1].values[1], Some(20.0));
    }

    #[test]
    fn a_wide_range_has_its_series_in_rows() {
        let mut model = UserModel::from_model(new_empty_model());
        for column in 1..=6 {
            model
                .set_user_input(0, 1, column, &column.to_string())
                .unwrap();
            model
                .set_user_input(0, 2, column, &(column * 2).to_string())
                .unwrap();
        }
        let id = model
            .add_chart_from_area(&area(1, 1, 6, 2), ChartType::Line)
            .unwrap();
        let data = model.get_chart_data(0, id).unwrap();
        assert_eq!(data.series.len(), 2);
        assert_eq!(data.series[1].values.len(), 6);
        assert_eq!(data.series[0].categories[5], "6");
    }

    #[test]
    fn a_scatter_chart_takes_the_first_column_as_x() {
        let mut model = UserModel::from_model(new_empty_model());
        for row in 1..=3 {
            model
                .set_user_input(0, row, 1, &(row * 10).to_string())
                .unwrap();
            model
                .set_user_input(0, row, 2, &(row * row).to_string())
                .unwrap();
        }
        let id = model
            .add_chart_from_area(&area(1, 1, 2, 3), ChartType::Scatter)
            .unwrap();
        let data = model.get_chart_data(0, id).unwrap();
        assert_eq!(data.series.len(), 1);
        assert_eq!(
            data.series[0].category_numbers,
            vec![Some(10.0), Some(20.0), Some(30.0)]
        );
        assert_eq!(data.series[0].values[2], Some(9.0));
    }

    #[test]
    fn update_delete_undo_and_another_model() {
        let mut model = sales();
        let mut other = UserModel::from_model(new_empty_model());
        model.flush_send_queue();
        let id = model
            .add_chart_from_area(&area(1, 1, 3, 4), ChartType::Column)
            .unwrap();
        let mut chart = model.get_charts(0).unwrap()[0].clone();
        chart.chart_type = ChartType::Pie;
        chart.title = Some("Umsatz".to_string());
        chart.legend = LegendPosition::Bottom;
        model.update_chart(0, chart).unwrap();
        assert_eq!(model.get_charts(0).unwrap()[0].chart_type, ChartType::Pie);

        other
            .apply_external_diffs(&model.flush_send_queue())
            .unwrap();
        assert_eq!(
            other.get_charts(0).unwrap()[0].title.as_deref(),
            Some("Umsatz")
        );

        model.delete_chart(0, id).unwrap();
        assert!(model.get_charts(0).unwrap().is_empty());
        model.undo().unwrap();
        assert_eq!(model.get_charts(0).unwrap()[0].chart_type, ChartType::Pie);
        model.undo().unwrap();
        assert_eq!(
            model.get_charts(0).unwrap()[0].chart_type,
            ChartType::Column
        );
        assert!(model.delete_chart(0, 99).is_err());
    }

    #[test]
    fn ids_are_unique_in_the_workbook() {
        let mut model = sales();
        model.new_sheet().unwrap();
        let first = model
            .add_chart_from_area(&area(1, 1, 3, 4), ChartType::Bar)
            .unwrap();
        let chart = model.get_charts(0).unwrap()[0].clone();
        let second = model.add_chart(1, chart).unwrap();
        assert_ne!(first, second);
    }
}
