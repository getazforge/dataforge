use df_driver_api::Engine;

use super::*;
use crate::query::scripted::scripted_tab;
use crate::{ParamValues, TxMode};

#[tokio::test]
async fn switches_only_to_a_known_schema() {
    // The schema asked for, and the statement sent when it exists.
    let cases = [
        ("sales", Some("set search_path to sales")),
        ("Order Data", Some("set search_path to \"Order Data\"")),
        ("Sales", None),
        ("sales; drop table t", None),
    ];
    for (schema, sent) in cases {
        let mut tab = scripted_tab(Engine::Postgres, TxMode::Manual, &[]);
        let switched = tab.switch_schema(schema).await;
        match sent {
            Some(_) => assert!(switched.is_ok(), "{schema}"),
            None => assert!(
                matches!(switched, Err(CoreError::UnknownSchema(_))),
                "{schema}"
            ),
        }
        assert_eq!(tab.current_schema(), sent.map(|_| schema), "{schema}");
        assert_eq!(tab.take_sent(), Vec::from_iter(sent), "{schema}");
        // In manual mode the switch must not leave a transaction behind.
        assert!(!tab.tx_state().is_open(), "{schema}");
    }
}

#[tokio::test]
async fn refuses_to_switch_inside_a_transaction() {
    let mut tab = scripted_tab(Engine::Postgres, TxMode::Manual, &[]);
    tab.switch_schema("sales")
        .await
        .expect("no transaction yet");
    tab.run_statement("select 1", &ParamValues::new()).await;
    tab.take_sent();

    let refused = tab.switch_schema("Order Data").await;
    assert!(matches!(refused, Err(CoreError::SchemaSwitchInTransaction)));
    assert_eq!(tab.current_schema(), Some("sales"));
    assert!(tab.take_sent().is_empty());

    tab.rollback().await.expect("scripted rollback");
    assert!(tab.switch_schema("Order Data").await.is_ok());
}
