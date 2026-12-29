//! Writes a query result to a file, or rows held in memory to a string. To a file,
//! rows stream from the server in batches and each batch is written before the next is
//! read, so memory holds one batch whatever the size of the result (IOX-001).

mod delimited;
mod in_list;
mod insert;
mod json;
mod markdown;
mod text;
mod update;
mod where_clause;

pub use in_list::to_in_list;
pub use insert::to_insert;
pub use markdown::to_markdown;
pub use text::to_text;
pub use update::to_update;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Row, RowStream, Session};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

use crate::{CoreError, Format};

/// Rows read and written per step; also how often cancellation is checked.
const BATCH_ROWS: usize = 1_000;

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub format: Format,
    /// First line holds the column names (CSV and TSV only: a described format says so itself).
    pub header: bool,
}

/// The table an export's rows come from.
pub(crate) struct Table<'a> {
    /// Already quoted: the name statements write.
    pub name: &'a str,
    /// Primary-key column names.
    pub key: &'a [String],
    /// How many columns it has.
    pub columns: usize,
}

impl Table<'_> {
    /// UPDATE statements need a key to find each row by and a column left to set.
    fn can_update(&self) -> bool {
        !self.key.is_empty() && self.columns > self.key.len()
    }
}

/// Exports the rows of `sql` to `path` and returns how many were written. `progress`
/// hears the running total after each batch. Setting `cancel` stops the export on
/// the server; a cancelled or failed export removes its file. The query's rows come
/// from no known table, so INSERT statements go into a placeholder and UPDATE
/// statements are refused.
pub async fn to_file(
    session: &mut dyn Session,
    sql: &str,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    table_to_file(session, sql, None, path, options, cancel, progress).await
}

/// [`to_file`] for the rows of `table`, which INSERT statements write into and UPDATE
/// statements change.
pub(crate) async fn table_to_file(
    session: &mut dyn Session,
    sql: &str,
    table: Option<&Table<'_>>,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    // Before the query is sent, and before a file that may exist is touched.
    if matches!(options.format, Format::Update(_)) && !table.is_some_and(Table::can_update) {
        return Err(CoreError::NoUpdateKey);
    }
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
    table: Option<&Table<'_>>,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let mut file = File::create(path).await?;
    let columns = stream.columns().to_vec();
    let mut buffer = Vec::new();
    begin(&mut buffer, &options, &columns);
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
            &options.format,
            table,
            &columns,
            &batch,
            total == 0,
        )?;
        file.write_all(&buffer).await?;
        buffer.clear();
        total += batch.len() as u64;
        progress(total);
    }
    end(&mut buffer, &options.format, total > 0);
    file.write_all(&buffer).await?;
    file.flush().await?;
    Ok(total)
}

fn begin(out: &mut Vec<u8>, options: &ExportOptions, columns: &[Column]) {
    if let Some(format) = options.format.delimited(options.header) {
        if format.header {
            delimited::header(out, &format, columns);
        }
        return;
    }
    match options.format {
        Format::Json => json::begin(out),
        Format::Markdown => {
            let mut text = String::new();
            markdown::header(&mut text, columns);
            out.extend_from_slice(text.as_bytes());
        }
        _ => {}
    }
}

fn rows(
    out: &mut Vec<u8>,
    format: &Format,
    table: Option<&Table>,
    columns: &[Column],
    batch: &[Row],
    first: bool,
) -> Result<(), CoreError> {
    // The header is written by now.
    if let Some(format) = format.delimited(false) {
        delimited::rows(out, &format, batch);
        return Ok(());
    }
    match *format {
        // Written above.
        Format::Csv | Format::Tsv | Format::Delimited(_) => {}
        Format::Json => json::rows(out, columns, batch, first),
        Format::Markdown => {
            let mut text = String::new();
            markdown::rows(&mut text, batch);
            out.extend_from_slice(text.as_bytes());
        }
        Format::Insert(engine) => {
            let name = table.map_or(insert::UNKNOWN_TABLE, |table| table.name);
            let text = insert::statements(engine, name, columns, batch);
            out.extend_from_slice(text.as_bytes());
        }
        Format::Update(engine) => {
            let table = table.ok_or(CoreError::NoUpdateKey)?;
            let text = update::statements(engine, table, columns, batch)?;
            out.extend_from_slice(text.as_bytes());
        }
        Format::Where(engine) => {
            let mut text = String::new();
            where_clause::rows(&mut text, engine, columns, batch, first);
            out.extend_from_slice(text.as_bytes());
        }
    }
    Ok(())
}

fn end(out: &mut Vec<u8>, format: &Format, wrote_rows: bool) {
    match format {
        Format::Json => json::end(out, wrote_rows),
        Format::Where(_) => where_clause::end(out, wrote_rows),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
