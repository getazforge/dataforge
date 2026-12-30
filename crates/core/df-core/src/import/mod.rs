//! Imports a CSV, TSV or JSON file into a table (IOX-002). Delimited files are read and
//! inserted in batches, so memory holds one batch whatever the size of the file. The
//! import runs in one transaction: it is stored whole, or, with
//! [`OnError::SkipAndReport`], without the rows the server rejected.

mod infer;
mod insert;
mod mssql;
mod reader;
mod rows;

use std::fmt;
use std::path::Path;

use df_driver_api::{DriverError, Engine, Session};

pub use infer::SqlType;
use insert::ident;
pub(crate) use insert::{Insert, Written};
use reader::Reader;
pub(crate) use reader::Record;
use rows::Target;

use crate::query::{begin_statement, rollback_statement};
use crate::{CoreError, Format};

/// Rows per INSERT.
const BATCH_ROWS: usize = 500;
/// Records read to propose column types.
const SAMPLE_ROWS: usize = 1_000;

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub format: Format,
    /// The first record holds the column names (CSV and TSV: a described format says
    /// so itself).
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
/// types of `engine` from the first records.
pub async fn preview(
    engine: Engine,
    path: &Path,
    format: Format,
    header: bool,
) -> Result<Vec<ProposedColumn>, CoreError> {
    let (mut reader, names) = Reader::open(path, &format, header).await?;
    let sample = read_up_to(&mut reader, SAMPLE_ROWS).await?;
    Ok(propose(engine, names, &sample))
}

/// Imports `path` into `schema.table` and returns what was stored and rejected.
/// `progress` hears the running total of imported rows after each batch.
pub async fn to_table(
    session: &mut dyn Session,
    engine: Engine,
    path: &Path,
    schema: &str,
    table: &str,
    options: ImportOptions,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    if engine.speaks_mysql() {
        return Err(CoreError::UnsupportedImport(engine));
    }
    let (reader, names) = Reader::open(path, &options.format, options.header).await?;
    session.execute(begin_statement(engine), 0).await?;
    let target = Target::new(engine, schema, table);
    match load(session, reader, names, target, options, progress).await {
        Ok(report) => {
            session.execute("commit", 0).await?;
            Ok(report)
        }
        Err(err) => {
            // Best effort: the import error matters more than a failed rollback.
            let _ = session.execute(rollback_statement(engine), 0).await;
            Err(err)
        }
    }
}

async fn load(
    session: &mut dyn Session,
    mut reader: Reader,
    names: Option<Vec<String>>,
    mut target: Target,
    options: ImportOptions,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<ImportReport, CoreError> {
    let mut batch = Vec::new();
    if options.create_table {
        batch = read_up_to(&mut reader, SAMPLE_ROWS).await?;
        let proposed = propose(target.engine, names, &batch);
        session
            .execute(&create_table(&target, &proposed), 0)
            .await?;
        target.created(proposed);
    } else {
        target.existing(session, names).await?;
    }
    let mut report = ImportReport::default();
    loop {
        batch.extend(read_up_to(&mut reader, BATCH_ROWS.saturating_sub(batch.len())).await?);
        if batch.is_empty() {
            return Ok(report);
        }
        for chunk in batch.chunks(BATCH_ROWS) {
            target
                .insert(session, chunk, options.on_error, &mut report)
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

fn propose(engine: Engine, names: Option<Vec<String>>, sample: &[Record]) -> Vec<ProposedColumn> {
    let names = names.unwrap_or_else(|| {
        let width = sample.iter().map(|r| r.fields.len()).max().unwrap_or(0);
        (1..=width).map(|ix| format!("column{ix}")).collect()
    });
    names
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

    #[tokio::test]
    async fn refuses_mysql_and_mariadb_before_sending_anything() {
        for engine in [Engine::MySql, Engine::MariaDb] {
            let mut session = Scripted::default();
            let options = ImportOptions {
                format: Format::Csv,
                header: true,
                create_table: false,
                on_error: OnError::Abort,
            };
            let path = Path::new("no-such-file.csv");

            let result = to_table(&mut session, engine, path, "s", "t", options, &mut |_| {}).await;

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
                create_table: false,
                on_error: OnError::Abort,
            };
            let path = Path::new("no-such-file");

            let imported = to_table(
                &mut session,
                Engine::Postgres,
                path,
                "s",
                "t",
                options,
                &mut |_| {},
            )
            .await;
            let previewed = preview(Engine::Postgres, path, format, true).await;

            assert!(matches!(
                imported,
                Err(CoreError::UnsupportedImportFormat(_))
            ));
            assert!(matches!(
                previewed,
                Err(CoreError::UnsupportedImportFormat(_))
            ));
            assert!(session.sent.is_empty());
        }
    }
}
