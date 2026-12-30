//! A table tab: a bounded window of rows over a table of any size (P-04). The window
//! never holds more than one page, the total is counted only on request, and the
//! user's filter and sort run on the server. Edits wait in the tab until submitted.

mod aggregate;
pub(crate) mod bytes;
mod compared;
mod dml;
pub mod documents;
mod edit;
pub mod find;
pub mod full_text;
pub(crate) mod quoting;
mod related;
mod sql;
mod submit;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::export::{self, ExportOptions};
use crate::{CoreError, Format, TxMode, TxState};
pub use aggregate::{Aggregate, aggregate};
use df_driver_api::{
    Canceller, Column, ColumnInfo, Engine, ExecOutcome, ForeignKey, Row, RowSet, Session,
};
pub use dml::Dml;
pub use edit::{Change, RowId, Value};
use quoting::qualified;
use sql::TableQuery;

/// The rows currently held by a table tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// 0-based position of the first row in the table's current order.
    pub first_row: u64,
    /// Rows exist after the window.
    pub has_more: bool,
}

#[derive(Debug)]
pub struct TableGrid {
    session: Box<dyn Session>,
    /// Decides how the tab's statements write names and placeholders.
    engine: Engine,
    /// Already quoted.
    table: String,
    /// Primary-key column names.
    key: Vec<String>,
    columns: Vec<ColumnInfo>,
    foreign_keys: Vec<ForeignKey>,
    /// Read with each row when the table has no primary key, to edit it by.
    locator: Option<String>,
    filter: String,
    order: String,
    page_size: usize,
    window: Window,
    /// The statement that read the window.
    shown_query: String,
    /// The locator of each window row, when there is a locator.
    locators: Vec<String>,
    pending: Vec<Change>,
    /// The pending change the last submit stopped at.
    failed: Option<usize>,
    mode: TxMode,
    state: TxState,
}

/// A page as read: the window, the statement that read it and the locator of each row.
struct Page {
    window: Window,
    query: String,
    locators: Vec<String>,
}

impl TableGrid {
    /// Opens `schema.table` on its own session, connected to an `engine` server, and
    /// shows the first page.
    pub async fn open(
        session: Box<dyn Session>,
        engine: Engine,
        schema: &str,
        table: &str,
        page_size: usize,
    ) -> Result<Self, CoreError> {
        Self::open_filtered(session, engine, schema, table, page_size, String::new()).await
    }

    /// Like [`Self::open`], with a WHERE already applied to the first page.
    async fn open_filtered(
        mut session: Box<dyn Session>,
        engine: Engine,
        schema: &str,
        table: &str,
        page_size: usize,
        filter: String,
    ) -> Result<Self, CoreError> {
        let details = session.describe_table(schema, table).await?;
        if details.columns.is_empty() {
            return Err(CoreError::TableNotFound(format!("{schema}.{table}")));
        }
        let key = details
            .primary_key()
            .map(|k| k.columns.clone())
            .unwrap_or_default();
        let locator = details.row_locator.filter(|_| key.is_empty());
        let mut grid = Self {
            session,
            engine,
            table: qualified(engine, schema, table),
            key,
            columns: details.columns,
            foreign_keys: details.foreign_keys,
            locator,
            filter,
            order: String::new(),
            page_size: page_size.max(1),
            window: Window::default(),
            shown_query: String::new(),
            locators: Vec::new(),
            pending: Vec::new(),
            failed: None,
            mode: TxMode::Auto,
            state: TxState::Idle,
        };
        let first = grid.fetch_page(0).await?;
        grid.show(first);
        Ok(grid)
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    /// The primary-key columns; none for a table without a key.
    pub fn key_columns(&self) -> &[String] {
        &self.key
    }

    /// The WHERE the window was read with, as typed.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn order(&self) -> &str {
        &self.order
    }

