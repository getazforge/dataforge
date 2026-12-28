//! Writing every row of a table, as the grid filters and sorts it, to a file.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::export::ExportOptions;
use df_core::{CoreError, Format, TableGrid};

use super::{Backend, BrowseCommand, Core, TableRows};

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
        if !(rows.filter.is_empty() && rows.order.is_empty()) {
            grid.apply(&rows.filter, &rows.order).await?;
        }
        let options = ExportOptions {
            format,
            header: true,
        };
        grid.export(&path, options, &cancel, &mut |_| {}).await
    }
}
