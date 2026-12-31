use df_core::{Isolation, TxMode};

use super::plan_tree::tab;
use crate::isolation::each_level_is_read_back;

#[tokio::test]
async fn a_session_takes_each_isolation_level() {
    let Some(tab) = tab(TxMode::Manual).await else {
        return;
    };
    let levels = [
        (Isolation::Serializable, "serializable"),
        (Isolation::RepeatableRead, "repeatable read"),
        (Isolation::ReadCommitted, "read committed"),
        (Isolation::Serializable, "serializable"),
        (Isolation::DatabaseDefault, "read committed"),
    ];
    let read = "select current_setting('transaction_isolation')";
    each_level_is_read_back(tab, read, &levels).await;
}
