//! Pending changes of a table tab (GRD-006): edited cells, new rows and deleted rows
//! wait in the tab until they are submitted, and each one can be reverted alone.

use super::TableGrid;
use super::dml::{self, Dml};
use crate::CoreError;

/// A cell value as typed; `None` is NULL.
pub type Value = Option<String>;

/// How a change finds its row on the server: the primary-key values, or the row
/// locator of a table without a key, as they were read with the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowId(pub Vec<(String, String)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// New values for some cells of an existing row.
    Update {
        row: RowId,
        set: Vec<(String, Value)>,
    },
    /// A new row; columns it does not name take their defaults.
    Insert {
        values: Vec<(String, Value)>,
    },
    Delete {
        row: RowId,
    },
}

impl TableGrid {
    /// Changes waiting to be submitted, in the order they will be sent.
    pub fn pending(&self) -> &[Change] {
        &self.pending
    }

    /// The statements a submit would send now, values apart from the text.
    pub fn preview(&self) -> Vec<Dml> {
        self.pending
            .iter()
            .map(|change| dml::statement(self.engine, &self.table, change))
            .collect()
    }

    /// The only values `column` accepts (an enum's labels), for the cell editor to
    /// list; `None` when any value of its type is allowed.
    pub fn allowed_values(&self, column: &str) -> Option<&[String]> {
        let info = self.columns.iter().find(|c| c.name == column)?;
        (!info.enum_labels.is_empty()).then_some(info.enum_labels.as_slice())
    }

    /// Sets a cell of the window's row `row` (0-based). Edits of the same row are
    /// submitted as one statement.
    pub fn edit_cell(&mut self, row: usize, column: &str, value: Value) -> Result<(), CoreError> {
        self.check_value(column, value.as_deref())?;
        let id = self.row_id(row)?;
        let edit = (column.to_owned(), value);
        let existing = self.pending.iter_mut().find_map(|change| match change {
            Change::Update { row, set } if *row == id => Some(set),
            _ => None,
        });
        match existing {
            Some(set) => match set.iter_mut().find(|(c, _)| *c == edit.0) {
                Some(cell) => *cell = edit,
                None => set.push(edit),
            },
            None => self.pending.push(Change::Update {
                row: id,
                set: vec![edit],
            }),
        }
        Ok(())
    }

    /// Adds a new row with `values`.
    pub fn insert_row(&mut self, values: Vec<(String, Value)>) -> Result<(), CoreError> {
        for (column, value) in &values {
            self.check_value(column, value.as_deref())?;
        }
        self.pending.push(Change::Insert { values });
        Ok(())
    }

    /// Marks the window's row `row` (0-based) for deletion; its pending edits go.
    pub fn delete_row(&mut self, row: usize) -> Result<(), CoreError> {
        let id = self.row_id(row)?;
        self.pending.retain(|change| match change {
            Change::Update { row, .. } | Change::Delete { row } => *row != id,
            Change::Insert { .. } => true,
        });
        self.pending.push(Change::Delete { row: id });
        Ok(())
    }

    /// Drops the pending change at `index` without touching the others.
    pub fn revert(&mut self, index: usize) -> Option<Change> {
        (index < self.pending.len()).then(|| self.pending.remove(index))
    }

    /// Refuses a value the column cannot take, before anything is sent (GRD-005).
    fn check_value(&self, column: &str, value: Option<&str>) -> Result<(), CoreError> {
        if !self.columns.iter().any(|c| c.name == column) {
            return Err(CoreError::UnknownColumn(column.to_owned()));
        }
        match (self.allowed_values(column), value) {
            (Some(labels), Some(value)) if !labels.iter().any(|l| l == value) => {
                Err(CoreError::NotAnEnumLabel {
                    column: column.to_owned(),
                    value: value.to_owned(),
                    labels: labels.join(", "),
                })
            }
            _ => Ok(()),
        }
    }

    /// The primary-key values of the window's row `row`, or its row locator.
    fn row_id(&self, row: usize) -> Result<RowId, CoreError> {
        let cells = self
            .window
            .rows
            .get(row)
            .ok_or(CoreError::RowOutOfRange(row as u64 + 1))?;
        if self.key.is_empty() {
            let locator = self.locator.as_ref().zip(self.locators.get(row));
            let (name, value) =
                locator.ok_or_else(|| CoreError::NotEditable(self.table.clone()))?;
            return Ok(RowId(vec![(name.clone(), value.clone())]));
        }
        self.key
            .iter()
            .map(|key| {
                let index = self.window.columns.iter().position(|c| c.name == *key);
                // A primary-key column is never NULL.
                match index.and_then(|i| cells.get(i).cloned().flatten()) {
                    Some(value) => Ok((key.clone(), value)),
                    None => Err(CoreError::UnknownColumn(key.clone())),
                }
            })
            .collect::<Result<_, _>>()
            .map(RowId)
    }
}
