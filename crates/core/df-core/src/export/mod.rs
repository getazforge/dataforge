//! Writes a query result to a file. Rows stream from the server in batches and each
//! batch is written before the next is read, so memory holds one batch whatever the
//! size of the result (IOX-001).

mod delimited;
mod json;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Row, RowStream, Session};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

use crate::CoreError;

/// Rows read and written per step; also how often cancellation is checked.
const BATCH_ROWS: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    /// An array of objects, one per row.
    Json,
}

#[derive(Clone, Copy, Debug)]
pub struct ExportOptions {
    pub format: Format,
    /// First line holds the column names (CSV and TSV only).
    pub header: bool,
}

/// Exports the rows of `sql` to `path` and returns how many were written. `progress`
/// hears the running total after each batch. Setting `cancel` stops the export on
/// the server; a cancelled or failed export removes its file.
pub async fn to_file(
    session: &mut dyn Session,
    sql: &str,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let canceller = session.canceller();
    let mut stream = session.scan(sql).await?;
    let written = write(stream.as_mut(), path, options, cancel, progress).await;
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

async fn write(
    stream: &mut dyn RowStream,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let mut file = File::create(path).await?;
    let columns = stream.columns().to_vec();
    let mut buffer = Vec::new();
    begin(&mut buffer, options, &columns);
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::ExportCancelled);
        }
        let batch = stream.next_batch(BATCH_ROWS).await?;
        if batch.is_empty() {
            break;
        }
        rows(&mut buffer, options.format, &columns, &batch, total == 0);
        file.write_all(&buffer).await?;
        buffer.clear();
        total += batch.len() as u64;
        progress(total);
    }
    if options.format == Format::Json {
        json::end(&mut buffer, total > 0);
    }
    file.write_all(&buffer).await?;
    file.flush().await?;
    Ok(total)
}

fn begin(out: &mut Vec<u8>, options: ExportOptions, columns: &[Column]) {
    match options.format {
        Format::Csv if options.header => delimited::header(out, b',', columns),
        Format::Tsv if options.header => delimited::header(out, b'\t', columns),
        Format::Json => json::begin(out),
        Format::Csv | Format::Tsv => {}
    }
}

fn rows(out: &mut Vec<u8>, format: Format, columns: &[Column], batch: &[Row], first: bool) {
    match format {
        Format::Csv => delimited::rows(out, b',', batch),
        Format::Tsv => delimited::rows(out, b'\t', batch),
        Format::Json => json::rows(out, columns, batch, first),
    }
}