    /// The statement that produced the window, with its LIMIT and OFFSET. A rejected
    /// filter or sort does not change it. A last page read along the primary key is
    /// read newest first, so its rows come back in the reverse of the window's.
    pub fn shown_query(&self) -> &str {
        &self.shown_query
    }

    /// The row counter, such as `1-500 of 501+` while the total is unknown.
    pub fn row_counter(&self) -> String {
        let window = &self.window;
        let last = window.first_row + window.rows.len() as u64;
        let first = if window.rows.is_empty() {
            last
        } else {
            window.first_row + 1
        };
        if window.has_more {
            format!("{first}-{last} of {}+", last + 1)
        } else {
            format!("{first}-{last} of {last}")
        }
    }

    /// Applies a WHERE and ORDER BY and goes back to the first page. On failure the
    /// grid keeps its previous clauses and rows.
    pub async fn apply(&mut self, filter: &str, order: &str) -> Result<(), CoreError> {
        let query = TableQuery {
            filter,
            order,
            ..self.query()
        };
        let sql = query.page(0, self.page_size + 1);
        // The clauses are stored only once the server has accepted them.
        let page = self.read_page(sql, 0).await;
        let page = self.reload_if_rolled_back(page).await?;
        self.filter = filter.to_owned();
        self.order = order.to_owned();
        self.show(page);
        Ok(())
    }

    /// Moves the window so that it shows `row` (1-based). Near the end it shows a full
    /// last page. Nothing between the old and the new position is read.
    pub async fn goto_row(&mut self, row: u64) -> Result<(), CoreError> {
        let page = self.page_showing(row).await;
        let page = self.reload_if_rolled_back(page).await?;
        self.show(page);
        Ok(())
    }

    async fn page_showing(&mut self, row: u64) -> Result<Page, CoreError> {
        let offset = row.saturating_sub(1);
        let page = self.fetch_page(offset).await?;
        let read = page.window.rows.len();
        if read == 0 && offset > 0 {
            return Err(CoreError::RowOutOfRange(row));
        }
        if read == self.page_size || offset == 0 {
            Ok(page)
        } else {
            self.fetch_last_page(offset + read as u64).await
        }
    }

    /// The exact number of rows matching the filter; cancel it with [`Self::canceller`].
    pub async fn count(&mut self) -> Result<u64, CoreError> {
        let sql = self.query().count();
        let rows = self.select(&sql, 1).await;
        let rows = self.reload_if_rolled_back(rows).await?;
        let count = rows
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_default();
        count
            .parse()
            .map_err(|_| CoreError::UnexpectedResult(format!("count(*) returned `{count}`")))
    }

    /// Writes every row the tab's filter selects, in its order, to a file; see
    /// [`export::to_file`]; SQL statements name the tab's table, and UPDATE statements
    /// find its rows by the primary key. The window shown is not touched.
    pub async fn export(
        &mut self,
        path: &Path,
        mut options: ExportOptions,
        cancel: &AtomicBool,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, CoreError> {
        // The statements name this table, so its engine also writes their values.
        if let Format::Insert(engine) | Format::Update(engine) | Format::Where(engine) =
            &mut options.format
        {
            *engine = self.engine;
        }
        let sql = self.query().all();
        let session = self.session.as_mut();
        let table = export::Table {
            name: &self.table,
            key: &self.key,
            columns: self.columns.len(),
        };
        let table = Some(&table);
        let written =
            export::table_to_file(session, &sql, table, path, options, cancel, progress).await;
        let written = match written {
            // Nothing was sent, so the transaction has nothing to answer for.
            Err(err @ CoreError::NoUpdateKey) => Err(err),
            Err(err) => Err(self.read_failed(err).await),
            written => written,
        };
        self.reload_if_rolled_back(written).await
    }

    pub fn canceller(&self) -> Arc<dyn Canceller> {
        self.session.canceller()
    }

    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }

