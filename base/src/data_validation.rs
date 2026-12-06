//! Data validation: which rule applies to a cell, the options of a list rule
//! and whether an entry satisfies the rule of its cell.
//!
//! Rules are stored as written in the file (see [`DataValidation`]). Their
//! ranges (`sqref`) are kept as text; this module reads them into rectangles
//! and writes them back when a rule is set on or removed from part of them.

use serde::{Deserialize, Serialize};

use crate::{
    cell::CellValue,
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::utils::{column_to_number, number_to_column},
    formatter::format::parse_formatted_number,
    model::{Model, ParsedDefinedName},
    types::DataValidation,
    utils::ParsedReference,
};

/// Lists longer than this are cut: a drop-down is no place for more options.
const MAX_LIST_OPTIONS: usize = 1_000;

/// Why an entry was not accepted, with the texts the rule gives for it.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct DataValidationFailure {
    /// `stop` refuses the entry; `warning` and `information` only tell the
    /// person, who may keep it.
    pub error_style: String,
    pub error_title: Option<String>,
    pub error: Option<String>,
}

/// A rectangle of cells, both corners included.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) struct CellRect {
    pub(crate) row_start: i32,
    pub(crate) column_start: i32,
    pub(crate) row_end: i32,
    pub(crate) column_end: i32,
}

impl CellRect {
    fn contains(&self, row: i32, column: i32) -> bool {
        row >= self.row_start
            && row <= self.row_end
            && column >= self.column_start
            && column <= self.column_end
    }

    fn intersects(&self, other: &CellRect) -> bool {
        self.row_start <= other.row_end
            && other.row_start <= self.row_end
            && self.column_start <= other.column_end
            && other.column_start <= self.column_end
    }

    /// The parts of `self` outside `cut`: at most four rectangles.
    fn subtract(&self, cut: &CellRect) -> Vec<CellRect> {
        if !self.intersects(cut) {
            return vec![*self];
        }
        let mut parts = Vec::new();
        if self.row_start < cut.row_start {
            parts.push(CellRect {
                row_end: cut.row_start - 1,
                ..*self
            });
        }
        if self.row_end > cut.row_end {
            parts.push(CellRect {
                row_start: cut.row_end + 1,
                ..*self
            });
        }
        let row_start = self.row_start.max(cut.row_start);
        let row_end = self.row_end.min(cut.row_end);
        if self.column_start < cut.column_start {
            parts.push(CellRect {
                row_start,
                row_end,
                column_end: cut.column_start - 1,
                ..*self
            });
        }
        if self.column_end > cut.column_end {
            parts.push(CellRect {
                row_start,
                row_end,
                column_start: cut.column_end + 1,
                ..*self
            });
        }
        parts
    }

    fn to_sqref(self) -> String {
        let corner = |row: i32, column: i32| {
            format!("{}{}", number_to_column(column).unwrap_or_default(), row)
        };
        let start = corner(self.row_start, self.column_start);
        if self.row_start == self.row_end && self.column_start == self.column_end {
            start
        } else {
            format!("{start}:{}", corner(self.row_end, self.column_end))
        }
    }
}

/// Reads one part of an `sqref` (`B2`, `B2:D9`, `A:A`, `3:3`, `$`-signs allowed).
fn parse_sqref_part(part: &str) -> Option<CellRect> {
    fn corner(text: &str) -> Option<(Option<i32>, Option<i32>)> {
        let text = text.replace('$', "");
        let split = text
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(text.len());
        let (letters, digits) = text.split_at(split);
        let column = if letters.is_empty() {
            None
        } else {
            Some(column_to_number(&letters.to_uppercase()).ok()?)
        };
        let row = if digits.is_empty() {
            None
        } else {
            Some(digits.parse::<i32>().ok()?)
        };
        if column.is_none() && row.is_none() {
            return None;
        }
        Some((row, column))
    }
    let (first, second) = match part.split_once(':') {
        Some((first, second)) => (first, second),
        None => (part, part),
    };
    let (row_start, column_start) = corner(first)?;
    let (row_end, column_end) = corner(second)?;
    let rect = CellRect {
        row_start: row_start.unwrap_or(1),
        column_start: column_start.unwrap_or(1),
        row_end: row_end.unwrap_or(LAST_ROW),
        column_end: column_end.unwrap_or(LAST_COLUMN),
    };
    if rect.row_start < 1
        || rect.column_start < 1
        || rect.row_start > rect.row_end
        || rect.column_start > rect.column_end
    {
        return None;
    }
    Some(rect)
}

