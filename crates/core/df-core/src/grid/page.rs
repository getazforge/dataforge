//! Reading the window's rows: moving to a row, and reading a page again after it
//! changed or the server rolled back.

use df_driver_api::{Column, Engine, ExecOutcome, Row, RowSet};

use super::{TableGrid, Window, documents};
use crate::CoreError;

/// A page as read: the window, the statement that read it and the locator of each row.
pub(super) struct Page {
    window: Window,
    query: String,
    locators: Vec<String>,
}

impl TableGrid {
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

    pub(super) fn show(&mut self, mut page: Page) {
        if self.engine == Engine::MongoDb {
            documents::lay_out(&mut self.columns, &mut page.window, &mut self.pending);
        }
        self.window = page.window;
        self.shown_query = page.query;
        self.locators = page.locators;
    }

    /// Reads the window's page again, after its rows changed on the server.
    pub(super) async fn reload(&mut self) -> Result<(), CoreError> {
        let page = self.fetch_page(self.window.first_row).await?;
        self.show(page);
        Ok(())
    }

    /// One page from `offset` with the tab's clauses.
    pub(super) async fn fetch_page(&mut self, offset: u64) -> Result<Page, CoreError> {
        let sql = self.query().page(offset, self.page_size + 1);
        self.read_page(sql, offset).await
    }

    /// Reads the page `sql` selects from `offset`; it asks for one row more than a
    /// page holds, to learn whether more exist.
    pub(super) async fn read_page(&mut self, sql: String, offset: u64) -> Result<Page, CoreError> {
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

    pub(super) async fn select(&mut self, sql: &str, max_rows: usize) -> Result<RowSet, CoreError> {
        match self.session.execute(sql, max_rows).await {
            Ok(ExecOutcome::Rows(rows)) => Ok(rows),
            Ok(ExecOutcome::Command { .. }) => Ok(RowSet::default()),
            Err(err) => Err(self.read_failed(err.into()).await),
        }
    }

    /// What a failed read reports: inside a transaction, SQL Server may have rolled it
    /// back.
    pub(super) async fn read_failed(&mut self, err: CoreError) -> CoreError {
        match self.state.is_open() {
            true => self.after_failure(err).await,
            false => err,
        }
    }

    /// Reads the window again if the failed read lost the transaction: it may show rows
    /// that are gone.
    pub(super) async fn reload_if_rolled_back<T>(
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
