use df_driver_api::{ConnectionConfig, SslMode};

use super::*;
use crate::TxMode;
use crate::test_session::Scripted;

/// A tab in manual mode, so that anything sent would show a `begin` too.
pub(in crate::plan) fn tab(engine: Engine) -> QueryTab {
    let config = ConnectionConfig {
        name: "scripted".to_owned(),
        engine,
        host: String::new(),
        host_addr: None,
        port: 0,
        user: None,
        database: String::new(),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    QueryTab::new(Box::new(Scripted::default()), &config, TxMode::Manual)
}

async fn refusal(engine: Engine, statement: &str, options: ExplainOptions) -> String {
    let mut tab = tab(engine);
    let refused = raw_plan(engine, &mut tab, statement, options).await;
    assert_eq!(tab.take_sent(), Vec::<String>::new());
    refused.expect_err("refused").to_string()
}

#[tokio::test]
async fn mysql_is_sent_its_own_explain() {
    let mut tab = tab(Engine::MySql);

    let plan = raw_plan(
        Engine::MySql,
        &mut tab,
        "select ';' from t;",
        ExplainOptions::default(),
    )
    .await;

    plan.expect("sent");
    let sent = tab.take_sent();
    assert_eq!(
        sent.last().map(String::as_str),
        Some("explain format=tree select ';' from t;")
    );
}

#[tokio::test]
async fn more_than_one_statement_is_refused_before_anything_is_sent() {
    for engine in [Engine::Postgres, Engine::MySql] {
        let refused = refusal(engine, "select 1; delete from t", ExplainOptions::default()).await;

        assert_eq!(refused, "explain takes one statement: select only one");
    }
}

#[tokio::test]
async fn an_engine_without_a_plan_is_refused_before_anything_is_sent() {
    let cases = [
        (Engine::MariaDb, "MariaDB"),
        (Engine::Sqlite, "SQLite"),
        (Engine::SqlServer, "SQL Server"),
        (Engine::MongoDb, "MongoDB"),
        (Engine::Redis, "Redis"),
    ];
    for (engine, name) in cases {
        let refused = refusal(engine, "select 1", ExplainOptions::default()).await;

        assert_eq!(refused, format!("`explain` is not supported on {name}"));
    }
}

#[tokio::test]
async fn mysql_refuses_to_leave_costs_out() {
    let options = ExplainOptions {
        costs: false,
        ..ExplainOptions::default()
    };

    let refused = refusal(Engine::MySql, "select 1", options).await;

    assert_eq!(refused, "`costs off` is not supported on MySQL");
}