    fn query(&self) -> TableQuery<'_> {
        TableQuery {
            table: &self.table,
            engine: self.engine,
            filter: &self.filter,
            order: &self.order,
            key: &self.key,
            locator: self.locator.as_deref(),
        }
    }

    fn show(&mut self, mut page: Page) {
        if self.engine == Engine::MongoDb {
            documents::lay_out(&mut self.columns, &mut page.window, &mut self.pending);
        }
        self.window = page.window;
        self.shown_query = page.query;
        self.locators = page.locators;
    }

    /// Reads the window's page again, after its rows changed on the server.
    async fn reload(&mut self) -> Result<(), CoreError> {
        let page = self.fetch_page(self.window.first_row).await?;
        self.show(page);
        Ok(())
    }

    /// One page from `offset` with the tab's clauses.
    async fn fetch_page(&mut self, offset: u64) -> Result<Page, CoreError> {
        let sql = self.query().page(offset, self.page_size + 1);
        self.read_page(sql, offset).await
    }

    /// Reads the page `sql` selects from `offset`; it asks for one row more than a
    /// page holds, to learn whether more exist.
    async fn read_page(&mut self, sql: String, offset: u64) -> Result<Page, CoreError> {
        let (columns, mut rows, mut locators) = self.read_rows(&sql, self.page_size + 1).await?;
        let has_more = rows.len() > self.page_size;
        rows.truncate(self.page_size);
        locators.truncate(self.page_size);
        Ok(Page {
            window: Window {
                columns,
                rows,
                first_row: offset,
                has_more,
            },
            query: sql,
            locators,
        })
    }

    /// The last page of a table holding `total` rows.
    async fn fetch_last_page(&mut self, total: u64) -> Result<Page, CoreError> {
        let Some(sql) = self.query().last_rows(self.page_size) else {
            return self
                .fetch_page(total.saturating_sub(self.page_size as u64))
                .await;
        };
        let (columns, mut rows, mut locators) = self.read_rows(&sql, self.page_size).await?;
        rows.reverse();
        locators.reverse();
        let first_row = total.saturating_sub(rows.len() as u64);
        Ok(Page {
            window: Window {
                columns,
                rows,
                first_row,
                has_more: false,
            },
            query: sql,
            locators,
        })
    }

    /// The rows of a page query, with the leading locator column, if any, split off.
    async fn read_rows(
        &mut self,
        sql: &str,
        max_rows: usize,
    ) -> Result<(Vec<Column>, Vec<Row>, Vec<String>), CoreError> {
        let RowSet {
            mut columns,
            mut rows,
            ..
        } = self.select(sql, max_rows).await?;
        if self.locator.is_none() || columns.is_empty() {
            return Ok((columns, rows, Vec::new()));
        }
        columns.remove(0);
        let locators = rows
            .iter_mut()
            .map(|row| row.remove(0).unwrap_or_default())
            .collect();
        Ok((columns, rows, locators))
    }

    async fn select(&mut self, sql: &str, max_rows: usize) -> Result<RowSet, CoreError> {
        match self.session.execute(sql, max_rows).await {
            Ok(ExecOutcome::Rows(rows)) => Ok(rows),
            Ok(ExecOutcome::Command { .. }) => Ok(RowSet::default()),
            Err(err) => Err(self.read_failed(err.into()).await),
        }
    }

    /// What a failed read reports: inside a transaction, SQL Server may have rolled it
    /// back.
    async fn read_failed(&mut self, err: CoreError) -> CoreError {
        match self.state.is_open() {
            true => self.after_failure(err).await,
            false => err,
        }
    }

    /// Reads the window again if the failed read lost the transaction: it may show rows
    /// that are gone.
    async fn reload_if_rolled_back<T>(
        &mut self,
        read: Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        if matches!(read, Err(CoreError::RolledBackByServer(_))) {
            // The failed read's error is the one to report.
            let _ = self.reload().await;
        }
        read
    }
}
