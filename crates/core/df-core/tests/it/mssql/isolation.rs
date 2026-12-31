use df_core::{Isolation, TxMode};

use super::support::{self, catalog_turn};
use super::tx_support::tab;
use crate::isolation::each_level_is_read_back;

#[tokio::test]
async fn a_session_takes_each_isolation_level() {
    let _turn = catalog_turn().await;
    if support::test_server().is_none() {
        return;
    }
    // As `sys.dm_exec_sessions` numbers them.
    let levels = [
        (Isolation::Serializable, "4"),
        (Isolation::ReadUncommitted, "1"),
        (Isolation::ReadCommitted, "2"),
        (Isolation::RepeatableRead, "3"),
        (Isolation::Serializable, "4"),
        (Isolation::DatabaseDefault, "2"),
    ];
    let read = "select transaction_isolation_level from sys.dm_exec_sessions \
                where session_id = @@spid";
    each_level_is_read_back(tab(TxMode::Manual).await, read, &levels).await;
}
