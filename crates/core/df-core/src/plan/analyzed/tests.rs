use super::*;
use crate::plan::raw::tests::tab;

#[tokio::test]
async fn a_statement_that_cannot_be_analyzed_is_refused_before_anything_is_sent() {
    let cases = [
        (Engine::Postgres, "select 1; delete from t"),
        (Engine::MySql, "select 1; delete from t"),
        (Engine::MariaDb, "select 1; delete from t"),
        (Engine::Sqlite, "select 1"),
        (Engine::SqlServer, "select 1"),
    ];
    for (engine, statement) in cases {
        let mut tab = tab(engine);

        let refused = analyzed_plan(engine, &mut tab, statement).await;

        assert!(refused.is_err(), "{engine}: {refused:?}");
        assert_eq!(tab.take_sent(), Vec::<String>::new(), "{engine}");
    }
}

#[tokio::test]
async fn a_mysql_without_json_versions_analyzes_once_as_text() {
    // The scripted session answers the question about the version with nothing.
    let mut tab = tab(Engine::MySql);

    let plan = analyzed_plan(Engine::MySql, &mut tab, "delete from t").await;

    assert!(plan.expect("sent").tree.is_err());
    let sent = tab.take_sent();
    let runs: Vec<_> = sent.iter().filter(|sql| sql.contains("delete")).collect();
    assert_eq!(runs, ["explain analyze format=tree delete from t"]);
}
