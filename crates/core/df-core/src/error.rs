use df_driver_api::{DriverError, Engine};
use forge_secrets::SecretError;
use forge_ssh::SshError;

use crate::connection::ProfileError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Driver(Box<DriverError>),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Profile(#[from] ProfileError),
    #[error(transparent)]
    Ssh(#[from] SshError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A file of a DDL data source.
    #[error("could not read {}: {source}", path.display())]
    DdlFile {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("no stored password for connection `{0}`")]
    MissingPassword(String),
    #[error("{0} connections are not supported yet")]
    UnsupportedEngine(Engine),
    /// Refused before anything is sent.
    #[error("DataForge cannot import files into {0} databases yet")]
    UnsupportedImport(Engine),
    /// Refused before anything is read or sent.
    #[error("DataForge cannot import .{0} files")]
    UnsupportedImportFormat(&'static str),
    #[error("table {0} was not found")]
    TableNotFound(String),
    #[error("schema {0} was not found")]
    SchemaNotFound(String),
    #[error("DDL for {0} cannot be generated: only ordinary and partitioned tables are supported")]
    NoDdl(String),
    #[error(
        "DDL for {0} cannot be generated: on MySQL views and partitioned tables are not supported"
    )]
    NotAPlainTable(String),
    #[error("{0} was not found")]
    ObjectNotFound(String),
    #[error("{0} is a materialized view: its query cannot be replaced")]
    NotReplaceable(String),
    #[error("row {0} is beyond the end of the table")]
    RowOutOfRange(u64),
    #[error("unexpected result: {0}")]
    UnexpectedResult(String),
    #[error("the export was cancelled")]
    ExportCancelled,
    /// The limit, in megabytes.
    #[error("over {0} MB is too large to copy: export it to a file")]
    TooLargeToCopy(usize),
    /// The row counts from 1.
    #[error("row {row}, column {column}: a cell of an XLSX file holds up to 32,767 characters")]
    CellTooLong { row: u64, column: String },
    /// The row counts from 1.
    #[error("row {row}: a sheet of an XLSX file holds up to 1,048,576 rows, with its header")]
    SheetFull { row: u64 },
    #[error("could not write the XLSX file: {0}")]
    Xlsx(#[from] rust_xlsxwriter::XlsxError),
    #[error("the compare was cancelled")]
    CompareCancelled,
    #[error("choose the columns that identify a row")]
    NoCompareKey,
    #[error("more than {0} rows have no pair yet: these are too different to compare")]
    TooManyUnmatched(usize),
    #[error("the copy was cancelled and no row of it was stored")]
    CopyCancelled,
    /// Refused before anything is sent.
    #[error("{0} cannot be copied onto itself")]
    CopyOntoItself(String),
    /// Refused before anything is sent.
    #[error("replacing the rows of {0} needs a confirmation that names it")]
    ReplaceNotConfirmed(String),
    /// Refused before anything is sent.
    #[error("no column is chosen to copy")]
    NothingToCopy,
    /// Refused before anything is sent.
    #[error("SQL updates need a table with a primary key and at least one column outside it")]
    NoUpdateKey,
    /// Refused before any tool starts.
    #[error("choose the database to dump: DataForge never dumps every database on its own")]
    NoDatabaseChosen,
    #[error("could not start `{tool}`: {source}")]
    ToolNotStarted {
        tool: String,
        source: std::io::Error,
    },
    /// An external tool ran and reported failure.
    #[error("{0}")]
    ToolFailed(Box<crate::dump::ToolRun>),
    /// Refused before `psql` starts.
    #[error(
        "line {line}: `{command}` could make psql run a program or use a file, so nothing was restored"
    )]
    UnsafeScript { line: u64, command: String },
    /// Refused before the restore tool starts.
    #[error("{} changed after it was read, so nothing was restored", .0.display())]
    ScriptChanged(std::path::PathBuf),
    #[error("line {line}: {reason}")]
    MalformedFile { line: u64, reason: String },
    #[error("{0}")]
    ImportRejected(Box<crate::import::Rejection>),
    /// The import stopped, and the table is as it was.
    #[error("no row was imported: {0}")]
    NothingImported(Box<CoreError>),
    /// The import stopped, and the table it had created, now empty, could not be dropped.
    #[error(
        "no row was imported{}, and the new table {table} is still there: {source}",
        because(failure)
    )]
    NewTableLeft {
        table: String,
        /// `None` when it was cancelled.
        failure: Option<Box<CoreError>>,
        source: Box<DriverError>,
    },
    /// The import stopped, and the table's engine has no transaction to undo.
    #[error(
        "{rows} rows were imported and stay, as the table has no transactions{}",
        because(failure)
    )]
    PartlyImported {
        rows: u64,
        /// `None` when it was cancelled.
        failure: Option<Box<CoreError>>,
    },
    /// The commit was sent and its answer never came.
    #[error("the rows may or may not have been imported, look at the table first: {0}")]
    ImportUnconfirmed(Box<DriverError>),
    #[error("the import was cancelled and no row of it was stored")]
    ImportCancelled,
    /// Blocked before sending; the code is the SQLSTATE the server would return.
    #[error(
        "[25006] `{0}` writes, and the connection is read-only: it was not sent. Turn off the connection's Read-only option to run it."
    )]
    ReadOnly(String),
    #[error("no value for parameter :{0}")]
    MissingParameter(String),
    #[error("{0} cannot bind parameters: quote a :name to send it as text")]
    CannotBind(Engine),
    #[error(
        "a transaction is already open: commit or roll it back before running a script in its own transaction"
    )]
    TransactionOpen,
    #[error("the transaction failed: it can only be rolled back")]
    TransactionFailed,
    /// A statement failed and the server rolled back the whole open transaction with it.
    #[error("{0}. The server rolled the transaction back")]
    RolledBackByServer(Box<DriverError>),
    /// A statement failed and left no transaction, which may have been committed.
    #[error("{0}. The transaction ended: check what was stored")]
    TransactionEnded(Box<DriverError>),
    #[error("a transaction is open: commit or roll it back before comparing schemas")]
    CompareInTransaction,
    #[error("schema {0} does not exist")]
    UnknownSchema(String),
    #[error("a transaction is open: commit or roll it back before switching the schema")]
    SchemaSwitchInTransaction,
    #[error(
        "table {0} has no primary key, and its rows cannot be told apart on the server: it is read-only in the grid"
    )]
    NotEditable(String),
    /// Refused before anything is sent.
    #[error("{engine} cannot {change} on an existing table")]
    UnsupportedChange {
        engine: Engine,
        change: Box<crate::schema::TableChange>,
    },
    /// Refused before anything is sent.
    #[error("changing a column on {0} needs the table as it is on the server")]
    DefinitionNeeded(Engine),
    /// Refused before anything is sent.
    #[error("DataForge cannot change the structure of {0} databases yet")]
    UnsupportedDdl(Engine),
    /// Refused before anything is sent.
    #[error("`{option}` is not supported on {engine}")]
    UnsupportedOption {
        engine: Engine,
        option: &'static str,
    },
    /// Refused while editing, before anything is sent.
    #[error("column {0} holds bytes: write them as 0x followed by pairs of hex digits")]
    InvalidHex(String),
    /// The limit, in megabytes.
    #[error("the file is over {0} MB, too large for a cell")]
    FileTooLarge(u64),
    #[error("the file is not UTF-8 text")]
    FileNotText,
    /// Refused rather than written to a file as the text it is.
    #[error("the cell does not hold bytes in hex")]
    CellNotHex,
    /// Refused while editing, before anything is sent.
    #[error("{0} cannot set a cell to `{1}`")]
    CannotSet(Engine, String),
    /// Refused before anything is sent.
    #[error("DataForge cannot show the plan tree of {0} databases yet")]
    UnsupportedPlanTree(Engine),
    #[error("column {0} does not exist in this table")]
    UnknownColumn(String),
    #[error("column {0} is not part of a foreign key")]
    NoForeignKey(String),
    #[error("column {0} is NULL: the row references no other row")]
    NullReference(String),
    /// Refused before anything is sent.
    #[error("the value of column {0} cannot be looked up")]
    UnreadableReference(String),
    /// Refused while editing, before anything is sent.
    #[error("`{value}` is not a value of {column}; choose one of: {labels}")]
    NotAnEnumLabel {
        column: String,
        value: String,
        labels: String,
    },
    /// Refused before anything is sent.
    #[error("this data source has tables, not keys")]
    NoKeys,
    /// Saving stopped before anything was written.
    #[error("the field {0} changed or was deleted since it was read, so nothing was saved")]
    FieldChanged(String),
    /// Submitting stopped where changes are kept one by one.
    #[error("{kept} of {total} changes were saved, and the next one was not: {}", .source.of_one_change())]
    PartlySubmitted {
        kept: usize,
        total: usize,
        source: Box<CoreError>,
    },
    /// Refused while editing, before anything is sent.
    #[error(transparent)]
    InvalidValue(#[from] df_sql::mongo::CellError),
    /// Refused while editing, before anything is sent.
    #[error("the field `{0}` cannot be edited in the grid: MongoDB would read its name as a path")]
    FieldIsPath(String),
    /// Submitting stopped and nothing it sent was kept.
    #[error(
        "the row changed or was deleted since it was read: `{sql}` changed {rows} rows instead of 1, so nothing was saved"
    )]
    RowChanged { sql: String, rows: u64 },
}

