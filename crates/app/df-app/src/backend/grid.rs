//! The table grid's commands: open a table, page through it, filter, sort and count it,
//! all on the grid's own session.

use std::future::Future;

use df_core::grid::Window;
use df_core::{CoreError, TableGrid};

use super::{Backend, BrowseCommand, Command, Core, PAGE_SIZE, query};

impl Backend {
    /// Opens a table on a new session, replacing the table open before.
    pub fn open_table(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Window, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::OpenTable(schema, table, reply))
    }

    pub fn goto_row(&self, row: u64) -> impl Future<Output = Result<Window, String>> + use<> {
        self.browse(move |reply| BrowseCommand::GotoRow(row, reply))
    }

    /// Filters and sorts the open table with a WHERE and ORDER BY as typed, and answers
    /// with its first page.
    pub fn apply_filter(
        &self,
        filter: &str,
        order: &str,
    ) -> impl Future<Output = Result<Window, String>> + use<> {
        let (filter, order) = (filter.to_owned(), order.to_owned());
        self.browse(move |reply| BrowseCommand::ApplyFilter(filter, order, reply))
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
    pub(super) async fn open_table(&self, schema: &str, table: &str) -> Result<Window, CoreError> {
        // Nobody waits for what the previous table still runs, and it holds the grid.
        self.stop_grid();
        let mut grid = self.grid.lock().await;
        // Close the previous table's session before opening the next one.
        *grid = None;
        let session = self.session().await?;
        let engine = self.profile.config.engine;
        let opened = TableGrid::open(session, engine, schema, table, PAGE_SIZE).await?;
        Ok(grid.insert(opened).window().clone())
    }

    pub(super) async fn goto_row(&self, row: u64) -> Result<Window, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid.as_mut().ok_or_else(no_table)?;
        grid.goto_row(row).await?;
        Ok(grid.window().clone())
    }

    pub(super) async fn apply_filter(
        &self,
        filter: &str,
        order: &str,
    ) -> Result<Window, CoreError> {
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
        Ok(grid.window().clone())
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

    /// Cancels the count or filter that is running, if any.
    pub(super) fn stop_grid(&self) {
        query::cancel(&self.grid_running);
    }
}

fn no_table() -> CoreError {
    CoreError::UnexpectedResult("no table is open".into())
}
