//! Imports a CSV, TSV or JSON file into a table (IOX-002). Delimited files are read and
//! inserted in batches, so memory holds one batch whatever the size of the file. The
//! import runs in one transaction: it is stored whole, or, with
//! [`OnError::SkipAndReport`], without the rows the server rejected.

mod infer;
mod insert;
mod mapping;
mod mssql;
mod reader;
mod rows;

use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{DriverError, Engine, ErrorKind, Session};

pub use infer::SqlType;
use insert::ident;
pub(crate) use insert::{Insert, STATEMENT_BYTES, Written};
use mapping::Mapping;
use reader::Reader;
pub(crate) use reader::Record;
use rows::Target;

use crate::query::{begin_statement, rollback_statement};
use crate::transfer::TableId;
use crate::{CoreError, Format, TableDraft};

/// Rows per INSERT, at most.
const BATCH_ROWS: usize = 500;
/// Records read to propose column types.
const SAMPLE_ROWS: usize = 1_000;

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub format: Format,
    /// The first record holds the column names (CSV and TSV: a described format says
    /// so itself).
    pub header: bool,
    /// Create the table before inserting; `None` for one that exists.
    pub create: Option<NewTable>,
    /// The column that takes each field, by position; `None` leaves the field out. Empty
    /// for the columns the header names, or the table's order. Not of a proposed table.
    pub columns: Vec<Option<String>>,
    pub on_error: OnError,
}

