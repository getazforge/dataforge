use df_core::{Isolation, QueryTab, TxMode};
use df_driver_api::Engine;

use crate::isolation::each_level_is_read_back;
use crate::mysql::support::{server_of, session};

#[tokio::test]
async fn a_session_takes_each_isolation_level() {
    let Some(session) = session().await else {
        return;
    };
    let (config, _) = server_of(Engine::MySql, false).expect("the session was opened with it");
    let tab = QueryTab::new(Box::new(session), &config, TxMode::Manual);
    let levels = [
        (Isolation::Serializable, "SERIALIZABLE"),
        (Isolation::ReadUncommitted, "READ-UNCOMMITTED"),
        (Isolation::ReadCommitted, "READ-COMMITTED"),
        (Isolation::RepeatableRead, "REPEATABLE-READ"),
        (Isolation::Serializable, "SERIALIZABLE"),
        (Isolation::DatabaseDefault, "REPEATABLE-READ"),
    ];
    each_level_is_read_back(tab, "select @@transaction_isolation", &levels).await;
}
