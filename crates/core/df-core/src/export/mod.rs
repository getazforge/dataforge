//! Writes a query result to a file, or rows held in memory to a string. To a file,
//! rows stream from the server in batches and each batch is written before the next is
//! read, so memory holds one batch whatever the size of the result (IOX-001).

mod delimited;
mod in_list;
mod insert;
mod json;
mod markdown;
mod text;

pub use in_list::to_in_list;
pub use insert::to_insert;
pub use markdown::to_markdown;
pub use text::to_text;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Row, RowStream, Session};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

use crate::{CoreError, Format};

/// Rows read and written per step; also how often cancellation is checked.
const BATCH_ROWS: usize = 1_000;

#[derive(Clone, Copy, Debug)]
pub struct ExportOptions {
    pub format: Format,
    /// First line holds the column names (CSV and TSV only).
    pub header: bool,
}

/// Exports the rows of `sql` to `path` and returns how many were written. `progress`
/// hears the running total after each batch. Setting `cancel` stops the export on
/// the server; a cancelled or failed export removes its file. INSERT statements go
/// into a placeholder table, as the query's rows come from none that is known.
pub async fn to_file(
    session: &mut dyn Session,
    sql: &str,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let table = insert::UNKNOWN_TABLE;
    table_to_file(session, sql, table, path, options, cancel, progress).await
}

/// [`to_file`] for the rows of `table`, a name already quoted, which INSERT
/// statements write into.
pub(crate) async fn table_to_file(
    session: &mut dyn Session,
    sql: &str,
    table: &str,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let canceller = session.canceller();
    let mut stream = session.scan(sql).await?;
    let written = write(stream.as_mut(), table, path, options, cancel, progress).await;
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
    table: &str,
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
        rows(
            &mut buffer,
            options.format,
            table,
            &columns,
            &batch,
            total == 0,
        );
        file.write_all(&buffer).await?;
        buffer.clear();
        total += batch.len() as u64;
        progress(total);
    }
    end(&mut buffer, options.format, total > 0);
    file.write_all(&buffer).await?;
    file.flush().await?;
    Ok(total)
}

fn begin(out: &mut Vec<u8>, options: ExportOptions, columns: &[Column]) {
    match options.format {
        Format::Csv if options.header => delimited::header(out, b',', columns),
        Format::Tsv if options.header => delimited::header(out, b'\t', columns),
        Format::Json => json::begin(out),
        Format::Markdown => {
            let mut text = String::new();
            markdown::header(&mut text, columns);
            out.extend_from_slice(text.as_bytes());
        }
        Format::Csv | Format::Tsv | Format::Insert(_) => {}
    }
}

fn rows(
    out: &mut Vec<u8>,
    format: Format,
    table: &str,
    columns: &[Column],
    batch: &[Row],
    first: bool,
) {
    match format {
        Format::Csv => delimited::rows(out, b',', batch),
        Format::Tsv => delimited::rows(out, b'\t', batch),
        Format::Json => json::rows(out, columns, batch, first),
        Format::Markdown => {
            let mut text = String::new();
            markdown::rows(&mut text, batch);
            out.extend_from_slice(text.as_bytes());
        }
        Format::Insert(engine) => {
            let text = insert::statements(engine, table, columns, batch);
            out.extend_from_slice(text.as_bytes());
        }
    }
}

fn end(out: &mut Vec<u8>, format: Format, wrote_rows: bool) {
    if format == Format::Json {
        json::end(out, wrote_rows);
    }
}

#[cfg(test)]
mod tests;
