//! What an import tells at its end: the rows stored, and those refused.

use std::fmt;

use df_driver_api::{DriverError, ErrorKind};

use super::reader::Record;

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
    /// For the value `ix` of `record`, which is none of the type `type_name` of `column`.
    pub(super) fn of_value(record: &Record, ix: usize, column: &str, type_name: &str) -> Self {
        let value = record.fields.get(ix).cloned().flatten();
        let message = format!(
            "invalid {type_name} `{}`",
            value.as_deref().unwrap_or_default()
        );
        Self {
            line: record.line,
            column: Some(column.to_owned()),
            value,
            error: DriverError::new(ErrorKind::Server, message),
        }
    }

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
