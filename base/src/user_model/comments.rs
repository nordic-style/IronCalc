use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::utils::{number_to_column, parse_reference_a1},
    types::{CellComment, Comment},
};

use super::{common::UserModel, history::Diff};

/// The row and column of the cell a note is on, or `None` when its
/// reference is not a single cell.
pub(crate) fn comment_cell(comment: &Comment) -> Option<(i32, i32)> {
    let reference = parse_reference_a1(&comment.cell_ref)?;
    Some((reference.row, reference.column))
}

/// The A1 reference of a cell, as notes keep it.
pub(crate) fn comment_reference(row: i32, column: i32) -> Option<String> {
    Some(format!("{}{row}", number_to_column(column)?))
}

impl UserModel<'_> {
    /// Returns the notes of `sheet` in the order the sheet keeps them.
    pub fn get_comments(&self, sheet: u32) -> Result<Vec<CellComment>, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .comments
            .iter()
            .filter_map(|comment| {
                let (row, column) = comment_cell(comment)?;
                Some(CellComment {
                    row,
                    column,
                    text: comment.text.clone(),
                    author_name: comment.author_name.clone(),
                    author_id: comment.author_id.clone(),
                })
            })
            .collect())
    }

    /// Returns the note on the cell, if it has one.
    pub fn get_comment(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<CellComment>, String> {
        Ok(self
            .get_comments(sheet)?
            .into_iter()
            .find(|comment| comment.row == row && comment.column == column))
    }

    /// Puts a note with `text` by the named author on the cell, replacing the
    /// note it has; an empty text removes the note. One entry in the undo/redo
    /// history.
    pub fn set_comment(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        text: &str,
        author_name: &str,
        author_id: Option<String>,
    ) -> Result<(), String> {
        if !(1..=LAST_ROW).contains(&row) || !(1..=LAST_COLUMN).contains(&column) {
            return Err("Invalid cell".to_string());
        }
        let cell_ref = comment_reference(row, column).ok_or("Invalid cell")?;
        let mut comments = self.model.workbook.worksheet(sheet)?.comments.clone();
        let index = comments
            .iter()
            .position(|comment| comment_cell(comment) == Some((row, column)));
        match (index, text.is_empty()) {
            (Some(index), true) => {
                comments.remove(index);
            }
            (index, false) => {
                let comment = Comment {
                    text: text.to_string(),
                    author_name: author_name.to_string(),
                    author_id,
                    cell_ref,
                };
                match index {
                    Some(index) => comments[index] = comment,
                    None => comments.push(comment),
                }
            }
            (None, true) => return Ok(()),
        }
        self.set_comments(sheet, comments)
    }

    /// Removes the note on the cell, if it has one. One entry in the
    /// undo/redo history.
    pub fn delete_comment(&mut self, sheet: u32, row: i32, column: i32) -> Result<(), String> {
        self.set_comment(sheet, row, column, "", "", None)
    }

    fn set_comments(&mut self, sheet: u32, new_value: Vec<Comment>) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        if worksheet.comments == new_value {
            return Ok(());
        }
        let old_value = std::mem::replace(&mut worksheet.comments, new_value.clone());
        self.push_diff_list(vec![Diff::SetComments {
            sheet,
            old_value,
            new_value,
        }]);
        Ok(())
    }

    /// Returns a snapshot diff of the notes of the sheet when the current list
    /// differs from `old_comments`, and nothing otherwise; see
    /// `merged_cells_snapshot_diffs`, it goes before the structural diff.
    pub(super) fn comments_snapshot_diffs(
        &self,
        sheet: u32,
        old_comments: Vec<Comment>,
    ) -> Result<Vec<Diff>, String> {
        if self.model.workbook.worksheet(sheet)?.comments != old_comments {
            Ok(vec![Diff::SetComments {
                sheet,
                old_value: old_comments.clone(),
                new_value: old_comments,
            }])
        } else {
            Ok(vec![])
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{test::util::new_empty_model, types::CellComment, UserModel};

    fn note(row: i32, column: i32, text: &str) -> CellComment {
        CellComment {
            row,
            column,
            text: text.to_string(),
            author_name: "Anna".to_string(),
            author_id: Some("u-anna".to_string()),
        }
    }

    #[test]
    fn set_change_and_delete_with_undo() {
        let mut model = UserModel::from_model(new_empty_model());
        model
            .set_comment(0, 3, 2, "Prüfen", "Anna", Some("u-anna".to_string()))
            .unwrap();
        assert_eq!(model.get_comments(0).unwrap(), vec![note(3, 2, "Prüfen")]);
        model
            .set_comment(0, 3, 2, "Geprüft", "Anna", Some("u-anna".to_string()))
            .unwrap();
        assert_eq!(
            model.get_comment(0, 3, 2).unwrap(),
            Some(note(3, 2, "Geprüft"))
        );
        model.delete_comment(0, 3, 2).unwrap();
        assert_eq!(model.get_comments(0).unwrap(), vec![]);
        model.undo().unwrap();
        assert_eq!(
            model.get_comment(0, 3, 2).unwrap(),
            Some(note(3, 2, "Geprüft"))
        );
        model.undo().unwrap();
        assert_eq!(
            model.get_comment(0, 3, 2).unwrap(),
            Some(note(3, 2, "Prüfen"))
        );
        model.redo().unwrap();
        assert_eq!(
            model.get_comment(0, 3, 2).unwrap(),
            Some(note(3, 2, "Geprüft"))
        );
        assert!(model.set_comment(0, 0, 1, "x", "", None).is_err());
    }

    #[test]
    fn notes_follow_their_cells() {
        let mut model = UserModel::from_model(new_empty_model());
        model
            .set_comment(0, 3, 2, "B3", "Anna", Some("u-anna".to_string()))
            .unwrap();
        model
            .set_comment(0, 8, 4, "D8", "Anna", Some("u-anna".to_string()))
            .unwrap();
        model.insert_rows(0, 2, 2).unwrap();
        model.insert_columns(0, 1, 1).unwrap();
        assert_eq!(
            model.get_comments(0).unwrap(),
            vec![note(5, 3, "B3"), note(10, 5, "D8")]
        );
        // Deleting the row of a note removes it; undo brings it back.
        model.delete_rows(0, 5, 1).unwrap();
        assert_eq!(model.get_comments(0).unwrap(), vec![note(9, 5, "D8")]);
        model.undo().unwrap();
        assert_eq!(
            model.get_comments(0).unwrap(),
            vec![note(5, 3, "B3"), note(10, 5, "D8")]
        );
        model.undo().unwrap();
        model.undo().unwrap();
        assert_eq!(
            model.get_comments(0).unwrap(),
            vec![note(3, 2, "B3"), note(8, 4, "D8")]
        );
        model.move_rows_action(0, 8, 1, 1).unwrap();
        assert_eq!(
            model.get_comments(0).unwrap(),
            vec![note(3, 2, "B3"), note(9, 4, "D8")]
        );
    }

    #[test]
    fn notes_reach_other_models() {
        let mut anna = UserModel::from_model(new_empty_model());
        let mut ben = UserModel::from_model(new_empty_model());
        anna.set_comment(0, 1, 1, "Hallo", "Anna", None).unwrap();
        anna.insert_rows(0, 1, 1).unwrap();
        ben.apply_external_diffs(&anna.flush_send_queue()).unwrap();
        assert_eq!(ben.get_comments(0).unwrap(), anna.get_comments(0).unwrap());
        assert_eq!(ben.get_comment(0, 2, 1).unwrap().unwrap().text, "Hallo");
    }
}
