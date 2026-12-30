//! Submitting a table tab.

use super::{manual_grid, rolled_back};
use crate::mssql::support::{catalog_turn, run};
use crate::mssql::tx_support::{stored, table};
use df_core::TxState;

#[tokio::test]
async fn a_submit_after_a_server_rollback_runs_in_a_new_transaction() {
    let _turn = catalog_turn().await;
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
