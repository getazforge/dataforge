//! A block of values pasted over cells of the open table: all of it becomes pending, or
//! nothing does.

use std::future::Future;

use df_core::grid::Staged;
use df_core::{CoreError, TableGrid};

use super::grid::{Page, locate, no_table, page};
use super::staging::{RowAt, new_row_index};
use super::{Backend, BrowseCommand, Core};

/// The pasted values of one row.
#[derive(Debug)]
pub struct PasteRow {
    pub at: PasteAt,
    /// The row as the grid numbers it, for a refusal to name it.
    pub number: usize,
    /// By column name.
    pub cells: Vec<(String, Staged)>,
}

#[derive(Debug)]
pub enum PasteAt {
    Held(RowAt),
    New(usize),
}

#[derive(Debug)]
pub enum Pasted {
    /// Every value is pending; the page is the one the core now holds.
    Staged(Box<Page>),
    /// A row is no longer the one shown, and nothing was pasted.
    Moved(Box<Page>),
    /// A value was refused, and nothing was pasted.
    Refused {
        row: usize,
        column: String,
        message: String,
    },
}

impl Backend {
    pub fn paste(
        &self,
        rows: Vec<PasteRow>,
    ) -> impl Future<Output = Result<Pasted, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Paste(rows, reply))
    }
}

impl Core {
    pub(super) async fn paste(&self, rows: Vec<PasteRow>) -> Result<Pasted, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        // Every row is read before anything is staged: a page of documents may rewrite
        // the pending values, which must not happen to the ones restored below.
        for row in &rows {
            if let PasteAt::Held(at) = &row.at
                && locate(grid, at.row, &at.shown).await?.is_none()
            {
                return Ok(Pasted::Moved(Box::new(page(grid))));
            }
        }
        let before = grid.pending().to_vec();
        match stage(grid, &rows).await {
            Ok(None) => Ok(Pasted::Staged(Box::new(page(grid)))),
            Ok(Some(refused)) => {
                grid.restore_pending(before);
                Ok(refused)
            }
            Err(err) => {
                grid.restore_pending(before);
                Err(err)
            }
        }
    }
}

/// Stages the rows one value at a time; what stopped it, if anything did.
async fn stage(grid: &mut TableGrid, rows: &[PasteRow]) -> Result<Option<Pasted>, CoreError> {
    for row in rows {
        let index = match &row.at {
            PasteAt::Held(at) => match locate(grid, at.row, &at.shown).await? {
                Some(index) => index,
                None => return Ok(Some(Pasted::Moved(Box::new(page(grid))))),
            },
            PasteAt::New(new) => match new_row_index(grid, *new) {
                Some(index) => index,
                None => continue,
            },
        };
        for (column, value) in &row.cells {
            let staged = match row.at {
                PasteAt::Held(_) => grid.edit_cell(index, column, value.clone()),
                PasteAt::New(_) => grid.set_insert_value(index, column, value.clone()),
            };
            if let Err(err) = staged {
                return Ok(Some(Pasted::Refused {
                    row: row.number,
                    column: column.clone(),
                    message: err.to_string(),
                }));
            }
        }
    }
    Ok(None)
}
