//! The part of the MongoDB shell's language DataForge reads and writes: one expression
//! that starts at `db`, with literal arguments. The grid builds its statements in it, the
//! console sends what the user typed, and the driver runs both.

mod cell;
mod effects;
mod lexer;
mod operation;
mod parse;
mod site;
mod split;
mod value;

pub use cell::{CellError, MIXED, UNKNOWN, common_type};
pub use effects::{losses, may_write};
pub use operation::{Call, Operation};
pub use site::{Place, Site, site};
pub use split::{split, statement_at};
pub use value::{Value, quoted};

/// Why a text is not an expression this module reads.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SyntaxError {
    pub message: String,
    /// The byte where reading stopped.
    pub at: usize,
}

impl SyntaxError {
    fn new(message: impl Into<String>, at: usize) -> Self {
        Self {
            message: message.into(),
            at,
        }
    }
}

/// The expression that names a collection from any database.
pub fn collection(database: &str, name: &str) -> String {
    format!(
        "db.getSiblingDB({}).getCollection({})",
        value::quoted(database),
        value::quoted(name)
    )
}
