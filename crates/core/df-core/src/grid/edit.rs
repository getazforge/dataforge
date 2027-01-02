//! Pending changes of a table tab (GRD-006): edited cells, new rows and deleted rows
//! wait in the tab until they are submitted, and each one can be reverted alone.

use super::TableGrid;
use super::bytes;
use super::compared::comparable;
use super::dml::{self, Dml};
use super::documents;
use crate::CoreError;
use df_driver_api::Engine;

/// A cell value as typed; `None` is NULL.
pub type Value = Option<String>;

/// What a pending cell is to hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Staged {
    Value(Value),
    /// The column's default. A new row goes without the column instead.
    Default,
    /// SQL the server works the value out from, sent as it was typed.
    Expression(String),
}

impl From<Value> for Staged {
    fn from(value: Value) -> Self {
        Self::Value(value)
    }
}

impl Staged {
    /// The value, or NULL for one that only the server will know.
    pub fn value(&self) -> &Value {
        match self {
            Self::Value(value) => value,
            Self::Default | Self::Expression(_) => &None,
        }
    }

    /// What a statement says in place of a bound value.
    pub(super) fn sql(&self) -> Option<&str> {
        match self {
            Self::Value(_) => None,
            Self::Default => Some("default"),
            Self::Expression(sql) => Some(sql),
        }
    }

    /// Whether a row that `engine` holds can be given this. SQLite has no `default` in an
    /// `update`.
    pub fn applies_to(&self, engine: Engine) -> bool {
        match self {
            Self::Value(_) => true,
            Self::Default => !matches!(engine, Engine::Sqlite | Engine::MongoDb | Engine::Redis),
            Self::Expression(_) => !matches!(engine, Engine::MongoDb | Engine::Redis),
        }
    }
}

/// How a change finds its row on the server: the primary-key values, or the row
/// locator of a table without a key, as they were read with the row. MongoDB's are literals:
/// the text of an `_id` does not say its type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowId(pub Vec<(String, String)>);

/// The values a keyless row showed, which it must still hold for a change to reach it.
/// Empty for a row with a key, and for one with no value that compares.
pub type Seen = Vec<(String, Value)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// New values for some cells of an existing row.
    Update {
        row: RowId,
        set: Vec<(String, Staged)>,
        seen: Seen,
    },
    /// A new row; columns it does not name take their defaults.
    Insert {
        values: Vec<(String, Staged)>,
    },
    Delete {
        row: RowId,
        seen: Seen,
    },
}

impl TableGrid {
    /// Changes waiting to be submitted, in the order they will be sent.
    pub fn pending(&self) -> &[Change] {
        &self.pending
    }

    /// Where [`Self::pending`] holds the change whose statement the last submit failed at.
    /// Only until another change is staged or reverted.
    pub fn failed_change(&self) -> Option<usize> {
        self.failed
    }

    /// The value waiting to be submitted for the cell at the window's row `row` and
    /// column `column` (both 0-based), for the grid to mark it.
    pub fn pending_value(&self, row: usize, column: usize) -> Option<&Staged> {
        if self.pending.is_empty() {
            return None;
        }
        let name = &self.window.columns.get(column)?.name;
        let id = self.row_id(row).ok()?;
        self.pending.iter().find_map(|change| match change {
            Change::Update { row, set, .. } if *row == id => {
                set.iter().find(|(c, _)| c == name).map(|(_, value)| value)
            }
            _ => None,
        })
    }

    /// Where [`Self::pending`] holds the change to the window's row `row` (0-based): its
    /// edits or its deletion.
    pub fn pending_index(&self, row: usize) -> Option<usize> {
        if self.pending.is_empty() {
            return None;
        }
        let id = self.row_id(row).ok()?;
        self.pending.iter().position(|change| match change {
            Change::Update { row, .. } | Change::Delete { row, .. } => *row == id,
            Change::Insert { .. } => false,
        })
    }

