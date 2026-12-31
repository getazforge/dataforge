//! SQL text handling that needs no database: lexing, statement splitting and quoting.
//! PostgreSQL dialect first; other dialects are added when their drivers land.

pub mod affected;
pub mod command_line;
pub mod ddl;
pub mod dialect;
pub mod explain;
pub mod format;
pub mod keywords;
pub mod lexer;
pub mod loss;
pub mod mongo;
pub mod params;
pub mod quote;
pub mod refactor;
pub mod references;
pub mod requalify;
pub mod secrets;
pub mod splitter;
pub mod writes;

pub use dialect::Dialect;
pub use loss::{Loss, losses};
pub use params::{Placeholders, has_lone_parameter, parameters, placeholder, placeholders};
pub use refactor::Code;
pub use requalify::requalify;
pub use secrets::mask_secrets;
pub use splitter::{Statement, split, split_as, statement_at, statement_at_as};
pub use writes::may_write;
