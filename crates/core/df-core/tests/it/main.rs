//! `df-core`'s integration tests in one binary. A module per engine, so that `-- mysql::`
//! runs one engine's tests; those of more than one engine are at the top.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod clauses;
mod copy;
mod design;
mod diagram;
mod draft;
mod failed_commit;
mod full_text;
mod guard;
mod import;
mod isolation;
mod manual_tx;
mod mariadb;
mod mongodb;
mod mssql;
mod mysql;
mod parameters;
mod postgres;
mod related;
mod saved_formats;
mod savepoint;
mod script_commit;
mod sqlite;
mod xlsx;
