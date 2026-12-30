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
        set: Vec<(String, Value)>,
        seen: Seen,
    },
    /// A new row; columns it does not name take their defaults.
    Insert {
        values: Vec<(String, Value)>,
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
    pub fn pending_value(&self, row: usize, column: usize) -> Option<&Value> {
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
    pub fn edit_cell(&mut self, row: usize, column: &str, value: Value) -> Result<(), CoreError> {
        self.check_value(column, value.as_deref())?;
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
    pub fn insert_row(&mut self, mut values: Vec<(String, Value)>) -> Result<(), CoreError> {
        if self.engine == Engine::MongoDb {
            // An empty cell of a new document is a field it does not have.
            values.retain(|(_, value)| value.is_some());
        }
        for (column, value) in &values {
            self.check_value(column, value.as_deref())?;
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
        value: Value,
    ) -> Result<(), CoreError> {
        self.check_value(column, value.as_deref())?;
        let Some(Change::Insert { values }) = self.pending.get_mut(index) else {
            return Ok(());
        };
        if self.engine == Engine::MongoDb && value.is_none() {
            // As in `insert_row`: the new document does not have the field.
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
fn set_cell(cells: &mut Vec<(String, Value)>, column: &str, value: Value) {
    match cells.iter_mut().find(|(c, _)| c == column) {
        Some(cell) => cell.1 = value,
        None => cells.push((column.to_owned(), value)),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{Column, ColumnInfo, Engine, Param, Row};

    use super::*;
    use crate::test_session::Scripted;
    use crate::{TxMode, TxState};

    fn row(id: &str) -> Row {
        vec![Some(id.to_owned()), Some("a".to_owned())]
    }

    /// `t (id key, label)` showing the rows 1 and 2.
    fn grid() -> TableGrid {
        let names = ["id", "label"];
        TableGrid {
            session: Box::new(Scripted::default()),
            engine: Engine::Postgres,
            table: "t".into(),
            key: vec!["id".into()],
            columns: names
                .map(|name| ColumnInfo {
                    name: name.into(),
                    type_name: "text".into(),
                    nullable: true,
                    enum_labels: Vec::new(),
                })
                .into(),
            foreign_keys: Vec::new(),
            locator: None,
            filter: String::new(),
            order: String::new(),
            page_size: 10,
            window: super::super::Window {
                columns: names
                    .map(|name| Column {
                        name: name.into(),
                        type_name: "text".into(),
                    })
                    .into(),
                rows: vec![row("1"), row("2")],
                first_row: 0,
                has_more: false,
            },
            shown_query: String::new(),
            locators: Vec::new(),
            pending: Vec::new(),
            failed: None,
            mode: TxMode::Auto,
            state: TxState::Idle,
        }
    }

    /// The grid on MySQL with `column` declared as `type_name`.
    fn mysql_grid(column: usize, type_name: &str) -> TableGrid {
        let mut grid = grid();
        grid.engine = Engine::MySql;
        grid.columns[column].type_name = type_name.into();
        grid
    }

    fn refused(result: Result<(), CoreError>, column: &str) -> bool {
        matches!(result, Err(CoreError::InvalidHex(name)) if name == column)
    }

    fn bytes(value: &[u8]) -> Option<Param> {
        Some(Param::Bytes(value.to_vec()))
    }

    #[test]
    fn mysql_sends_the_values_and_keys_of_byte_columns_as_bytes() {
        for type_name in [
            "binary(16)",
            "varbinary(8)",
            "tinyblob",
            "blob",
            "mediumblob",
            "longblob",
            "bit(8)",
        ] {
            let mut grid = mysql_grid(0, type_name);
            grid.columns[1].type_name = type_name.into();
            grid.window.rows[0][0] = Some("0x0A".into());
            grid.edit_cell(0, "label", Some("0x41".into())).unwrap();
            grid.insert_row(vec![("id".into(), None), ("label".into(), None)])
                .unwrap();
            let params: Vec<_> = grid.preview().into_iter().map(|dml| dml.params).collect();
            assert_eq!(
                params,
                [vec![bytes(&[0x41]), bytes(&[0x0A])], vec![None, None]],
                "{type_name}"
            );
        }
    }

    #[test]
    fn mysql_refuses_a_value_that_is_not_hex_for_a_byte_column() {
        let mut grid = mysql_grid(1, "varbinary(8)");
        for value in ["41", "0x4", "0xZZ"] {
            let value = Some(value.to_owned());
            let edit = grid.edit_cell(0, "label", value.clone());
            assert!(refused(edit, "label"), "{value:?}");
            let insert = grid.insert_row(vec![("label".into(), value)]);
            assert!(refused(insert, "label"));
        }
        assert_eq!(grid.pending(), []);
    }

    #[test]
    fn mysql_refuses_a_key_of_bytes_that_is_not_hex() {
        let mut grid = mysql_grid(0, "binary(16)");
        assert!(refused(grid.edit_cell(0, "label", Some("x".into())), "id"));
        assert!(refused(grid.delete_row(0), "id"));
        assert_eq!(grid.pending(), []);
    }

    #[test]
    fn everything_else_is_sent_as_text() {
        let mut sqlite = grid();
        sqlite.engine = Engine::Sqlite;
        sqlite.columns[0].type_name = "blob".into();
        sqlite.columns[1].type_name = "blob".into();
        for mut grid in [sqlite, mysql_grid(1, "text")] {
            grid.edit_cell(0, "label", Some("x".into())).unwrap();
            let text = |v: &str| Some(Param::Text(v.to_owned()));
            assert_eq!(grid.preview()[0].params, [text("x"), text("1")]);
        }
    }

    #[test]
    fn a_pending_value_follows_its_row_and_column() {
        let mut grid = grid();
        assert_eq!(grid.pending_value(1, 1), None);
        grid.edit_cell(1, "label", None).unwrap();
        assert_eq!(grid.pending_value(1, 1), Some(&None));
        assert_eq!(grid.pending_value(0, 1), None);
        assert_eq!(grid.pending_value(1, 0), None);

        grid.window.rows.swap(0, 1);
        assert_eq!(grid.pending_value(0, 1), Some(&None));

        grid.revert(0);
        assert_eq!(grid.pending_value(0, 1), None);
    }

    #[test]
    fn a_cell_outside_the_window_or_of_a_deleted_row_has_none() {
        let mut grid = grid();
        grid.delete_row(0).unwrap();
        assert_eq!(grid.pending_value(0, 1), None);
        assert_eq!(grid.pending_value(9, 1), None);
        assert_eq!(grid.pending_value(0, 9), None);
    }
}
