//! Writes a query result to a file. Rows stream from the server in batches and each
//! batch is written before the next is read, so memory holds one batch whatever the
//! size of the result (IOX-001).

mod csv;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{RowStream, Session};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

use crate::CoreError;

/// Rows read and written per step; also how often cancellation is checked.
const BATCH_ROWS: usize = 1_000;

#[derive(Clone, Copy, Debug, Default)]
pub struct CsvOptions {
    /// First line holds the column names.
    pub header: bool,
}

/// Exports the rows of `sql` to a CSV file at `path` and returns how many were
/// written. `progress` hears the running total after each batch. Setting `cancel`
/// stops the export on the server; a cancelled or failed export removes its file.
pub async fn to_csv_file(
    session: &mut dyn Session,
    sql: &str,
    path: &Path,
    options: CsvOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let canceller = session.canceller();
    let mut stream = session.scan(sql).await?;
    let written = write_csv(stream.as_mut(), path, options, cancel, progress).await;
    if matches!(written, Err(CoreError::ExportCancelled)) {
        // Stops the server sending the rest, which the stream would otherwise drain.
        canceller.cancel().await?;
    }
    drop(stream);
    if written.is_err() {
        // Best effort: the error being returned matters more than a failed removal.
        let _ = tokio::fs::remove_file(path).await;
    }
    written
}

async fn write_csv(
    stream: &mut dyn RowStream,
    path: &Path,
    options: CsvOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let mut file = File::create(path).await?;
    let mut buffer = Vec::new();
    if options.header {
        csv::header(&mut buffer, stream.columns());
    }
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::ExportCancelled);
        }
        let batch = stream.next_batch(BATCH_ROWS).await?;
        if batch.is_empty() {
            break;
        }
        csv::rows(&mut buffer, &batch);
        file.write_all(&buffer).await?;
        buffer.clear();
        total += batch.len() as u64;
        progress(total);
    }
    file.write_all(&buffer).await?;
    file.flush().await?;
    Ok(total)
}