impl From<DriverError> for CoreError {
    fn from(error: DriverError) -> Self {
        Self::Driver(Box::new(error))
    }
}

fn because(failure: &Option<Box<CoreError>>) -> String {
    let failure = failure.as_ref();
    failure.map_or_else(String::new, |failure| format!(" ({failure})"))
}

impl CoreError {
    /// The driver error behind this one, if any: the UI shows its code and position.
    pub fn driver_error(&self) -> Option<&DriverError> {
        match self {
            Self::Driver(err) => Some(err),
            Self::RolledBackByServer(err)
            | Self::TransactionEnded(err)
            | Self::ImportUnconfirmed(err) => Some(err),
            Self::ImportRejected(rejection) => Some(&rejection.error),
            Self::PartlySubmitted { source, .. } | Self::NothingImported(source) => {
                source.driver_error()
            }
            Self::NewTableLeft { failure, .. } | Self::PartlyImported { failure, .. } => {
                failure.as_ref()?.driver_error()
            }
            _ => None,
        }
    }

    /// The error of a change whose submit kept others, so that it does not say that
    /// nothing was saved.
    fn of_one_change(&self) -> String {
        match self {
            Self::RowChanged { .. } => {
                "its row changed or was deleted since it was read".to_owned()
            }
            other => other.to_string(),
        }
    }
}
