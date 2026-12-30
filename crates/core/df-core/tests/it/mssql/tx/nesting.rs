//! Savepoints and nested transactions.

use super::ok;
use crate::mssql::support::catalog_turn;
use crate::mssql::tx_support::{stored, tab, table};
use df_core::{TxMode, TxState};

#[tokio::test]
async fn a_rollback_to_a_savepoint_keeps_the_transaction_and_to_its_name_ends_it() {
    let _turn = catalog_turn().await;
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
    let _turn = catalog_turn().await;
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
