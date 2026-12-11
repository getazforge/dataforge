use df_driver_api::{DriverError, Engine};
use forge_secrets::SecretError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Driver(#[from] DriverError),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("no stored password for connection `{0}`")]
    MissingPassword(String),
    #[error("{0} connections are not supported yet")]
    UnsupportedEngine(Engine),
    #[error("table {0} was not found")]
    TableNotFound(String),
    #[error("row {0} is beyond the end of the table")]
    RowOutOfRange(u64),
    #[error("unexpected result: {0}")]
    UnexpectedResult(String),
    #[error("the export was cancelled")]
    ExportCancelled,
    #[error("line {line}: {reason}")]
    MalformedFile { line: u64, reason: String },
    #[error("{0}")]
    ImportRejected(Box<crate::import::Rejection>),
}

impl CoreError {
    /// The driver error behind this one, if any: the UI shows its code and position.
    pub fn driver_error(&self) -> Option<&DriverError> {
        match self {
            Self::Driver(err) => Some(err),
            Self::ImportRejected(rejection) => Some(&rejection.error),
            _ => None,
        }
    }
}
