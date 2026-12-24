//! The transaction of a query tab and of a table tab after SQL Server fails a statement.
//! They run when `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests.
//! The states expected are what `sqlcmd` shows for the same statements. Each test works
//! in its own table.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "../../../drivers/df-driver-mssql/tests/support/mod.rs"]
mod support;

use df_core::plan::plan_tree;
use df_core::{CoreError, ParamValues, QueryTab, TableGrid, TxMode, TxState};
use df_driver_api::Engine;
use df_driver_mssql::MssqlSession;
use support::{DropOnExit, rows, run, session, test_server};

/// Creates `dbo.{name}` of this process and returns it with a second session.
async fn table(id: &str) -> Option<(String, DropOnExit, MssqlSession)> {
    let mut other = session().await?;
    let name = format!("df_tx_{}_{id}", std::process::id());
    let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
    let definition = "(id int primary key, qty int)";
    run(&mut other, &format!("create table dbo.{name} {definition}")).await;
    Some((name, cleanup, other))
}

async fn tab(mode: TxMode) -> QueryTab {
    let (config, _) = test_server().unwrap();
    let session = Box::new(session().await.unwrap());
    QueryTab::new(session, &config, mode)
}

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

/// `id:qty` of every row, as another session sees them.
async fn stored(session: &mut MssqlSession, table: &str) -> Vec<String> {
    let sql = format!("select concat(id, ':', qty) from dbo.{table} order by id");
    let set = rows(session, &sql).await;
    set.rows
        .into_iter()
        .filter_map(|mut r| r.remove(0))
        .collect()
}