/// The rectangles of a space separated `sqref`; unreadable parts are skipped.
pub(crate) fn parse_sqref(sqref: &str) -> Vec<CellRect> {
    sqref
        .split_whitespace()
        .filter_map(parse_sqref_part)
        .collect()
}

pub(crate) fn to_sqref(rects: &[CellRect]) -> String {
    rects
        .iter()
        .map(|rect| rect.to_sqref())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The options of a literal list (`"a,b,c"` as stored in the file).
fn literal_options(formula: &str) -> Option<Vec<String>> {
    let inner = formula.strip_prefix('"')?.strip_suffix('"')?;
    Some(
        inner
            .replace("\"\"", "\"")
            .split(',')
            .map(|option| option.trim().to_string())
            .filter(|option| !option.is_empty())
            .collect(),
    )
}

/// Whether `value` lies where `operator` wants it relative to the bounds.
fn compare(value: f64, operator: &str, first: f64, second: Option<f64>) -> bool {
    match operator {
        "notBetween" => match second {
            Some(second) => value < first.min(second) || value > first.max(second),
            None => true,
        },
        "equal" => value == first,
        "notEqual" => value != first,
        "greaterThan" => value > first,
        "lessThan" => value < first,
        "greaterThanOrEqual" => value >= first,
        "lessThanOrEqual" => value <= first,
        // "between" is the default
        _ => match second {
            Some(second) => value >= first.min(second) && value <= first.max(second),
            None => true,
        },
    }
}

impl Model<'_> {
    /// Returns the data validation rule that applies to the cell, if any.
    /// When rules overlap (Excel does not write such files), the first wins.
    pub fn get_data_validation(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<DataValidation>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        Ok(worksheet
            .data_validations
            .iter()
            .find(|rule| {
                parse_sqref(&rule.sqref)
                    .iter()
                    .any(|rect| rect.contains(row, column))
            })
            .cloned())
    }

    /// The rules of `sheet` with the cells of `rect` taken out of them; a rule
    /// left without cells is dropped.
    pub(crate) fn data_validations_without(
        &self,
        sheet: u32,
        rect: &CellRect,
    ) -> Result<Vec<DataValidation>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let mut rules = Vec::new();
        for rule in &worksheet.data_validations {
            let rects = parse_sqref(&rule.sqref);
            if !rects.iter().any(|part| part.intersects(rect)) {
                rules.push(rule.clone());
                continue;
            }
            let remaining: Vec<CellRect> =
                rects.iter().flat_map(|part| part.subtract(rect)).collect();
            if !remaining.is_empty() {
                rules.push(DataValidation {
                    sqref: to_sqref(&remaining),
                    ..rule.clone()
                });
            }
        }
        Ok(rules)
    }

    /// The cells a reference (`$A$1:$A$9`, `Lists!B2:B5`) or a defined name
    /// stands for, seen from `sheet`.
    pub(crate) fn reference_rect(&self, sheet: u32, formula: &str) -> Option<(u32, CellRect)> {
        let formula = formula.trim().trim_start_matches('=');
        if let Ok(reference) =
            ParsedReference::parse_reference_formula(Some(sheet), formula, self.locale, |name| {
                self.get_sheet_index_by_name(name)
            })
        {
            return Some(match reference {
                ParsedReference::CellReference(cell) => (
                    cell.sheet,
                    CellRect {
                        row_start: cell.row,
                        column_start: cell.column,
                        row_end: cell.row,
                        column_end: cell.column,
                    },
                ),
                ParsedReference::Range(left, right) => (
                    left.sheet,
                    CellRect {
                        row_start: left.row.min(right.row),
                        column_start: left.column.min(right.column),
                        row_end: left.row.max(right.row),
                        column_end: left.column.max(right.column),
                    },
                ),
            });
        }
        let name = formula.to_lowercase();
        let defined = self
            .parsed_defined_names
            .get(&(Some(sheet), name.clone()))
            .or_else(|| self.parsed_defined_names.get(&(None, name)))?;
        match defined {
            ParsedDefinedName::CellReference(cell) => Some((
                cell.sheet,
                CellRect {
                    row_start: cell.row,
                    column_start: cell.column,
                    row_end: cell.row,
                    column_end: cell.column,
                },
            )),
            ParsedDefinedName::RangeReference(range) => Some((
                range.left.sheet,
                CellRect {
                    row_start: range.left.row.min(range.right.row),
                    column_start: range.left.column.min(range.right.column),
                    row_end: range.left.row.max(range.right.row),
                    column_end: range.left.column.max(range.right.column),
                },
            )),
            _ => None,
        }
    }

    /// Returns the options of the list rule that applies to the cell: the
    /// literal options, or the displayed values of the source cells (empty
    /// ones skipped). `None` when the cell has no list rule or its source
    /// cannot be read (a formula like `INDIRECT(...)`).
    pub fn get_data_validation_list(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<Vec<String>>, String> {
        let rule = match self.get_data_validation(sheet, row, column)? {
            Some(rule) if rule.validation_type == "list" => rule,
            _ => return Ok(None),
        };
        let formula = match &rule.formula1 {
            Some(formula) => formula,
            None => return Ok(None),
        };
        if let Some(options) = literal_options(formula) {
            return Ok(Some(options));
        }
        let (source_sheet, rect) = match self.reference_rect(sheet, formula) {
            Some(source) => source,
            None => return Ok(None),
        };
        // A whole column ends where the data ends.
        let dimension = self.workbook.worksheet(source_sheet)?.dimension();
        let row_end = rect.row_end.min(dimension.max_row);
        let column_end = rect.column_end.min(dimension.max_column);
        let mut options = Vec::new();
        for source_row in rect.row_start..=row_end {
            for source_column in rect.column_start..=column_end {
                let value =
                    self.get_formatted_cell_value(source_sheet, source_row, source_column)?;
                if !value.is_empty() {
                    options.push(value);
                    if options.len() == MAX_LIST_OPTIONS {
                        return Ok(Some(options));
                    }
                }
            }
        }
        Ok(Some(options))
    }

    /// A bound of a number or length rule: a number as written in the file
    /// or the number in a referenced cell.
    fn validation_bound(&self, sheet: u32, formula: &Option<String>) -> Option<f64> {
        let formula = formula.as_ref()?.trim().trim_start_matches('=');
        if let Ok(number) = formula.parse::<f64>() {
            return Some(number);
        }
        let (source_sheet, rect) = self.reference_rect(sheet, formula)?;
        match self
            .get_cell_value_by_index(source_sheet, rect.row_start, rect.column_start)
            .ok()?
        {
            CellValue::Number(number) => Some(number),
            _ => None,
        }
    }

    /// The entry as a number, read the way [`Model::set_user_input`] reads it.
    fn entry_number(&self, input: &str) -> Option<f64> {
        let mut currencies = vec!["$", "€"];
        let currency = &self.locale.currency.symbol;
        if !currencies.iter().any(|e| e == currency) {
            currencies.push(currency);
        }
        parse_formatted_number(input, &currencies, self.locale, self.date_system())
            .ok()
            .map(|(number, _)| number)
    }

    /// Checks what a person types into a cell against the rule of the cell.
    /// Returns `None` when the entry is accepted.
    ///
    /// Checked are list, whole number, decimal and text length rules. An
    /// empty entry, a formula, a rule without an error alert
    /// (`show_error_message`) and rules of other types are accepted, as are
    /// bounds that cannot be read. The check does not change the model:
    /// [`Model::set_user_input`] stores any entry, so a front end calls this
    /// first and refuses an entry with the `stop` style.
    pub fn check_data_validation(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        input: &str,
    ) -> Result<Option<DataValidationFailure>, String> {
        let rule = match self.get_data_validation(sheet, row, column)? {
            Some(rule) if rule.show_error_message => rule,
            _ => return Ok(None),
        };
        let entry = input.trim();
        if entry.is_empty() || entry.starts_with('=') {
            return Ok(None);
        }
        let operator = rule.operator.as_deref().unwrap_or("between");
        let accepted = match rule.validation_type.as_str() {
            "list" => match self.get_data_validation_list(sheet, row, column)? {
                Some(options) => {
                    let number = self.entry_number(entry);
                    options.iter().any(|option| {
                        option.to_lowercase() == entry.to_lowercase()
                            || (number.is_some() && self.entry_number(option) == number)
                    })
                }
                None => true,
            },
            "whole" | "decimal" => match self.entry_number(entry) {
                Some(number) => {
                    let whole_enough = rule.validation_type == "decimal" || number.fract() == 0.0;
                    whole_enough
                        && match self.validation_bound(sheet, &rule.formula1) {
                            Some(first) => compare(
                                number,
                                operator,
                                first,
                                self.validation_bound(sheet, &rule.formula2),
                            ),
                            None => true,
                        }
                }
                None => false,
            },
            "textLength" => match self.validation_bound(sheet, &rule.formula1) {
                Some(first) => compare(
                    entry.chars().count() as f64,
                    operator,
                    first,
                    self.validation_bound(sheet, &rule.formula2),
                ),
                None => true,
            },
            _ => true,
        };
        if accepted {
            return Ok(None);
        }
        Ok(Some(DataValidationFailure {
            error_style: rule.error_style.unwrap_or_else(|| "stop".to_string()),
            error_title: rule.error_title,
            error: rule.error,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(row_start: i32, column_start: i32, row_end: i32, column_end: i32) -> CellRect {
        CellRect {
            row_start,
            column_start,
            row_end,
            column_end,
        }
    }

    #[test]
    fn sqref_parts_are_read() {
        assert_eq!(parse_sqref("B2"), vec![rect(2, 2, 2, 2)]);
        assert_eq!(
            parse_sqref("$B$2:$D$9 F1"),
            vec![rect(2, 2, 9, 4), rect(1, 6, 1, 6)]
        );
        assert_eq!(parse_sqref("C:C"), vec![rect(1, 3, LAST_ROW, 3)]);
        assert_eq!(parse_sqref("3:4"), vec![rect(3, 1, 4, LAST_COLUMN)]);
        assert_eq!(parse_sqref("?? B9:B2"), vec![]);
    }

    #[test]
    fn subtracting_a_cell_leaves_the_rest() {
        let parts = rect(2, 2, 6, 4).subtract(&rect(4, 3, 4, 3));
        assert_eq!(to_sqref(&parts), "B2:D3 B5:D6 B4 D4");
        assert_eq!(rect(2, 2, 6, 4).subtract(&rect(1, 1, 9, 9)), vec![]);
        assert_eq!(
            rect(2, 2, 3, 3).subtract(&rect(5, 5, 6, 6)),
            vec![rect(2, 2, 3, 3)]
        );
    }

    #[test]
    fn literal_options_are_split_and_unquoted() {
        assert_eq!(
            literal_options("\"Ja, Nein,\"\"Vielleicht\"\"\""),
            Some(vec![
                "Ja".to_string(),
                "Nein".to_string(),
                "\"Vielleicht\"".to_string()
            ])
        );
        assert_eq!(literal_options("$A$1:$A$3"), None);
    }
}
