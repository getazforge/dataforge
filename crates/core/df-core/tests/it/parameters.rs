//! `:name` parameters of a script, bound by each engine. The SQLite test uses a file of
//! its own; a server's runs when its `DF_TEST_*_PORT` is set. No test writes anything.

use df_core::{OnError, ParamValues, QueryTab, ScriptMode, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session};

use crate::failed_commit::{pg, pg_config, sqlite, sqlite_config};
use crate::mssql::support as mssql;
use crate::mysql::support as mysql;

/// A name used twice, a NULL, a cast and a value that reads as SQL.
async fn binds(session: Box<dyn Session>, config: &ConnectionConfig) {
    let mut tab = QueryTab::new(session, config, TxMode::Auto);
    let values: ParamValues = [
        ("word".to_owned(), Some("x' or '1'='1".to_owned())),
        ("nothing".to_owned(), None),
    ]
    .into();
    let script = "select :word, :nothing, :word;\nselect ':word', :word";

    let run = tab
        .run_script_with(script, &values, ScriptMode::PerStatement(OnError::Stop))
        .await;

    let rows: Vec<_> = run
        .statements
        .iter()
        .map(|statement| match &statement.outcome {
            Ok(ExecOutcome::Rows(set)) => set.rows[0].clone(),
            other => panic!("{}: {other:?}", config.engine),
        })
        .collect();
    let word = values["word"].clone();
    assert_eq!(
        rows,
        [
            vec![word.clone(), None, word.clone()],
            vec![Some(":word".to_owned()), word],
        ],
        "{}",
        config.engine
    );
}

#[tokio::test]
async fn sqlite_binds_them() {
    let config = sqlite_config("parameters");
    binds(sqlite(&config).await, &config).await;
}

#[tokio::test]
async fn postgres_binds_them_and_places_an_error_in_the_written_text() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    binds(pg(&config, &password).await, &config).await;

    let mut tab = QueryTab::new(pg(&config, &password).await, &config, TxMode::Auto);
    let sql = "select :a_long_name::text, no_such_column";
    let values: ParamValues = [("a_long_name".to_owned(), None)].into();
    let result = tab.run_statement(sql, &values).await;

    let error = result.outcome.expect_err("there is no such column");
    let position = error.driver_error().and_then(|error| error.position);
    let written = sql.find("no_such_column").map(|at| at as u32 + 1);
    assert_eq!(position, written);
}

#[tokio::test]
async fn mysql_and_mariadb_bind_them() {
    for engine in [Engine::MySql, Engine::MariaDb] {
        let Some((config, password)) = mysql::server_of(engine, false) else {
            continue;
        };
        let session = df_driver_mysql::connect(&config, Some(&password)).await;
        binds(Box::new(session.expect("connects")), &config).await;
    }
}

#[tokio::test]
async fn sql_server_binds_them() {
    let (Some((config, _)), Some(session)) = (mssql::test_server(), mssql::session().await) else {
        return;
    };
    binds(Box::new(session), &config).await;
}
