//! Adding the rows of a file to a table, and reading its first ones to choose how.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::import::{self, ImportOptions, OnError, Sample};
use df_core::transfer::TableId;
use df_core::{CoreError, Format};

use super::stop::stoppable;
use super::{Backend, BrowseCommand, Core};

/// Rows shown of a file before it is imported.
const SAMPLE_ROWS: usize = 8;

#[derive(Debug)]
pub struct Import {
    pub table: TableId,
    pub path: PathBuf,
    pub format: Format,
    /// Of CSV and TSV: the first line names the columns.
    pub header: bool,
    /// The table's column for each of the file's; `None` leaves one out.
    pub columns: Vec<Option<String>>,
    /// Set to stop it; the table is then as it was.
    pub cancel: Arc<AtomicBool>,
}

impl Backend {
    /// Answers with the number of rows added: all the file's, or none when one is refused.
    pub fn import_table(
        &self,
        import: Import,
    ) -> impl Future<Output = Result<u64, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Import(import, reply))
    }

    /// The first rows of a file, as an import reads them.
    pub fn sample_file(
        &self,
        path: PathBuf,
        format: Format,
        header: bool,
    ) -> impl Future<Output = Result<Sample, String>> + use<> {
        self.browse(move |reply| BrowseCommand::SampleFile(path, format, header, reply))
    }
}

pub(super) async fn sample_file(
    path: PathBuf,
    format: Format,
    header: bool,
) -> Result<Sample, CoreError> {
    import::sample(&path, &format, header, SAMPLE_ROWS).await
}

impl Core {
    /// On a session of its own, whose transaction holds the whole file.
    pub(super) async fn import_table(&self, import: Import) -> Result<u64, CoreError> {
        let engine = self.config().engine;
        let mut session = self.session().await?;
        let canceller = session.canceller();
        let options = ImportOptions {
            format: import.format,
            header: import.header,
            create_table: false,
            columns: import.columns,
            on_error: OnError::Abort,
        };
        let mut progress = |_| {};
        let imported = import::to_table(
            &mut *session,
            engine,
            &import.path,
            &import.table,
            options,
            &import.cancel,
            &mut progress,
        );
        let report = stoppable(imported, &import.cancel, &[canceller]).await;
        report.map(|report| report.imported)
    }
}

#[cfg(test)]
mod tests;
