//! MySQL. Every test holds a turn from `turn` while it runs: the script of the whole test
//! database is compared with what is in it, which no other test may change meanwhile.

#[path = "../../../../../drivers/df-driver-mysql/tests/it/support.rs"]
mod support;

mod actions;
mod grid;
mod plan;
mod retype;
mod schema_ddl;
mod table;
mod table_ddl;
mod turn;
mod value_panel;
mod view_ddl;
