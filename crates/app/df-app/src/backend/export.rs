//! Writing every row of a table, as the grid filters and sorts it, to a file or to a text
//! for the clipboard, and reading its first ones to preview either.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::export::ExportOptions;
use df_core::{CoreError, Format, TableGrid};
use df_driver_api::RowSet;

use super::stop::stoppable;
use super::{Backend, BrowseCommand, Core, Opener, TableRows};

/// Rows shown of a file before it is imported or written.
pub const PREVIEW_ROWS: usize = 10;

/// The largest text put on the clipboard. It is held whole, by the app and by whoever
/// pastes it, and X11 takes it in one request, of 16 MB at most.
pub const COPY_LIMIT: usize = 8_000_000;

#[derive(Debug)]
pub struct Export {
    pub rows: TableRows,
    pub format: Format,
    pub path: PathBuf,
    /// Set to stop it; the file it was writing is then removed.
    pub cancel: Arc<AtomicBool>,
}

/// An [`Export`] to a text of at most [`COPY_LIMIT`].
#[derive(Debug)]
pub struct ExportText {
    pub rows: TableRows,
    pub format: Format,
    pub cancel: Arc<AtomicBool>,
}

impl Backend {
    /// Answers with the number of rows written.
    pub fn export_table(
        &self,
        export: Export,
    ) -> impl Future<Output = Result<u64, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Export(export, reply))
    }

    /// Answers with the text and the number of rows in it.
    pub fn export_text(
        &self,
        export: ExportText,
    ) -> impl Future<Output = Result<(String, u64), String>> + use<> {
        self.browse(move |reply| BrowseCommand::ExportText(export, reply))
    }

    /// The first rows an export of `rows` writes.
    pub fn sample_table(
        &self,
        rows: TableRows,
    ) -> impl Future<Output = Result<RowSet, String>> + use<> {
        self.browse(move |reply| BrowseCommand::SampleTable(rows, reply))
    }
}

impl Core {
    pub(super) async fn export_table(&self, export: Export) -> Result<u64, CoreError> {
        let Export {
            rows,
            format,
            path,
            cancel,
        } = export;
        let mut grid = self.exported(&rows, 1).await?;
        let canceller = grid.canceller();
        let written = async {
            apply(&mut grid, &rows).await?;
            let options = options(format);
            grid.export(&path, options, &cancel, &mut |_| {}).await
        };
        stoppable(written, &cancel, &[canceller]).await
    }

    pub(super) async fn export_text(&self, export: ExportText) -> Result<(String, u64), CoreError> {
        let ExportText {
            rows,
            format,
            cancel,
        } = export;
        let mut grid = self.exported(&rows, 1).await?;
        let canceller = grid.canceller();
        let written = async {
            apply(&mut grid, &rows).await?;
            grid.export_text(options(format), COPY_LIMIT, &cancel).await
        };
        stoppable(written, &cancel, &[canceller]).await
    }

    pub(super) async fn sample_table(&self, rows: TableRows) -> Result<RowSet, CoreError> {
        let mut grid = self.exported(&rows, PREVIEW_ROWS).await?;
        apply(&mut grid, &rows).await?;
        let window = grid.window().clone();
        Ok(RowSet {
            columns: window.columns,
            rows: window.rows,
            has_more: window.has_more,
        })
    }

    /// On a session of its own, so that the grid still reads while an export runs.
    async fn exported(&self, rows: &TableRows, page_size: usize) -> Result<TableGrid, CoreError> {
        let engine = self.config().engine;
        let session = self.session(Opener::Transfer { writes: false }).await?;
        TableGrid::open(session, engine, &rows.schema, &rows.table, page_size).await
    }
}

async fn apply(grid: &mut TableGrid, rows: &TableRows) -> Result<(), CoreError> {
    if rows.filter.is_empty() && rows.order.is_empty() {
        return Ok(());
    }
    grid.apply(&rows.filter, &rows.order).await
}

fn options(format: Format) -> ExportOptions {
    ExportOptions {
        format,
        header: true,
    }
}

#[cfg(test)]
mod tests;
