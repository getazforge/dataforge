//! Row changes of the open table: new rows, deletions, reverting one change, and the
//! statements a submit would send. All of them wait in the core's tab.

use std::future::Future;

use df_core::grid::{Change, Dml, Value};
use df_core::{CoreError, TableGrid};
use df_driver_api::Row;

use super::grid::{Page, locate, no_table, page};
use super::{Backend, BrowseCommand, Core};

/// The values typed into a new row, by column; the others take their defaults.
pub type NewRow = Vec<(String, Value)>;

/// Which row a row of the grid is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// One the server holds, by its position in the table's current order.
    Held(usize),
    /// One waiting to be inserted, numbered in the order they were added.
    New(usize),
}

/// A row of the open table as the grid shows it.
#[derive(Clone, Debug)]
pub struct RowAt {
    /// 0-based position of the row in the table's current order.
    pub row: u64,
    /// Its values on the server, to refuse a change of another row.
    pub shown: Row,
}

/// A change to what waits to be submitted. New rows are numbered from 0 in the order
/// they were added.
#[derive(Debug)]
pub enum Staging {
    AddRow,
    /// A new row with the values of another, but for its primary key.
    Clone(Original),
    SetNew {
        row: usize,
        column: String,
        value: Value,
    },
    DropNew(usize),
    Delete(RowAt),
    /// Drops the row's pending change, or only that of one of its cells.
    Revert {
        at: RowAt,
        column: Option<String>,
    },
}

/// The row a clone copies.
#[derive(Debug)]
pub enum Original {
    Held(RowAt),
    New(usize),
}

#[derive(Debug)]
pub enum Changed {
    Done(Page),
    /// The row at that position is no longer the one shown; here is what is there.
    Moved(Page),
}

impl Backend {
    /// Changes what is pending, without sending anything to the server.
    pub fn stage(&self, staging: Staging) -> impl Future<Output = Result<Changed, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Stage(staging, reply))
    }

    /// The statements a submit would send now.
    pub fn preview(&self) -> impl Future<Output = Result<Vec<Dml>, String>> + use<> {
        self.browse(BrowseCommand::Preview)
    }
}

impl Core {
    pub(super) async fn stage(&self, staging: Staging) -> Result<Changed, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        match staging {
            Staging::AddRow => grid.insert_row(Vec::new())?,
            Staging::Clone(Original::Held(at)) => match locate(grid, at.row, &at.shown).await? {
                Some(index) => insert_copy(grid, held_values(grid, index))?,
                None => return Ok(Changed::Moved(page(grid))),
            },
            Staging::Clone(Original::New(row)) => {
                let original = new_rows(grid).nth(row).map(|(_, values)| values.clone());
                if let Some(values) = original {
                    insert_copy(grid, values)?;
                }
            }
            Staging::SetNew { row, column, value } => set_new(grid, row, column, value)?,
            Staging::DropNew(row) => {
                let dropped = new_rows(grid).nth(row).map(|(index, _)| index);
                if let Some(index) = dropped {
                    grid.revert(index);
                }
            }
            Staging::Delete(at) => match locate(grid, at.row, &at.shown).await? {
                Some(index) => grid.delete_row(index)?,
                None => return Ok(Changed::Moved(page(grid))),
            },
            Staging::Revert { at, column } => match locate(grid, at.row, &at.shown).await? {
                Some(index) => revert_row(grid, index, column.as_deref())?,
                None => return Ok(Changed::Moved(page(grid))),
            },
        }
        Ok(Changed::Done(page(grid)))
    }

    pub(super) async fn preview(&self) -> Result<Vec<Dml>, CoreError> {
        let grid = self.grid.lock().await;
        Ok(grid.as_ref().ok_or_else(no_table)?.preview())
    }
}

/// The new rows, each with its place among the pending changes.
pub(super) fn new_rows(grid: &TableGrid) -> impl Iterator<Item = (usize, &NewRow)> {
    let pending = grid.pending().iter().enumerate();
    pending.filter_map(|(index, change)| match change {
        Change::Insert { values } => Some((index, values)),
        _ => None,
    })
}

/// What the window's row `row` shows, pending edits included.
fn held_values(grid: &TableGrid, row: usize) -> NewRow {
    let window = grid.window();
    let cells = window.columns.iter().zip(&window.rows[row]).enumerate();
    cells
        .map(|(column, (named, held))| {
            let value = grid.pending_value(row, column).unwrap_or(held);
            (named.name.clone(), value.clone())
        })
        .collect()
}

/// Adds a row with `values`, leaving the primary key to the server's defaults.
fn insert_copy(grid: &mut TableGrid, mut values: NewRow) -> Result<(), CoreError> {
    values.retain(|(column, _)| !grid.key_columns().contains(column));
    grid.insert_row(values)
}

/// Sets a value of a new row. The core cannot change an insert in place, so the row and
/// those added after it are inserted again, in their order, before the old ones go.
fn set_new(
    grid: &mut TableGrid,
    row: usize,
    column: String,
    value: Value,
) -> Result<(), CoreError> {
    let (old, mut rows): (Vec<usize>, Vec<NewRow>) = new_rows(grid)
        .skip(row)
        .map(|(index, values)| (index, values.clone()))
        .unzip();
    let Some(first) = rows.first_mut() else {
        return Ok(());
    };
    match first.iter_mut().find(|(name, _)| *name == column) {
        Some(cell) => cell.1 = value,
        None => first.push((column, value)),
    }
    // Only the first can be refused, and then nothing has changed yet.
    for values in rows {
        grid.insert_row(values)?;
    }
    for index in old.into_iter().rev() {
        grid.revert(index);
    }
    Ok(())
}

/// Drops the change to the window's row `row`, or only its edit of `column`.
fn revert_row(grid: &mut TableGrid, row: usize, column: Option<&str>) -> Result<(), CoreError> {
    let Some(index) = grid.pending_index(row) else {
        return Ok(());
    };
    let Some(column) = column else {
        grid.revert(index);
        return Ok(());
    };
    let edits_column = matches!(
        &grid.pending()[index],
        Change::Update { set, .. } if set.iter().any(|(name, _)| name == column)
    );
    if !edits_column {
        return Ok(());
    }
    if let Some(Change::Update { set, .. }) = grid.revert(index) {
        for (name, value) in set.into_iter().filter(|(name, _)| name != column) {
            grid.edit_cell(row, &name, value)?;
        }
    }
    Ok(())
}
