//! MariaDB, where it differs from MySQL or shares a path worth proving on it. They run when
//! `DF_TEST_MARIADB_PORT` is set, with the variables of the driver's tests. Each test works
//! in tables of its own.

mod design;
mod diagram;
mod grid;
mod isolation;
mod plan;
mod table;

use df_driver_api::{Engine, ExecOutcome, Row};
use df_driver_mysql::MySqlSession;

use crate::mysql::support::{DropOnExit, run, var};

fn database() -> String {
    var("DF_TEST_MARIADB_DB", "shop")
}

/// The name of a table of this run, and the guard that drops it. It does not exist yet.
fn table_name(id: &str) -> (String, DropOnExit) {
    let table = format!("df_it_{id}_{}", std::process::id());
    let cleanup = DropOnExit::on(Engine::MariaDb, [format!("table {table}")]);
    (table, cleanup)
}

async fn rows(session: &mut MySqlSession, sql: &str) -> Vec<Row> {
    match run(session, sql).await {
        ExecOutcome::Rows(set) => set.rows,
        ExecOutcome::Command { .. } => panic!("`{sql}` returned no rows"),
    }
}
