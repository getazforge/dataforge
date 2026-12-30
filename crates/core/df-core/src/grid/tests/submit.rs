//! Submitting: the transaction around the pending changes.

use super::*;
use crate::{CoreError, TxMode, TxState};

#[tokio::test]
async fn a_change_that_misses_its_row_rolls_everything_back_and_stays_pending() {
    let mut grid = keyed(0).await;
    grid.insert_row(vec![("id".into(), Some("3".into()))])
        .unwrap();
    let failed = grid.submit().await.unwrap_err();
    assert!(matches!(failed, CoreError::RowChanged { rows: 0, .. }));
    assert_eq!(
        grid.take_sent(),
        ["begin", "insert into s.t (id) values ($1)", "rollback"]
    );
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.failed_change(), Some(0));
}

#[tokio::test]
async fn manual_mode_keeps_the_transaction_and_undoes_a_failed_submit_to_a_savepoint() {
    let mut grid = keyed(1).await;
    grid.set_tx_mode(TxMode::Manual);
    grid.delete_row(0).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    assert_eq!(
        grid.take_sent()[..2],
        ["begin", "delete from s.t where id = $1"]
    );

    grid.delete_row(1).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(
        grid.take_sent()[..3],
        [
            "savepoint df_submit",
            "delete from s.t where id = $1",
            "release savepoint df_submit"
        ]
    );
    grid.commit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert_eq!(grid.take_sent()[0], "commit");
}
