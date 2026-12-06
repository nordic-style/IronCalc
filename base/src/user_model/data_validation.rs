use crate::{
    data_validation::{CellRect, DataValidationFailure},
    expressions::types::Area,
    types::DataValidation,
};

use super::{common::UserModel, history::Diff};

const VALIDATION_TYPES: [&str; 8] = [
    "none",
    "whole",
    "decimal",
    "list",
    "date",
    "time",
    "textLength",
    "custom",
];

impl UserModel<'_> {
    /// Returns the data validation rules of `sheet` as stored.
    pub fn get_data_validations(&self, sheet: u32) -> Result<Vec<DataValidation>, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .data_validations
            .clone())
    }

    /// Returns the rule that applies to the cell, if any.
    ///
    /// See also:
    /// * [crate::Model::get_data_validation]
    pub fn get_data_validation(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<DataValidation>, String> {
        self.model.get_data_validation(sheet, row, column)
    }

    /// Returns the options of the list rule that applies to the cell.
    ///
    /// See also:
    /// * [crate::Model::get_data_validation_list]
    pub fn get_data_validation_list(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<Vec<String>>, String> {
        self.model.get_data_validation_list(sheet, row, column)
    }

    /// Checks an entry against the rule of the cell without storing it.
    ///
    /// See also:
    /// * [crate::Model::check_data_validation]
    pub fn check_data_validation(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        input: &str,
    ) -> Result<Option<DataValidationFailure>, String> {
        self.model.check_data_validation(sheet, row, column, input)
    }

    /// Sets `rule` on the cells of `area`. Rules that covered some of these
    /// cells keep only their other cells. The `sqref` of `rule` is replaced
    /// by the area. One entry in the undo/redo history.
    pub fn set_data_validation(&mut self, area: &Area, rule: DataValidation) -> Result<(), String> {
        if !VALIDATION_TYPES.contains(&rule.validation_type.as_str()) {
            return Err(format!(
                "Invalid data validation type: '{}'",
                rule.validation_type
            ));
        }
        if rule.validation_type == "list" && rule.formula1.as_deref().unwrap_or("").is_empty() {
            return Err("A list needs its options or a source range".to_string());
        }
        let rect = area_rect(area)?;
        let mut new_value = self.model.data_validations_without(area.sheet, &rect)?;
        new_value.push(DataValidation {
            sqref: rect_sqref(&rect),
            ..rule
        });
        self.set_data_validations(area.sheet, new_value)
    }

    /// Removes every rule from the cells of `area`. One entry in the
    /// undo/redo history; nothing happens if there was no rule there.
    pub fn delete_data_validation(&mut self, area: &Area) -> Result<(), String> {
        let rect = area_rect(area)?;
        let new_value = self.model.data_validations_without(area.sheet, &rect)?;
        self.set_data_validations(area.sheet, new_value)
    }

    fn set_data_validations(
        &mut self,
        sheet: u32,
        new_value: Vec<DataValidation>,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        if worksheet.data_validations == new_value {
            return Ok(());
        }
        let old_value = std::mem::replace(&mut worksheet.data_validations, new_value.clone());
        self.push_diff_list(vec![Diff::SetDataValidations {
            sheet,
            old_value,
            new_value,
        }]);
        Ok(())
    }
}

fn area_rect(area: &Area) -> Result<CellRect, String> {
    if area.row < 1 || area.column < 1 || area.width < 1 || area.height < 1 {
        return Err("Invalid area".to_string());
    }
    Ok(CellRect {
        row_start: area.row,
        column_start: area.column,
        row_end: area.row + area.height - 1,
        column_end: area.column + area.width - 1,
    })
}

fn rect_sqref(rect: &CellRect) -> String {
    crate::data_validation::to_sqref(&[*rect])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{
        expressions::types::Area, test::util::new_empty_model, types::DataValidation, UserModel,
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

    fn list(formula: &str) -> DataValidation {
        DataValidation {
            validation_type: "list".to_string(),
            formula1: Some(formula.to_string()),
            allow_blank: true,
            show_error_message: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_list_from_literal_options_and_from_a_range() {
        let mut model = UserModel::from_model(new_empty_model());
        model
            .set_data_validation(&area(2, 2, 1, 3), list("\"offen,erledigt\""))
            .unwrap();
        model.set_user_input(0, 1, 5, "rot").unwrap();
        model.set_user_input(0, 2, 5, "").unwrap();
        model.set_user_input(0, 3, 5, "grün").unwrap();
        model
            .set_data_validation(&area(2, 3, 1, 1), list("$E$1:$E$3"))
            .unwrap();

        assert_eq!(
            model.get_data_validation_list(0, 3, 2).unwrap(),
            Some(vec!["offen".to_string(), "erledigt".to_string()])
        );
        assert_eq!(
            model.get_data_validation_list(0, 2, 3).unwrap(),
            Some(vec!["rot".to_string(), "grün".to_string()])
        );
        assert_eq!(model.get_data_validation_list(0, 5, 2).unwrap(), None);
        assert_eq!(model.get_data_validations(0).unwrap()[0].sqref, "B2:B4");
    }

    #[test]
    fn entries_outside_the_list_are_refused() {
        let mut model = UserModel::from_model(new_empty_model());
        let mut rule = list("\"Ja,Nein\"");
        rule.error = Some("Bitte Ja oder Nein".to_string());
        model.set_data_validation(&area(1, 1, 1, 1), rule).unwrap();

        assert_eq!(model.check_data_validation(0, 1, 1, "nein").unwrap(), None);
        assert_eq!(model.check_data_validation(0, 1, 1, "").unwrap(), None);
        assert_eq!(model.check_data_validation(0, 1, 1, "=B1").unwrap(), None);
        let failure = model
            .check_data_validation(0, 1, 1, "Vielleicht")
            .unwrap()
            .unwrap();
        assert_eq!(failure.error_style, "stop");
        assert_eq!(failure.error.as_deref(), Some("Bitte Ja oder Nein"));
        // Other cells are free
        assert_eq!(model.check_data_validation(0, 2, 1, "egal").unwrap(), None);
    }

    #[test]
    fn number_and_length_rules() {
        let mut model = UserModel::from_model(new_empty_model());
        model
            .set_data_validation(
                &area(1, 1, 1, 1),
                DataValidation {
                    validation_type: "whole".to_string(),
                    formula1: Some("1".to_string()),
                    formula2: Some("10".to_string()),
                    show_error_message: true,
                    ..Default::default()
                },
            )
            .unwrap();
        model.set_user_input(0, 1, 3, "5").unwrap();
        model
            .set_data_validation(
                &area(1, 2, 1, 1),
                DataValidation {
                    validation_type: "textLength".to_string(),
                    operator: Some("lessThanOrEqual".to_string()),
                    formula1: Some("$C$1".to_string()),
                    show_error_message: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(model.check_data_validation(0, 1, 1, "7").unwrap(), None);
        assert!(model
            .check_data_validation(0, 1, 1, "7.5")
            .unwrap()
            .is_some());
        assert!(model
            .check_data_validation(0, 1, 1, "11")
            .unwrap()
            .is_some());
        assert!(model.check_data_validation(0, 1, 1, "x").unwrap().is_some());
        assert_eq!(model.check_data_validation(0, 1, 2, "abcde").unwrap(), None);
        assert!(model
            .check_data_validation(0, 1, 2, "abcdef")
            .unwrap()
            .is_some());
    }

    #[test]
    fn setting_over_part_of_a_rule_splits_it_and_undo_restores_it() {
        let mut model = UserModel::from_model(new_empty_model());
        model
            .set_data_validation(&area(1, 1, 1, 5), list("\"a,b\""))
            .unwrap();
        model
            .set_data_validation(&area(3, 1, 1, 1), list("\"x,y\""))
            .unwrap();
        let sqrefs: Vec<String> = model
            .get_data_validations(0)
            .unwrap()
            .into_iter()
            .map(|rule| rule.sqref)
            .collect();
        assert_eq!(sqrefs, vec!["A1:A2 A4:A5", "A3"]);
        model.delete_data_validation(&area(4, 1, 1, 2)).unwrap();
        assert_eq!(model.get_data_validations(0).unwrap()[0].sqref, "A1:A2");

        model.undo().unwrap();
        model.undo().unwrap();
        assert_eq!(model.get_data_validations(0).unwrap()[0].sqref, "A1:A5");
        model.redo().unwrap();
        assert_eq!(model.get_data_validations(0).unwrap().len(), 2);
    }

    #[test]
    fn rules_reach_another_model_through_the_send_queue() {
        let mut model = UserModel::from_model(new_empty_model());
        let mut other = UserModel::from_model(new_empty_model());
        model.flush_send_queue();
        model
            .set_data_validation(&area(2, 2, 1, 1), list("\"a,b\""))
            .unwrap();
        other
            .apply_external_diffs(&model.flush_send_queue())
            .unwrap();
        assert_eq!(
            other.get_data_validation_list(0, 2, 2).unwrap(),
            Some(vec!["a".to_string(), "b".to_string()])
        );
    }

    #[test]
    fn unknown_types_and_empty_lists_are_refused() {
        let mut model = UserModel::from_model(new_empty_model());
        let rule = DataValidation {
            validation_type: "colour".to_string(),
            ..Default::default()
        };
        assert!(model.set_data_validation(&area(1, 1, 1, 1), rule).is_err());
        assert!(model
            .set_data_validation(&area(1, 1, 1, 1), list(""))
            .is_err());
    }
}
