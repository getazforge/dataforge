//! Writes a query result to a file, or rows held in memory to a string. To a file,
//! rows stream from the server in batches and each batch is written before the next is
//! read, so memory holds one batch whatever the size of the result (IOX-001). The same
//! stream goes to a text of a limited size, for the clipboard.

mod delimited;
mod in_list;
mod insert;
mod json;
mod markdown;
mod text;
mod update;
mod where_clause;
mod xlsx;

pub use crate::dump::file::Output as NewFile;
pub use in_list::to_in_list;
pub use insert::to_insert;
pub use markdown::to_markdown;
pub use text::to_text;
pub use update::to_update;
pub use xlsx::to_xlsx;

use std::io::{Cursor, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{Column, Row, RowStream, Session};
use tokio::fs::File;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::{CoreError, Format};
use xlsx::Sheet;

/// Rows read and written per step; also how often cancellation is checked.
const BATCH_ROWS: usize = 1_000;

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub format: Format,
    /// First line holds the column names (CSV, TSV and XLSX only: a described format says so itself).
    pub header: bool,
}

/// Where an export writes.
pub(crate) enum Output<'a> {
    /// Replaced only when the export ends well; see [`NewFile`].
    File(&'a Path),
    Text(&'a mut LimitedText),
}

/// Text that takes no more bytes than it was made for.
pub(crate) struct LimitedText(Cursor<Box<[u8]>>);

impl LimitedText {
    pub fn new(max_bytes: usize) -> Self {
        // Zeroed memory costs nothing until it is written.
        Self(Cursor::new(vec![0; max_bytes].into_boxed_slice()))
    }

    pub fn into_string(self) -> String {
        let written = self.0.position() as usize;
        // Nothing is lost: the writers only copy `str` contents and add ASCII.
        String::from_utf8_lossy(&self.0.get_ref()[..written]).into_owned()
    }

    /// The limit as the user reads it.
    fn error(&self) -> CoreError {
        CoreError::TooLargeToCopy(self.0.get_ref().len() / 1_000_000)
    }
}

/// The table an export's rows come from.
pub(crate) struct Table<'a> {
    /// Already quoted: the name statements write.
    pub name: &'a str,
    /// As the server has it.
    pub bare_name: &'a str,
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
/// the server; a cancelled or failed export leaves `path` as it was. The query's rows
/// come from no known table, so INSERT statements go into a placeholder and UPDATE
/// statements are refused.
pub async fn to_file(
    session: &mut dyn Session,
    sql: &str,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let output = Output::File(path);
    export_table(session, sql, None, output, options, cancel, progress).await
}

/// Writes the rows of a running statement to `out` as they are read, and returns how many.
pub async fn to_writer(
    rows: &mut dyn RowStream,
    out: &mut (dyn AsyncWrite + Send + Unpin),
    options: ExportOptions,
) -> Result<u64, CoreError> {
    let cancel = AtomicBool::new(false);
    write(rows, None, out, options, &cancel, &mut |_| {}).await
}

/// [`to_file`] for the rows of `table`, which INSERT statements write into and UPDATE
/// statements change, and to any output.
pub(crate) async fn export_table(
    session: &mut dyn Session,
    sql: &str,
    table: Option<&Table<'_>>,
    mut output: Output<'_>,
    mut options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    // Before the query is sent, and before a file that may exist is touched.
    if matches!(options.format, Format::Update(_)) && !table.is_some_and(Table::can_update) {
        return Err(CoreError::NoUpdateKey);
    }
    let canceller = session.canceller();
    let mut stream = session.scan(sql).await?;
    let rows = stream.as_mut();
    let written = match &mut output {
        Output::File(path) => write_file(rows, table, path, options, cancel, progress).await,
        Output::Text(text) => {
            options.format = options.format.in_text();
            match write(rows, table, &mut text.0, options, cancel, progress).await {
                // There is no room left.
                Err(CoreError::Io(error)) if error.kind() == ErrorKind::WriteZero => {
                    Err(text.error())
                }
                written => written,
            }
        }
    };
    if matches!(
        written,
        Err(CoreError::ExportCancelled
            | CoreError::TooLargeToCopy(_)
            | CoreError::CellTooLong { .. }
            | CoreError::SheetFull { .. })
    ) {
        // Stops the server sending the rest, which the stream would otherwise drain.
        canceller.cancel().await?;
    }
    written
}

/// [`write`] to a new file that takes the place of `path` only once it is whole.
async fn write_file(
    stream: &mut dyn RowStream,
    table: Option<&Table<'_>>,
    path: &Path,
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let new = NewFile::create(path)?;
    // Without `create`: an open still under way when the export is dropped must not bring
    // the file back.
    let mut file = File::options().write(true).open(new.path()).await?;
    let written = write(stream, table, &mut file, options, cancel, progress).await?;
    new.keep().await?;
    Ok(written)
}

async fn write(
    stream: &mut dyn RowStream,
    table: Option<&Table<'_>>,
    out: &mut (dyn AsyncWrite + Send + Unpin),
    options: ExportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    let columns = stream.columns().to_vec();
    let mut buffer = Vec::new();
    let mut sheet = match options.format {
        Format::Xlsx(engine) => {
            let name = table.map(|table| table.bare_name);
            Some(Sheet::new(engine, name, &columns, options.header)?)
        }
        _ => None,
    };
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
        match &mut sheet {
            Some(sheet) => sheet.rows(&mut buffer, &batch)?,
            None => rows(
                &mut buffer,
                &options.format,
                table,
                &columns,
                &batch,
                total == 0,
            )?,
        }
        out.write_all(&buffer).await?;
        buffer.clear();
        total += batch.len() as u64;
        progress(total);
    }
    match sheet {
        Some(sheet) => sheet.end(&mut buffer)?,
        None => end(&mut buffer, &options.format, total > 0),
    }
    out.write_all(&buffer).await?;
    out.flush().await?;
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
        // Written above, and by its `Sheet`.
        Format::Csv | Format::Tsv | Format::Delimited(_) | Format::Xlsx(_) => {}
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
