//! The table of its own that each of `df-core`'s live MySQL tests works in, on top of
//! what the driver's tests share.

use df_driver_mysql::MySqlSession;

use super::support::{DropOnExit, run, session};

/// A table of one test run, the guard that drops it and a session beside the one under
/// test. `None` without a server.
pub async fn table(id: &str, definition: &str) -> Option<(String, DropOnExit, MySqlSession)> {
    let mut other = session().await?;
    let table = format!("df_it_{id}_{}", std::process::id());
    let cleanup = DropOnExit::new([format!("table {table}")]);
    run(&mut other, &format!("create table {table} {definition}")).await;
    Some((table, cleanup, other))
}
