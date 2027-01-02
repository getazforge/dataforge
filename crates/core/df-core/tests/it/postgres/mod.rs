//! PostgreSQL. Each test works in a schema of its own or only reads the seed data.

mod actions;
mod compare;
mod completion;
pub(crate) mod copy;
mod ddl_tunnel;
mod design;
mod diagram;
mod dump_trusted;
mod dump_tunnel;
mod export_formats;
mod isolation;
mod lookups;
mod partition_ddl;
mod plan_tree;
mod table_ddl;
mod tunnel_alone;
mod view_ddl;

use df_driver_api::SslMode;
use df_sql::quote::quoted_ident;

/// A schema of a test's own, dropped with this value so that a failing test leaves none.
struct SchemaGuard {
    port_variable: &'static str,
    ssl_mode: SslMode,
    name: String,
}

impl SchemaGuard {
    /// For a schema on the server of `DF_TEST_PG_PORT`.
    fn new(name: &str) -> Self {
        Self::on("DF_TEST_PG_PORT", SslMode::Disable, name)
    }

    fn on(port_variable: &'static str, ssl_mode: SslMode, name: &str) -> Self {
        Self {
            port_variable,
            ssl_mode,
            name: name.to_owned(),
        }
    }
}

impl Drop for SchemaGuard {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let (port_variable, ssl_mode) = (self.port_variable, self.ssl_mode.clone());
        let sql = format!("drop schema if exists {} cascade", quoted_ident(&self.name));
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                if let Some(mut session) = copy::connect(port_variable, ssl_mode).await {
                    session.execute(&sql, 0).await.expect(&sql);
                }
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("the test's schema was not dropped");
        }
    }
}
