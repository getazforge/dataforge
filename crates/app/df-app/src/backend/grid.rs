//! The table grid's commands: open a table, page through it, filter, sort and count it,
//! all on the grid's own session.

use std::future::Future;
use std::sync::atomic::Ordering;

use df_core::grid::{Change, Value, Window};
use df_core::{CoreError, TableGrid};
use df_driver_api::Row;

use super::staging::{NewRow, new_rows};
use super::{Backend, BrowseCommand, Command, Core, query};

/// A window of the open table, with what the grid needs to edit it.
#[derive(Debug)]
pub struct Page {
    pub window: Window,
    /// Changes waiting to be submitted, in the whole table.
    pub pending: usize,
    /// The pending cells of the window, as (row in the window, column, new value).
    pub edits: Vec<(usize, usize, Value)>,
    /// The window's rows waiting to be deleted.
    pub deleted: Vec<usize>,
    /// The new rows waiting to be inserted, wherever the window is.
    pub inserted: Vec<NewRow>,
    /// Per column, the only values it accepts; `None` for any value of its type.
    pub allowed: Vec<Option<Vec<String>>>,
    /// The primary key's columns.
    pub key: Vec<String>,
}

/// The rows a grid shows: a table's, with the WHERE and ORDER BY it was read with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableRows {
    pub schema: String,
    pub table: String,
    pub filter: String,
    pub order: String,
}

/// A new value for one cell of the open table.
#[derive(Debug)]
pub struct CellEdit {
    /// 0-based position of the row in the table's current order.
    pub row: u64,
    pub column: String,
    pub value: Value,
    /// The row as the grid shows it, to refuse an edit of another one.
    pub shown: Row,
}

#[derive(Debug)]
pub enum Edited {
    /// Staged; the number of changes now pending.
    Staged(usize),
    /// The row at that position is no longer the one shown; here is what is there.
    Moved(Page),
}

/// What a submit that reached the server's transaction left behind.
#[derive(Debug)]
pub enum Submitted {
    Reloaded(Page),
    /// The changes are kept on the server, but the rows could not be read again.
    ReloadFailed(String),
    /// Only some changes were kept, where the server takes them one by one; the page has
    /// the rest pending.
    Partly(Page, String),
}

impl Backend {
    /// Opens a table on a new session, replacing the table open before.
    pub fn open_table(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Page, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::OpenTable(schema, table, reply))
    }

    /// Opens the table again with pages of `page_size` rows, which later tables get too.
    /// Changes waiting to be submitted go.
    pub fn resize_pages(
        &self,
        page_size: usize,
        rows: TableRows,
    ) -> impl Future<Output = Result<Page, String>> + use<> {
        self.browse(move |reply| BrowseCommand::ResizePages(page_size, rows, reply))
    }

    pub fn goto_row(&self, row: u64) -> impl Future<Output = Result<Page, String>> + use<> {
        self.browse(move |reply| BrowseCommand::GotoRow(row, reply))
    }

    /// Filters and sorts the open table with a WHERE and ORDER BY as typed, and answers
    /// with its first page.
    pub fn apply_filter(
        &self,
        filter: &str,
        order: &str,
    ) -> impl Future<Output = Result<Page, String>> + use<> {
        let (filter, order) = (filter.to_owned(), order.to_owned());
        self.browse(move |reply| BrowseCommand::ApplyFilter(filter, order, reply))
    }

    /// Stages a new value for a cell, without sending it to the server.
    pub fn edit_cell(
        &self,
        edit: CellEdit,
    ) -> impl Future<Output = Result<Edited, String>> + use<> {
        self.browse(move |reply| BrowseCommand::EditCell(edit, reply))
    }

    /// Sends every pending change, then reads the page from the 0-based `first_row`,
    /// the first one on screen.
    pub fn submit(
        &self,
        first_row: u64,
    ) -> impl Future<Output = Result<Submitted, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Submit(first_row, reply))
    }

    /// Drops every pending change.
    pub fn revert(&self) -> impl Future<Output = Result<(), String>> + use<> {
        self.browse(BrowseCommand::Revert)
    }

    /// The exact number of rows of the open table that match its filter.
    pub fn count_rows(&self) -> impl Future<Output = Result<u64, String>> + use<> {
        self.browse(BrowseCommand::CountRows)
    }

    /// Cancels the count that is running; its result reports the cancel.
    pub fn stop_count(&self) {
        self.send(Command::Browse(BrowseCommand::StopCount));
    }
}

impl Core {
    pub(super) async fn open_table(&self, schema: &str, table: &str) -> Result<Page, CoreError> {
        // Nobody waits for what the previous table still runs, and it holds the grid.
        self.stop_grid();
        let mut grid = self.grid.lock().await;
        // Close the previous table's session before opening the next one.
        *grid = None;
        let session = self.session().await?;
        let engine = self.config().engine;
        let page_size = self.page_size.load(Ordering::Relaxed);
        let opened = TableGrid::open(session, engine, schema, table, page_size).await?;
        Ok(page(grid.insert(opened)))
    }

