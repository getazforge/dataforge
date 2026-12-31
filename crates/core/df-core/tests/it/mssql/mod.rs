//! SQL Server. Every test holds `support::catalog_turn` while it runs: creating, altering
//! and dropping objects locks catalog rows, which another test's catalog reads need, and
//! SQL Server ends one of the two as a deadlock victim.

#[path = "../../../../../drivers/df-driver-mssql/tests/it/support.rs"]
pub(crate) mod support;

mod actions;
mod completion;
mod design;
mod grid;
mod import;
mod isolation;
mod plan;
mod schema;
mod tx;
mod tx_script;
mod tx_support;
mod view;
