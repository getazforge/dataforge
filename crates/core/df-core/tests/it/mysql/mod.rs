//! MySQL. Every test holds a turn from `turn` while it runs: the script of the whole test
//! database is compared with what is in it, which no other test may change meanwhile.

#[path = "../../../../../drivers/df-driver-mysql/tests/it/support.rs"]
// MariaDB's tests use it too: the driver is the same.
pub(crate) mod support;

mod actions;
mod completion;
mod design;
mod grid;
pub(crate) mod import;
mod isolation;
mod plan;
mod retype;
mod schema_ddl;
pub(crate) mod table;
mod table_ddl;
pub(crate) mod turn;
mod value_panel;
mod view_ddl;
