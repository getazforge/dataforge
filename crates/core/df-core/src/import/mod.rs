//! Imports a CSV, TSV or JSON file into a table (IOX-002). Delimited files are read and
//! inserted in batches, so memory holds one batch whatever the size of the file. The
//! import runs in one transaction: it is stored whole, or, with
//! [`OnError::SkipAndReport`], without the rows the server rejected.

mod infer;
mod insert;
mod reader;

use std::fmt;
use std::path::Path;

use df_driver_api::{DriverError, ErrorKind, Session};
use df_sql::quote;

pub use infer::SqlType;
use insert::Insert;
use reader::{Reader, Record};

use crate::{CoreError, Format};

/// Rows per INSERT.
const BATCH_ROWS: usize = 500;
/// Records read to propose column types.
const SAMPLE_ROWS: usize = 1_000;
const SAVEPOINT: &str = "df_import";

#[derive(Clone, Copy, Debug)]
pub struct ImportOptions {
    pub format: Format,
    /// The first record holds the column names (CSV and TSV).
    pub header: bool,
    /// Create the table, with the proposed column types, before inserting.
    pub create_table: bool,
    pub on_error: OnError,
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

/// The columns a new table would get: names from the header (or `column1`, ...) and
/// types from the first records.
pub async fn preview(
    path: &Path,
    format: Format,
    header: bool,
) -> Result<Vec<ProposedColumn>, CoreError> {
    let (mut reader, names) = Reader::open(path, format, header).await?;
    let sample = read_up_to(&mut reader, SAMPLE_ROWS).await?;
    Ok(propose(names, &sample))
}

/// Imports `path` into `schema.table` and returns what was stored and rejected.
/// `progress` hears the running total of imported rows after each batch.
pub async fn to_table(
    session: &mut dyn Session,
    path: &Path,
    schema: &str,
    table: &str,
    options: ImportOptions,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    let (reader, names) = Reader::open(path, options.format, options.header).await?;
    let target = quote::qualified(schema, table);
    session.execute("begin", 0).await?;
    match load(session, reader, names, &target, options, progress).await {
        Ok(report) => {
            session.execute("commit", 0).await?;
            Ok(report)
        }
        Err(err) => {
            // Best effort: the import error matters more than a failed rollback.
            let _ = session.execute("rollback", 0).await;
            Err(err)
        }
    }
}

async fn load(
    session: &mut dyn Session,
    mut reader: Reader,
    mut columns: Option<Vec<String>>,
    target: &str,
    options: ImportOptions,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    let mut batch = Vec::new();
    if options.create_table {
        batch = read_up_to(&mut reader, SAMPLE_ROWS).await?;
        let proposed = propose(columns, &batch);
        session.execute(&create_table(target, &proposed), 0).await?;
        columns = Some(proposed.into_iter().map(|c| c.name).collect());
    }
    let mut report = ImportReport::default();
    loop {
        batch.extend(read_up_to(&mut reader, BATCH_ROWS.saturating_sub(batch.len())).await?);
        if batch.is_empty() {
            return Ok(report);
        }
        for chunk in batch.chunks(BATCH_ROWS) {
            insert(
                session,
                target,
                columns.as_deref(),
                chunk,
                options.on_error,
                &mut report,
            )
            .await?;
            progress(report.imported);
        }
        batch.clear();
    }
}

async fn read_up_to(reader: &mut Reader, max: usize) -> Result<Vec<Record>, CoreError> {
    let mut records = Vec::new();
    while records.len() < max {
        match reader.next().await? {
            Some(record) => records.push(record),
            None => break,
        }
    }
    Ok(records)
}

fn propose(names: Option<Vec<String>>, sample: &[Record]) -> Vec<ProposedColumn> {
    let names = names.unwrap_or_else(|| {
        let width = sample.iter().map(|r| r.fields.len()).max().unwrap_or(0);
        (1..=width).map(|ix| format!("column{ix}")).collect()
    });
    names
        .into_iter()
        .enumerate()
        .map(|(ix, name)| ProposedColumn {
            sql_type: SqlType::of(sample.iter().filter_map(|r| r.fields.get(ix)?.as_deref())),
            name,
        })
        .collect()
}

fn create_table(target: &str, columns: &[ProposedColumn]) -> String {
    let definitions: Vec<String> = columns
        .iter()
        .map(|c| format!("{} {}", quote::ident(&c.name), c.sql_type.name()))
        .collect();
    format!("create table {target} ({})", definitions.join(", "))
}

async fn insert(
    session: &mut dyn Session,
    target: &str,
    columns: Option<&[String]>,
    records: &[Record],
    on_error: OnError,
    report: &mut ImportReport,
) -> Result<(), CoreError> {
    let statement = Insert::new(target, columns, records);
    if on_error == OnError::Abort {
        session.execute(&statement.sql, 0).await.map_err(|err| {
            CoreError::ImportRejected(Box::new(rejection(&statement, records, columns, err)))
        })?;
        report.imported += records.len() as u64;
        return Ok(());
    }
    if try_insert(session, &statement).await?.is_ok() {
        report.imported += records.len() as u64;
        return Ok(());
    }
    // The batch failed: insert its records one by one to keep the good ones.
    for record in records {
        let single = Insert::new(target, columns, std::slice::from_ref(record));
        match try_insert(session, &single).await? {
            Ok(()) => report.imported += 1,
            Err(err) => report.rejected.push(rejection(
                &single,
                std::slice::from_ref(record),
                columns,
                err,
            )),
        }
    }
    Ok(())
}

/// Runs `statement` under a savepoint. A server rejection is rolled back and returned
/// as the inner error; anything else, such as a lost connection, stops the import.
async fn try_insert(
    session: &mut dyn Session,
    statement: &Insert,
) -> Result<Result<(), DriverError>, CoreError> {
    session
        .execute(&format!("savepoint {SAVEPOINT}"), 0)
        .await?;
    match session.execute(&statement.sql, 0).await {
        Ok(_) => {
            session
                .execute(&format!("release savepoint {SAVEPOINT}"), 0)
                .await?;
            Ok(Ok(()))
        }
        Err(err) if err.kind == ErrorKind::Server => {
            session
                .execute(&format!("rollback to savepoint {SAVEPOINT}"), 0)
                .await?;
            Ok(Err(err))
        }
        Err(err) => Err(err.into()),
    }
}

fn rejection(
    statement: &Insert,
    records: &[Record],
    columns: Option<&[String]>,
    error: DriverError,
) -> Rejection {
    let cell = error.position.and_then(|p| statement.cell_at(p));
    let record = &records[cell.map_or(0, |(row, _)| row)];
    let column = cell.map(|(_, col)| match columns.and_then(|c| c.get(col)) {
        Some(name) => name.clone(),
        None => format!("column{}", col + 1),
    });
    Rejection {
        line: record.line,
        column,
        value: cell.and_then(|(_, col)| record.fields.get(col).cloned().flatten()),
        error,
    }
}
