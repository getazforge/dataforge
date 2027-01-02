//! PostgreSQL schemas and databases of a test's own, dropped also when it fails.

use df_driver_api::SslMode;
use df_sql::quote::quoted_ident;

use crate::postgres::copy::connect;

/// Runs its drop statement when dropped, so that a failing test leaves nothing behind.
pub(crate) struct DropGuard {
    port_variable: &'static str,
    ssl_mode: SslMode,
    sql: String,
}

impl DropGuard {
    /// For a schema on the server of `DF_TEST_PG_PORT`.
    pub(crate) fn schema(name: &str) -> Self {
        Self::schema_on("DF_TEST_PG_PORT", SslMode::Disable, name)
    }

    pub(crate) fn schema_on(port_variable: &'static str, ssl_mode: SslMode, name: &str) -> Self {
        Self {
            port_variable,
            ssl_mode,
            sql: format!("drop schema if exists {} cascade", quoted_ident(name)),
        }
    }

    /// For a database on the server of `DF_TEST_PG_PORT`, whoever is still connected to it.
    pub(crate) fn database(name: &str) -> Self {
        Self {
            port_variable: "DF_TEST_PG_PORT",
            ssl_mode: SslMode::Disable,
            sql: format!(
                "drop database if exists {} with (force)",
                quoted_ident(name)
            ),
        }
    }
}

impl Drop for DropGuard {
    /// On its own thread and runtime: `drop` cannot await the test's. It blocks the test's
    /// thread, so a test that can fail inside a transaction needs a multi-thread runtime,
    /// where its connection still closes and releases the locks.
    fn drop(&mut self) {
        let (port_variable, ssl_mode) = (self.port_variable, self.ssl_mode.clone());
        let sql = self.sql.clone();
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                if let Some(mut session) = connect(port_variable, ssl_mode).await {
                    session.execute(&sql, 0).await.expect(&sql);
                }
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("`{}` failed", self.sql);
        }
    }
}