fn rolled_back(outcome: Result<(), CoreError>) {
    assert!(
        matches!(outcome, Err(CoreError::RolledBackByServer(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn after_a_server_rollback_the_next_statement_begins_again() {
    let Some((table, _cleanup, mut other)) = table("abort").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    let mut tab = manual_tab().await;
    ok(&mut tab, "set xact_abort on").await;
    ok(&mut tab, &insert(1)).await;

    rolled_back(send(&mut tab, &insert(1)).await);
    assert_eq!(tab.tx_state(), TxState::Idle);

    ok(&mut tab, &insert(2)).await;
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.rollback().await.unwrap();
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_failure_the_server_survives_leaves_the_transaction_to_commit() {
    let Some((table, _cleanup, mut other)) = table("unique").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let mut tab = manual_tab().await;
    ok(&mut tab, "set xact_abort off").await;
    ok(&mut tab, &insert).await;

    let failed = send(&mut tab, &insert).await;
    assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);

    tab.commit().await.unwrap();
    assert_eq!(stored(&mut other, &table).await, ["1:1"]);
}

/// SQL Server does not keep an uncommittable transaction past its batch: it rolls it back
/// with error 3998.
#[tokio::test]
async fn a_transaction_doomed_in_a_try_block_is_gone_when_the_batch_ends() {
    let Some((table, _cleanup, mut other)) = table("doomed").await else {
        return;
    };
    let mut tab = manual_tab().await;
    ok(&mut tab, &format!("insert into dbo.{table} values (1, 1)")).await;

    let doom = format!(
        "begin try insert into dbo.{table} values (2, convert(int, 'abc')) end try \
         begin catch end catch"
    );
    let failed = send(&mut tab, &doom).await.unwrap_err();
    assert_eq!(
        failed.driver_error().and_then(|e| e.code.as_deref()),
        Some("3998")
    );
    assert!(matches!(failed, CoreError::RolledBackByServer(_)));
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_transaction_a_failed_batch_opened_is_shown_and_can_be_rolled_back() {
    let Some((table, _cleanup, mut other)) = table("batch").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let begins_first = format!("begin transaction\n{insert}\n{insert}");
    // Here the `begin` follows the error, past where the driver stops reading.
    let begins_after = format!("raiserror('no', 16, 1)\nbegin transaction\n{insert}");
    // Manual mode would begin before `raiserror`, not inside the batch.
    let cases = [
        (TxMode::Auto, &begins_first),
        (TxMode::Auto, &begins_after),
        (TxMode::Manual, &begins_first),
    ];
    for (mode, batch) in cases {
        let mut tab = tab(mode).await;
        let failed = send(&mut tab, batch).await;
        assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{batch}");

        tab.rollback().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::Idle);
        assert!(stored(&mut other, &table).await.is_empty());
    }
}

#[tokio::test]
async fn a_failed_batch_the_server_rolled_back_leaves_no_transaction() {
    let Some((table, _cleanup, mut other)) = table("batch_abort").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let mut tab = tab(TxMode::Auto).await;
    ok(&mut tab, "set xact_abort on").await;

    let failed = send(&mut tab, &format!("begin transaction\n{insert}\n{insert}")).await;
    assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_rollback_to_a_savepoint_keeps_the_transaction_and_to_its_name_ends_it() {
    let Some((table, _cleanup, mut other)) = table("savepoint").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    for mode in [TxMode::Auto, TxMode::Manual] {
        let mut tab = tab(mode).await;
        ok(&mut tab, "begin transaction outer_tx").await;
        ok(&mut tab, &insert(1)).await;
        ok(&mut tab, "save transaction point").await;
        ok(&mut tab, &insert(2)).await;

        ok(&mut tab, "rollback tran point").await;
        assert_eq!(tab.tx_state(), TxState::InTransaction);

        ok(&mut tab, "rollback transaction outer_tx").await;
        assert_eq!(tab.tx_state(), TxState::Idle);
        assert!(stored(&mut other, &table).await.is_empty());
    }
}

#[tokio::test]
async fn a_commit_of_a_nested_transaction_leaves_it_open() {
    let Some((table, _cleanup, mut other)) = table("nested").await else {
        return;
    };
    for (id, mode) in [(1, TxMode::Auto), (2, TxMode::Manual)] {
        let mut tab = tab(mode).await;
        ok(&mut tab, "begin transaction").await;
        ok(&mut tab, "begin transaction inner_tx").await;
        ok(
            &mut tab,
            &format!("insert into dbo.{table} values ({id}, {id})"),
        )
        .await;

        ok(&mut tab, "commit transaction inner_tx").await;
        assert_eq!(tab.tx_state(), TxState::InTransaction);
        ok(&mut tab, "commit").await;
        assert_eq!(tab.tx_state(), TxState::Idle);

        ok(&mut tab, "begin tran").await;
        ok(&mut tab, "begin tran").await;
        tab.commit().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::InTransaction);
        tab.commit().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::Idle);
    }
    assert_eq!(stored(&mut other, &table).await, ["1:1", "2:2"]);
}

#[tokio::test]
async fn a_block_runs_inside_the_manual_transaction() {
    let Some((table, _cleanup, mut other)) = table("block").await else {
        return;
    };
    let mut tab = manual_tab().await;
    let block = format!("begin insert into dbo.{table} values (1, 1) end");
    ok(&mut tab, &block).await;
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    plan_tree(Engine::SqlServer, &mut tab, &block)
        .await
        .unwrap();
    tab.rollback().await.unwrap();
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_statement_that_cannot_be_explained_keeps_the_transaction_open() {
    let Some((table, _cleanup, _other)) = table("explain").await else {
        return;
    };
    let mut tab = manual_tab().await;
    ok(&mut tab, &format!("insert into dbo.{table} values (1, 1)")).await;

    let statement = format!("select nope from dbo.{table}");
    assert!(
        plan_tree(Engine::SqlServer, &mut tab, &statement)
            .await
            .is_err()
    );
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.commit().await.unwrap();
}

#[tokio::test]
async fn a_submit_after_a_server_rollback_runs_in_a_new_transaction() {
    let Some((table, _cleanup, mut other)) = table("grid").await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} values (1, 1), (2, 2)"),
    )
    .await;
    let mut grid = manual_grid(&table).await;
    grid.edit_cell(0, "qty", Some("10".into())).unwrap();
    grid.submit().await.unwrap();

    // The conversion rolls back the whole transaction, the first submit with it.
    grid.edit_cell(1, "qty", Some("abc".into())).unwrap();
    rolled_back(grid.submit().await);
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert_eq!(grid.window().rows[0][1].as_deref(), Some("1"));
    assert_eq!(grid.pending().len(), 1);

    grid.revert(0);
    grid.edit_cell(1, "qty", Some("20".into())).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    grid.rollback().await.unwrap();
    assert_eq!(stored(&mut other, &table).await, ["1:1", "2:2"]);
}
