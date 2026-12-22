//! SQL text handling that needs no database: lexing, statement splitting and quoting.
//! PostgreSQL dialect first; other dialects are added when their drivers land.

pub mod ddl;
pub mod lexer;
pub mod params;
pub mod quote;
pub mod requalify;
pub mod splitter;

pub use params::{Placeholders, placeholders};
pub use requalify::requalify;
pub use splitter::{Statement, split, statement_at};