    /// The statements a submit would send now, values apart from the text.
    pub fn preview(&self) -> Vec<Dml> {
        self.pending
            .iter()
            .map(|change| dml::statement(self.engine, &self.table, &self.columns, change))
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
    pub fn edit_cell(
        &mut self,
        row: usize,
        column: &str,
        value: impl Into<Staged>,
    ) -> Result<(), CoreError> {
        let value = value.into();
        self.check(column, &value)?;
        let id = self.row_id(row)?;
        let existing = self.pending.iter_mut().find_map(|change| match change {
            Change::Update { row, set, .. } if *row == id => Some(set),
            _ => None,
        });
        match existing {
            Some(set) => set_cell(set, column, value),
            // A later edit of the row keeps what it showed at the first one.
            None => self.pending.push(Change::Update {
                seen: self.seen(row),
                row: id,
                set: vec![(column.to_owned(), value)],
            }),
        }
        Ok(())
    }

    /// Adds a new row with `values`.
    pub fn insert_row<V: Into<Staged>>(
        &mut self,
        values: Vec<(String, V)>,
    ) -> Result<(), CoreError> {
        let values = values.into_iter().map(|(column, v)| (column, v.into()));
        let values: Vec<_> = values.filter(|(_, v)| !self.is_left_out(v)).collect();
        for (column, value) in &values {
            self.check(column, value)?;
        }
        self.pending.push(Change::Insert { values });
        Ok(())
    }

    /// Sets a value of the new row that [`Self::pending`] holds at `index`, where it is.
    /// Does nothing if that change is not a new row.
    pub fn set_insert_value(
        &mut self,
        index: usize,
        column: &str,
        value: impl Into<Staged>,
    ) -> Result<(), CoreError> {
        let value = value.into();
        let left_out = self.is_left_out(&value);
        if !left_out {
            self.check(column, &value)?;
        }
        let Some(Change::Insert { values }) = self.pending.get_mut(index) else {
            return Ok(());
        };
        if left_out {
            values.retain(|(c, _)| c != column);
        } else {
            set_cell(values, column, value);
        }
        self.failed = None;
        Ok(())
    }

    /// Marks the window's row `row` (0-based) for deletion; its pending edits go.
    pub fn delete_row(&mut self, row: usize) -> Result<(), CoreError> {
        let id = self.row_id(row)?;
        self.pending.retain(|change| match change {
            Change::Update { row, .. } | Change::Delete { row, .. } => *row != id,
            Change::Insert { .. } => true,
        });
        let seen = self.seen(row);
        self.pending.push(Change::Delete { row: id, seen });
        Ok(())
    }

    /// Takes the pending changes back to `before`, as [`Self::pending`] held them, for
    /// changes made together to be kept all or none.
    pub fn restore_pending(&mut self, before: Vec<Change>) {
        self.pending = before;
        self.failed = None;
    }

    /// Drops the pending change at `index` without touching the others.
    pub fn revert(&mut self, index: usize) -> Option<Change> {
        (index < self.pending.len()).then(|| {
            self.failed = None;
            self.pending.remove(index)
        })
    }

    /// Drops the pending edit of `column` in the window's row `row` (0-based), and the
    /// row's whole update when it has no other. The other changes keep their place.
    pub fn revert_cell(&mut self, row: usize, column: &str) {
        let Some(index) = self.pending_index(row) else {
            return;
        };
        let Change::Update { set, .. } = &mut self.pending[index] else {
            return;
        };
        let Some(cell) = set.iter().position(|(c, _)| c == column) else {
            return;
        };
        set.remove(cell);
        if set.is_empty() {
            self.pending.remove(index);
        }
        self.failed = None;
    }

    /// Whether a new row goes without a column set to `value`: it takes its default, and an
    /// empty cell of a new document is a field it does not have.
    fn is_left_out(&self, value: &Staged) -> bool {
        match value {
            Staged::Default => true,
            Staged::Value(None) => self.engine == Engine::MongoDb,
            Staged::Value(Some(_)) | Staged::Expression(_) => false,
        }
    }

    /// Refuses what the column cannot be set to. Only the server can tell of an expression.
    fn check(&self, column: &str, value: &Staged) -> Result<(), CoreError> {
        if let Some(sql) = value.sql().filter(|_| !value.applies_to(self.engine)) {
            return Err(CoreError::CannotSet(self.engine, sql.to_owned()));
        }
        self.check_value(column, value.value().as_deref())
    }

    /// Refuses a value the column cannot take, before anything is sent (GRD-005).
    fn check_value(&self, column: &str, value: Option<&str>) -> Result<(), CoreError> {
        if !self.columns.iter().any(|c| c.name == column) {
            return Err(CoreError::UnknownColumn(column.to_owned()));
        }
        if self.engine == Engine::MongoDb {
            documents::check(&self.columns, column, value)?;
        }
        // NULL is sent as NULL whatever the column holds.
        if let Some(value) = value {
            self.check_bytes(column, value)?;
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

    /// Refuses a value of a byte column that does not spell bytes.
    fn check_bytes(&self, column: &str, value: &str) -> Result<(), CoreError> {
        let holds_bytes = bytes::byte_type(self.engine, &self.columns, column).is_some();
        if holds_bytes && bytes::from_shown(value).is_none() {
            return Err(CoreError::InvalidHex(column.to_owned()));
        }
        Ok(())
    }

    /// The values the window's row `row` shows that find it again beside its locator.
    fn seen(&self, row: usize) -> Seen {
        let Some(cells) = self.window.rows.get(row).filter(|_| self.key.is_empty()) else {
            return Seen::new();
        };
        self.window
            .columns
            .iter()
            .zip(cells)
            .filter(|(shown, value)| {
                let column = self.columns.iter().find(|c| c.name == shown.name);
                column.is_some_and(|column| {
                    comparable(self.engine, column, &shown.type_name, value.as_deref())
                })
            })
            .map(|(shown, value)| (shown.name.clone(), value.clone()))
            .collect()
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
                    Some(value) if self.engine == Engine::MongoDb => {
                        let literal = documents::literal(&self.columns, key, &value)?;
                        Ok((key.clone(), literal.shell()))
                    }
                    Some(value) => {
                        self.check_bytes(key, &value)?;
                        Ok((key.clone(), value))
                    }
                    None => Err(CoreError::UnknownColumn(key.clone())),
                }
            })
            .collect::<Result<_, _>>()
            .map(RowId)
    }
}

/// Gives `column` its new value among `cells`, in its place if it already has one.
fn set_cell(cells: &mut Vec<(String, Staged)>, column: &str, value: Staged) {
    match cells.iter_mut().find(|(c, _)| c == column) {
        Some(cell) => cell.1 = value,
        None => cells.push((column.to_owned(), value)),
    }
}

#[cfg(test)]
mod tests;
