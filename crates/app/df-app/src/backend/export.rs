//! Writing every row of a table, as the grid filters and sorts it, to a file.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use df_core::export::ExportOptions;
use df_core::{CoreError, Format, TableGrid};

use super::{Backend, BrowseCommand, Core, TableRows};

/// How often a running export looks whether it was stopped.
const STOP_CHECK: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub struct Export {
    pub rows: TableRows,
    pub format: Format,
    pub path: PathBuf,
    /// Set to stop it; the file it was writing is then removed.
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
}

impl Core {
    /// On a session of its own, so that the grid still reads while it runs.
    pub(super) async fn export_table(&self, export: Export) -> Result<u64, CoreError> {
        let Export {
            rows,
            format,
            path,
            cancel,
        } = export;
        let engine = self.config().engine;
        let session = self.session().await?;
        let mut grid = TableGrid::open(session, engine, &rows.schema, &rows.table, 1).await?;
        let options = ExportOptions {
            format,
            header: true,
        };
        let canceller = grid.canceller();
        let export = async {
            if !(rows.filter.is_empty() && rows.order.is_empty()) {
                grid.apply(&rows.filter, &rows.order).await?;
            }
            grid.export(&path, options, &cancel, &mut |_| {}).await
        };
        tokio::pin!(export);
        tokio::select! {
            written = &mut export => return written,
            () = stopped(&cancel) => {}
        }
        // The export sees the flag between batches; this ends the statement it waits for.
        // It ends by itself at the next batch if the server cannot be told.
        if let Err(err) = canceller.cancel().await {
            eprintln!("df-app: cancel failed: {err}");
        }
        export.await
    }
}

async fn stopped(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(STOP_CHECK).await;
    }
}

#[cfg(test)]
mod tests;
