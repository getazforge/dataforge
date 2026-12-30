//! Statements that fail: what the server rolls back and what stays open.

use super::{manual_tab, ok, rolled_back, send};
use crate::mssql::support::catalog_turn;
use crate::mssql::tx_support::{stored, tab, table};
use df_core::plan::plan_tree;
use df_core::{CoreError, TxMode, TxState};
use df_driver_api::Engine;

#[tokio::test]
async fn after_a_server_rollback_the_next_statement_begins_again() {
    let _turn = catalog_turn().await;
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
    let _turn = catalog_turn().await;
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
    let _turn = catalog_turn().await;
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
    let _turn = catalog_turn().await;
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
    let _turn = catalog_turn().await;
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
async fn a_statement_that_cannot_be_explained_keeps_the_transaction_open() {
    let _turn = catalog_turn().await;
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
