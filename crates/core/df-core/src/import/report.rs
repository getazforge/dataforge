//! What an import tells at its end: the rows stored, and those refused.

use std::fmt;

use df_driver_api::{DriverError, ErrorKind};

use super::reader::Record;

/// Rejections a report keeps: a whole file can be refused, and memory has to hold them.
pub const REJECTIONS_KEPT: usize = 1_000;

#[derive(Debug, Default)]
pub struct ImportReport {
    pub imported: u64,
    /// The first [`REJECTIONS_KEPT`], by line.
    pub rejected: Vec<Rejection>,
    /// How many there were.
    pub total_rejected: u64,
}

impl ImportReport {
    pub(super) fn reject(&mut self, rejection: Rejection) {
        self.total_rejected += 1;
        self.rejected.push(rejection);
    }

    /// Called after each batch, which rejects its rows in any order.
    pub(super) fn keep_first(&mut self) {
        self.rejected.sort_by_key(|rejection| rejection.line);
        self.rejected.truncate(REJECTIONS_KEPT);
    }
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
