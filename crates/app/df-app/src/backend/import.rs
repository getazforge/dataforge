//! Adding the rows of a file to a table, and reading its first ones to choose how.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::import::{self, ImportOptions, ImportReport, NewTable, OnError, Sample};
use df_core::transfer::TableId;
use df_core::{CoreError, Format, Problem, TableDraft};
use df_driver_api::Engine;
use tokio::sync::oneshot;

use super::stop::stoppable;
use super::{Backend, BrowseCommand, Core, Opener, PREVIEW_ROWS};

#[derive(Debug)]
pub struct Import {
    pub table: TableId,
    pub path: PathBuf,
    pub format: Format,
    /// Of CSV and TSV: the first line names the columns.
    pub header: bool,
    /// The table to create first; `None` for one that exists.
    pub create: Option<Box<TableDraft>>,
    /// The table's column for each of the file's; `None` leaves one out.
    pub columns: Vec<Option<String>>,
    pub on_error: OnError,
    /// Set to stop it; the table is then as it was.
    pub cancel: Arc<AtomicBool>,
    /// Told once the table is there to take the rows, or which field of a new one the
    /// server refuses, and why. Dropped when the import ends before for another reason.
    pub started: oneshot::Sender<Result<(), (Problem, String)>>,
}

impl Backend {
    /// Answers with the rows added and those refused: an error when one refused stops it.
    pub fn import_table(
        &self,
        import: Import,
    ) -> impl Future<Output = Result<ImportReport, String>> + use<> {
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
    engine: Engine,
    path: PathBuf,
    format: Format,
    header: bool,
) -> Result<Sample, CoreError> {
    import::sample(engine, &path, &format, header, PREVIEW_ROWS).await
}

impl Core {
    /// On a session of its own, whose transaction holds the whole file.
    pub(super) async fn import_table(&self, import: Import) -> Result<ImportReport, CoreError> {
        let engine = self.config().engine;
        let mut session = self.session(Opener::Transfer { writes: true }).await?;
        let canceller = session.canceller();
        let options = ImportOptions {
            format: import.format,
            header: import.header,
            create: import.create.clone().map(NewTable::Designed),
            columns: import.columns,
            on_error: import.on_error,
        };
        let mut started = Some(import.started);
        let mut progress = |_| {
            if let Some(started) = started.take() {
                // The dialog may be gone.
                let _ = started.send(Ok(()));
            }
        };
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
        if let (Err(error), Some(draft), Some(started)) = (&report, import.create, started)
            && let Some(error) = error.driver_error()
            && let Some(problem) = draft.refused(engine, error)
        {
            let _ = started.send(Err((problem, error.message.clone())));
        }
        report
    }
}

#[cfg(test)]
mod tests;