    pub(super) async fn resize_pages(
        &self,
        page_size: usize,
        rows: &TableRows,
    ) -> Result<Page, CoreError> {
        self.page_size.store(page_size, Ordering::Relaxed);
        let page = self.open_table(&rows.schema, &rows.table).await?;
        if rows.filter.is_empty() && rows.order.is_empty() {
            return Ok(page);
        }
        self.apply_filter(&rows.filter, &rows.order).await
    }

    pub(super) async fn goto_row(&self, row: u64) -> Result<Page, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        grid.goto_row(row).await?;
        Ok(page(grid))
    }

    pub(super) async fn apply_filter(&self, filter: &str, order: &str) -> Result<Page, CoreError> {
        // A count of the previous filter is of no use, and it holds the grid.
        self.stop_grid();
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        let (shown_filter, shown_order) = (grid.filter().to_owned(), grid.order().to_owned());
        *query::lock(&self.grid_running) = Some(grid.canceller());
        let applied = grid.apply(filter, order).await;
        *query::lock(&self.grid_running) = None;
        if let Err(err) = applied {
            // The core keeps rejected clauses, and would page and count with them while
            // the app still shows the previous rows. It takes the previous ones back
            // even if reading with them fails too, and then the first error stands.
            let _ = grid.apply(&shown_filter, &shown_order).await;
            return Err(err);
        }
        Ok(page(grid))
    }

    pub(super) async fn count_rows(&self) -> Result<u64, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        // Set only while the count runs, so a stop never cancels a page read.
        *query::lock(&self.grid_running) = Some(grid.canceller());
        let count = grid.count().await;
        *query::lock(&self.grid_running) = None;
        count
    }

    pub(super) async fn edit_cell(&self, edit: CellEdit) -> Result<Edited, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        let Some(index) = locate(grid, edit.row, &edit.shown).await? else {
            return Ok(Edited::Moved(page(grid)));
        };
        grid.edit_cell(index, &edit.column, edit.value)?;
        Ok(Edited::Staged(grid.pending().len()))
    }

    pub(super) async fn submit(&self, first_row: u64) -> Result<Submitted, CoreError> {
        // A count is out of date after a submit, and it holds the grid.
        self.stop_grid();
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        // A submit reads its window again, which is then the one on screen.
        grid.goto_row(first_row + 1).await?;
        match grid.submit().await {
            Ok(()) => Ok(Submitted::Reloaded(page(grid))),
            // The core forgets the changes only once the server has kept them.
            Err(err) if grid.pending().is_empty() => Ok(Submitted::ReloadFailed(err.to_string())),
            Err(err @ CoreError::PartlySubmitted { .. }) => {
                Ok(Submitted::Partly(page(grid), err.to_string()))
            }
            Err(err) => Err(err),
        }
    }

    pub(super) async fn revert(&self) -> Result<(), CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        while grid.revert(0).is_some() {}
        Ok(())
    }

    /// Cancels the count or filter that is running, if any.
    pub(super) fn stop_grid(&self) {
        query::cancel(&self.grid_running);
    }
}

/// Brings the table's 0-based `row` into the core's window and returns its place
/// there, unless it no longer is the row `shown`. The core changes only rows of its
/// window, which paging may have left elsewhere. Documents read since may have added columns
/// to the end of every row.
pub(super) async fn locate(
    grid: &mut TableGrid,
    row: u64,
    shown: &Row,
) -> Result<Option<usize>, CoreError> {
    if index_in(grid.window(), row).is_none() {
        grid.goto_row(row + 1).await?;
    }
    let window = grid.window();
    Ok(index_in(window, row).filter(|&ix| window.rows[ix].starts_with(shown)))
}

/// Where the table's 0-based `row` is in `window`, if it is there.
fn index_in(window: &Window, row: u64) -> Option<usize> {
    let index = usize::try_from(row.checked_sub(window.first_row)?).ok()?;
    (index < window.rows.len()).then_some(index)
}

pub(super) fn page(grid: &TableGrid) -> Page {
    let window = grid.window().clone();
    let columns = 0..window.columns.len();
    let edits = (0..window.rows.len())
        .flat_map(|row| columns.clone().map(move |column| (row, column)))
        .filter_map(|(row, column)| {
            let value = grid.pending_value(row, column)?;
            Some((row, column, value.clone()))
        })
        .collect();
    let deleted = (0..window.rows.len())
        .filter(|&row| {
            let change = grid.pending_index(row).map(|index| &grid.pending()[index]);
            matches!(change, Some(Change::Delete { .. }))
        })
        .collect();
    let inserted = new_rows(grid).map(|(_, values)| values.clone()).collect();
    let allowed = window
        .columns
        .iter()
        .map(|column| grid.allowed_values(&column.name).map(<[String]>::to_vec))
        .collect();
    Page {
        pending: grid.pending().len(),
        window,
        edits,
        deleted,
        inserted,
        allowed,
        key: grid.key_columns().to_vec(),
    }
}

#[cfg(test)]
impl From<Window> for Page {
    /// A window with nothing pending and no column limited to some values.
    fn from(window: Window) -> Self {
        Self {
            pending: 0,
            edits: Vec::new(),
            deleted: Vec::new(),
            inserted: Vec::new(),
            allowed: vec![None; window.columns.len()],
            key: Vec::new(),
            window,
        }
    }
}

pub(super) fn no_table() -> CoreError {
    CoreError::UnexpectedResult("no table is open".into())
}