/// The table an import creates.
#[derive(Clone, Debug)]
pub enum NewTable {
    /// Every column of the file, with the proposed types.
    Proposed,
    /// As the user left it. The draft's names are those of the table imported into.
    Designed(Box<TableDraft>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnError {
    /// The first rejected row stops the import and nothing is stored.
    #[default]
    Abort,
    /// Rejected rows are reported and the others stored.
    SkipAndReport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposedColumn {
    pub name: String,
    pub sql_type: SqlType,
}

#[derive(Debug, Default)]
pub struct ImportReport {
    pub imported: u64,
    pub rejected: Vec<Rejection>,
}

/// A row the server refused, with the value and column it blamed when it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    /// Where the record starts: the line, or for JSON the object's position.
    pub line: u64,
    pub column: Option<String>,
    pub value: Option<String>,
    pub error: DriverError,
}

impl Rejection {
    /// The server's reason, shortened when it is a failed conversion: `invalid integer `x``.
    pub fn reason(&self) -> String {
        let type_name = self
            .error
            .message
            .strip_prefix("invalid input syntax for type ")
            .and_then(|rest| rest.split_once(':'))
            .map(|(type_name, _)| type_name);
        match (type_name, &self.value) {
            (Some(type_name), Some(value)) => format!("invalid {type_name} `{value}`"),
            _ => self.error.message.clone(),
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}", self.line)?;
        if let Some(column) = &self.column {
            write!(f, ", column {column}")?;
        }
        write!(f, ", {}", self.reason())
    }
}

/// The start of a file, as it is imported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// Those a new table would get: named by the header (or `column1`, ...), with types
    /// proposed from the first records, more than are shown.
    pub columns: Vec<ProposedColumn>,
    pub rows: Vec<Vec<Option<String>>>,
}

/// The first `rows` rows of `path` and its columns, with types of `engine`; `header` as in
/// [`ImportOptions`].
pub async fn sample(
    engine: Engine,
    path: &Path,
    format: &Format,
    header: bool,
    rows: usize,
) -> Result<Sample, CoreError> {
    let (mut reader, names) = Reader::open(path, format, header).await?;
    let records = read_up_to(&mut reader, SAMPLE_ROWS, usize::MAX).await?;
    let columns = propose(engine, names, &records);
    let records = records.into_iter().take(rows);
    Ok(Sample {
        columns,
        rows: records.map(|record| record.fields).collect(),
    })
}

/// Imports `path` into `table` and returns what was stored and rejected. `progress` hears
/// the running total of imported rows: zero once the table is there to take them, and then
/// after each batch. Setting `cancel` stops it. Once it
/// started, [`CoreError::NothingImported`] and [`CoreError::ImportCancelled`] leave the
/// table as it was, or without it when the import was to create it.
pub async fn to_table(
    session: &mut dyn Session,
    engine: Engine,
    path: &Path,
    table: &TableId,
    options: ImportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    if engine.speaks_mysql() {
        return Err(CoreError::UnsupportedImport(engine));
    }
    let (reader, names) = Reader::open(path, &options.format, options.header).await?;
    session.execute(begin_statement(engine), 0).await?;
    let target = Target::new(engine, &table.schema, &table.table);
    let loaded = load(session, (reader, names), target, options, cancel, progress).await;
    let failure = match loaded {
        Ok(report) if !cancel.load(Ordering::Relaxed) => match session.execute("commit", 0).await {
            Ok(_) => return Ok(report),
            Err(err) if err.kind == ErrorKind::Server => err.into(),
            Err(err) => return Err(CoreError::ImportUnconfirmed(Box::new(err))),
        },
        Ok(_) => CoreError::ImportCancelled,
        Err(err) => err,
    };
    // Best effort: the import error matters more than a failed rollback.
    let _ = session.execute(rollback_statement(engine), 0).await;
    // A cancelled statement fails in whatever words the server has for it.
    Err(if cancel.load(Ordering::Relaxed) {
        CoreError::ImportCancelled
    } else {
        CoreError::NothingImported(Box::new(failure))
    })
}

async fn load(
    session: &mut dyn Session,
    (mut reader, names): (Reader, Option<Vec<String>>),
    mut target: Target,
    options: ImportOptions,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    let mut batch = Vec::new();
    let mapping;
    if let Some(NewTable::Proposed) = options.create {
        batch = read_up_to(&mut reader, SAMPLE_ROWS, usize::MAX).await?;
        let proposed = propose(target.engine, names, &batch);
        mapping = Mapping::all(Some(proposed.len()));
        session
            .execute(&create_table(&target, &proposed), 0)
            .await?;
        target.created(proposed);
    } else {
        if let Some(NewTable::Designed(draft)) = &options.create {
            session
                .execute(draft.script(target.engine)?.script(), 0)
                .await?;
        }
        if options.columns.is_empty() {
            mapping = Mapping::all(names.as_ref().map(Vec::len));
            target.existing(session, names).await?;
        } else {
            mapping = Mapping::chosen(&options.columns);
            let names = options.columns.into_iter().flatten().collect();
            target.existing(session, Some(names)).await?;
        }
    }
    progress(0);
    let mut report = ImportReport::default();
    loop {
        if batch.is_empty() {
            batch = read_up_to(&mut reader, BATCH_ROWS, STATEMENT_BYTES).await?;
        }
        if batch.is_empty() {
            report.rejected.sort_by_key(|rejection| rejection.line);
            return Ok(report);
        }
        let mut records = Vec::with_capacity(batch.len());
        for record in batch.drain(..) {
            match mapping.place(record) {
                Ok(record) => records.push(record),
                Err(refused) if options.on_error == OnError::SkipAndReport => {
                    report.rejected.push(*refused);
                }
                Err(refused) => return Err(CoreError::ImportRejected(refused)),
            }
        }
        for chunk in records.chunks(BATCH_ROWS) {
            if cancel.load(Ordering::Relaxed) {
                return Err(CoreError::ImportCancelled);
            }
            target
                .insert(session, chunk, options.on_error, &mut report)
                .await?;
            // A session keeps what it sends until asked: here, every row of the file.
            session.take_sent();
            progress(report.imported);
        }
    }
}

/// The next records: no more than `rows`, and none after their values reach `bytes`.
async fn read_up_to(
    reader: &mut Reader,
    rows: usize,
    bytes: usize,
) -> Result<Vec<Record>, CoreError> {
    let mut records = Vec::new();
    let mut read = 0;
    while records.len() < rows && read < bytes {
        let Some(record) = reader.next().await? else {
            break;
        };
        read += record
            .fields
            .iter()
            .flatten()
            .map(String::len)
            .sum::<usize>();
        records.push(record);
    }
    Ok(records)
}

/// Those the file gives, or `column1`, ... for its widest record.
fn column_names(names: Option<Vec<String>>, records: &[Record]) -> Vec<String> {
    names.unwrap_or_else(|| {
        let width = records.iter().map(|r| r.fields.len()).max().unwrap_or(0);
        (1..=width).map(|ix| format!("column{ix}")).collect()
    })
}

fn propose(engine: Engine, names: Option<Vec<String>>, sample: &[Record]) -> Vec<ProposedColumn> {
    column_names(names, sample)
        .into_iter()
        .enumerate()
        .map(|(ix, name)| ProposedColumn {
            sql_type: SqlType::of(
                engine,
                sample.iter().filter_map(|r| r.fields.get(ix)?.as_deref()),
            ),
            name,
        })
        .collect()
}

fn create_table(target: &Target, columns: &[ProposedColumn]) -> String {
    let engine = target.engine;
    // Said on SQL Server: there a column without it takes NULLs or not by session option.
    let null = if engine == Engine::SqlServer {
        " null"
    } else {
        ""
    };
    let definitions: Vec<String> = columns
        .iter()
        .map(|c| {
            let name = ident(engine, &c.name);
            format!("{name} {}{null}", c.sql_type.name(engine))
        })
        .collect();
    format!("create table {} ({})", target.name, definitions.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_session::Scripted;

    fn table() -> TableId {
        TableId {
            schema: "s".into(),
            table: "t".into(),
        }
    }

    #[tokio::test]
    async fn refuses_mysql_and_mariadb_before_sending_anything() {
        for engine in [Engine::MySql, Engine::MariaDb] {
            let mut session = Scripted::default();
            let options = ImportOptions {
                format: Format::Csv,
                header: true,
                create: None,
                columns: Vec::new(),
                on_error: OnError::Abort,
            };
            let path = Path::new("no-such-file.csv");

            let result = to_table(
                &mut session,
                engine,
                path,
                &table(),
                options,
                &AtomicBool::new(false),
                &mut |_| {},
            )
            .await;

            assert!(matches!(result, Err(CoreError::UnsupportedImport(_))));
            assert!(session.sent.is_empty());
        }
    }

    #[tokio::test]
    async fn refuses_the_export_only_formats_before_sending_anything() {
        for format in [
            Format::Markdown,
            Format::Insert(Engine::Postgres),
            Format::Update(Engine::Postgres),
            Format::Where(Engine::Postgres),
        ] {
            let mut session = Scripted::default();
            let options = ImportOptions {
                format: format.clone(),
                header: true,
                create: None,
                columns: Vec::new(),
                on_error: OnError::Abort,
            };
            let path = Path::new("no-such-file");

            let imported = to_table(
                &mut session,
                Engine::Postgres,
                path,
                &table(),
                options,
                &AtomicBool::new(false),
                &mut |_| {},
            )
            .await;
            let sampled = sample(Engine::Postgres, path, &format, true, 1).await;

            assert!(matches!(
                imported,
                Err(CoreError::UnsupportedImportFormat(_))
            ));
            assert!(matches!(
                sampled,
                Err(CoreError::UnsupportedImportFormat(_))
            ));
            assert!(session.sent.is_empty());
        }
    }
}
