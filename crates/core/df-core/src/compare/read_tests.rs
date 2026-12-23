//! What comparing sends, against a scripted session.

use df_driver_api::Engine;

use super::compare_schemas;
use crate::test_session::Scripted;
use crate::{CoreError, TxState};

#[tokio::test]
async fn an_open_transaction_is_refused_before_anything_is_sent() {
    for state in [TxState::InTransaction, TxState::Failed] {
        let mut session = Scripted::default();
        let refused = compare_schemas(Engine::Postgres, &mut session, state, "a", "b").await;
        assert!(
            matches!(refused, Err(CoreError::CompareInTransaction)),
            "{state:?}: {refused:?}"
        );
        assert!(session.sent.is_empty(), "{state:?}: {:?}", session.sent);
    }
}

#[tokio::test]
async fn schemas_are_read_in_a_transaction_that_is_rolled_back() {
    let mut session = Scripted::default();
    compare_schemas(Engine::Postgres, &mut session, TxState::Idle, "a", "b")
        .await
        .expect("both schemas exist");
    assert_eq!(
        session.sent,
        [
            "list schemas",
            "begin read only",
            "set local search_path to pg_catalog",
            "list a",
            "list b",
            "rollback",
        ]
    );
}
