//! Changing the WHERE and ORDER BY of a table tab from the grid. Both stay the text the
//! user can type: what is there is read as far as it takes to add to it, and kept.

mod condition;
mod order;

use df_driver_api::Engine;
use df_sql::Code;
use df_sql::lexer::TokenKind;

use crate::schema::dialect;
pub use condition::{Comparison, and_condition, reads_back};
pub use order::{Direction, Order};

/// `text` with the end that [`read`] looks for.
fn closed(text: &str) -> String {
    format!("{text}\n;")
}

/// The tokens of a [`closed`] clause, the last of them the `;` that closes it. `None` when
/// something in it is left open or ends the statement, so that nothing can be added, and
/// for an engine without SQL.
fn read(engine: Engine, closed: &str) -> Option<Code<'_>> {
    let (code, balanced) = Code::read_as(dialect::of(engine).ok()?, closed);
    let end = (0..code.len()).find(|&at| code.kind(at) == Some(TokenKind::Semicolon));
    (balanced && end.is_some_and(|end| end + 1 == code.len())).then_some(code)
}
