//! A table tab: a bounded window of rows over a table of any size (P-04). The window
//! never holds more than one page, the total is counted only on request, and the
//! user's filter and sort run on the server.

mod sql;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_driver_api::{Canceller, Column, ExecOutcome, Row, RowSet, Session};
use df_sql::quote;

use crate::CoreError;
use crate::export::{self, CsvOptions};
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
    table: String,
    key: Vec<String>,
    filter: String,
    order: String,
    page_size: usize,
    window: Window,
}

impl TableGrid {
    /// Opens `schema.table` on its own session and shows the first page.
    pub async fn open(
        mut session: Box<dyn Session>,
        schema: &str,
        table: &str,
        page_size: usize,
    ) -> Result<Self, CoreError> {
        let details = session.describe_table(schema, table).await?;
        if details.columns.is_empty() {
            return Err(CoreError::TableNotFound(format!("{schema}.{table}")));
        }
        let key = details
            .primary_key()
            .map(|k| {
                k.columns
                    .iter()
                    .map(|c| quote::ident(c).into_owned())
                    .collect()
            })
            .unwrap_or_default();
        let mut grid = Self {
            session,
            table: quote::qualified(schema, table),
            key,
            filter: String::new(),
            order: String::new(),
            page_size: page_size.max(1),
            window: Window::default(),
        };
        grid.window = grid.fetch_page(0).await?;
        Ok(grid)
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    /// The WHERE text as typed; it stays editable even when the server rejected it.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn order(&self) -> &str {
        &self.order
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
    /// window keeps its rows and the typed clauses are kept for editing.
    pub async fn apply(&mut self, filter: &str, order: &str) -> Result<(), CoreError> {
        self.filter = filter.to_owned();
        self.order = order.to_owned();
        self.window = self.fetch_page(0).await?;
        Ok(())
    }

    /// Moves the window so that it shows `row` (1-based). Near the end it shows a full
    /// last page. Nothing between the old and the new position is read.
    pub async fn goto_row(&mut self, row: u64) -> Result<(), CoreError> {
        let offset = row.saturating_sub(1);
        let window = self.fetch_page(offset).await?;
        if window.rows.is_empty() && offset > 0 {
            return Err(CoreError::RowOutOfRange(row));
        }
        self.window = if window.rows.len() == self.page_size || offset == 0 {
            window
        } else {
            self.fetch_last_page(offset + window.rows.len() as u64)
                .await?
        };
        Ok(())
    }

    /// The exact number of rows matching the filter; cancel it with [`Self::canceller`].
    pub async fn count(&mut self) -> Result<u64, CoreError> {
        let sql = self.query().count();
        let rows = self.select(&sql, 1).await?;
        let count = rows
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_default();
        count
            .parse()
            .map_err(|_| CoreError::UnexpectedResult(format!("count(*) returned `{count}`")))
    }

    /// Writes every row the tab's filter selects, in its order, to a CSV file; see
    /// [`export::to_csv_file`]. The window shown is not touched.
    pub async fn export_csv(
        &mut self,
        path: &Path,
        options: CsvOptions,
        cancel: &AtomicBool,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, CoreError> {
        let sql = self.query().all();
        export::to_csv_file(self.session.as_mut(), &sql, path, options, cancel, progress).await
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
            filter: &self.filter,
            order: &self.order,
            key: &self.key,
        }
    }

    /// One page from `offset`, asking for one extra row to learn whether more exist.
    async fn fetch_page(&mut self, offset: u64) -> Result<Window, CoreError> {
        let sql = self.query().page(offset, self.page_size + 1);
        let RowSet {
            columns, mut rows, ..
        } = self.select(&sql, self.page_size + 1).await?;
        let has_more = rows.len() > self.page_size;
        rows.truncate(self.page_size);
        Ok(Window {
            columns,
            rows,
            first_row: offset,
            has_more,
        })
    }

    /// The last page of a table holding `total` rows.
    async fn fetch_last_page(&mut self, total: u64) -> Result<Window, CoreError> {
        let Some(sql) = self.query().last_rows(self.page_size) else {
            return self
                .fetch_page(total.saturating_sub(self.page_size as u64))
                .await;
        };
        let RowSet {
            columns, mut rows, ..
        } = self.select(&sql, self.page_size).await?;
        rows.reverse();
        let first_row = total.saturating_sub(rows.len() as u64);
        Ok(Window {
            columns,
            rows,
            first_row,
            has_more: false,
        })
    }

    async fn select(&mut self, sql: &str, max_rows: usize) -> Result<RowSet, CoreError> {
        match self.session.execute(sql, max_rows).await? {
            ExecOutcome::Rows(rows) => Ok(rows),
            ExecOutcome::Command { .. } => Ok(RowSet::default()),
        }
    }
}
