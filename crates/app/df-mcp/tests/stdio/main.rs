//! An MCP client over stdio against `dataforge-mcp`: listing, describing, reading, the
//! writes that are refused, the limits, a timeout, and no password in anything it says.
//!
//! SQLite runs always and drives the real binary. A server engine runs when its port is
//! set (`DF_TEST_PG_PORT`, `DF_TEST_MYSQL_PORT`, `DF_TEST_MARIADB_PORT`,
//! `DF_TEST_MSSQL_PORT`: the `dfaudit` containers). Those need a password, and no test
//! touches the real keychain, so this executable then is the server too, with the
//! password in memory: the same `serve` as the binary's.

// `cfg(test)` is not set without the test harness, which is what allows these.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod checks;
mod client;
mod data;
mod engines;
mod more_tools;
mod server;
mod sources;
mod writes;

/// Set for the child that serves: its configuration folder.
const SERVE: &str = "DF_MCP_TEST_SERVE";

#[tokio::main]
async fn main() {
    if let Some(config_dir) = std::env::var_os(SERVE) {
        server::run(config_dir.into()).await;
        return;
    }
    engines::sqlite().await;
    for engine in engines::SERVERS {
        engines::server(engine).await;
    }
}
