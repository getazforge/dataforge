//! Adding the rows of a file to a table.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::import::{self, ImportOptions, OnError};
use df_core::{CoreError, Format};

use super::stop::stoppable;
use super::{Backend, BrowseCommand, Core};

#[derive(Debug)]
pub struct Import {
    pub schema: String,
    pub table: String,
    /// Its first line names the columns, unless it is JSON.
    pub path: PathBuf,
    pub format: Format,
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
}

impl Core {
    /// On a session of its own, whose transaction holds the whole file.
    pub(super) async fn import_table(&self, import: Import) -> Result<u64, CoreError> {
        let engine = self.config().engine;
        let mut session = self.session().await?;
        let canceller = session.canceller();
        let options = ImportOptions {
            format: import.format,
            header: true,
            create_table: false,
            on_error: OnError::Abort,
        };
        let mut progress = |_| {};
        let imported = import::to_table(
            &mut *session,
            engine,
            &import.path,
            &import.schema,
            &import.table,
            options,
            &mut progress,
        );
        let report = stoppable(imported, &import.cancel, &[canceller]).await;
        report.map(|report| report.imported)
    }
}

#[cfg(test)]
mod tests;
