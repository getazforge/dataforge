//! The transaction of a query tab and of a table tab after SQL Server fails a statement.
//! They run when `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests.
//! The states expected are what `sqlcmd` shows for the same statements. Each test works
//! in its own table.

mod batches;
mod grid;
mod nesting;
mod rollback;

use super::support::session;
use super::tx_support::tab;
use df_core::{CoreError, ParamValues, QueryTab, TableGrid, TxMode};
use df_driver_api::Engine;

async fn manual_tab() -> QueryTab {
    tab(TxMode::Manual).await
}

async fn manual_grid(table: &str) -> TableGrid {
    let session = Box::new(session().await.unwrap());
    let mut grid = TableGrid::open(session, Engine::SqlServer, "dbo", table, 10)
        .await
        .unwrap();
    grid.set_tx_mode(TxMode::Manual);
    grid
}

async fn send(tab: &mut QueryTab, sql: &str) -> Result<(), CoreError> {
    let result = tab.run_statement(sql, &ParamValues::new()).await;
    result.outcome.map(|_| ())
}

async fn ok(tab: &mut QueryTab, sql: &str) {
    send(tab, sql).await.unwrap();
}

fn rolled_back(outcome: Result<(), CoreError>) {
    assert!(
        matches!(outcome, Err(CoreError::RolledBackByServer(_))),
        "{outcome:?}"
    );
}
