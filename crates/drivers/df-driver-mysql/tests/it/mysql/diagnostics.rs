//! Statements that read what the server said about the one before. They run when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests.

use super::warnings::{CAST, TRUNCATED};
use crate::support::{run, session};
use df_driver_api::{ExecOutcome, Session};
use df_driver_mysql::MySqlSession;

const TRUNCATED_ROW: [&str; 3] = [
    "Warning",
    "1292",
    "Truncated incorrect INTEGER value: 'abc'",
];

async fn rows(s: &mut MySqlSession, sql: &str) -> Vec<Vec<String>> {
    let ExecOutcome::Rows(set) = run(s, sql).await else {
        panic!("`{sql}` gave no rows");
    };
    let text = |row: Vec<Option<String>>| row.into_iter().map(Option::unwrap_or_default);
    set.rows
        .into_iter()
        .map(|row| text(row).collect())
        .collect()
}

#[tokio::test]
async fn show_warnings_repeats_the_notice_without_queueing_it_again() {
    let Some(mut s) = session().await else { return };
    run(&mut s, CAST).await;
    assert_eq!(s.take_notices(), [TRUNCATED]);
    s.take_sent();
    // Twice: reading them leaves them there.
    for _ in 0..2 {
        assert_eq!(rows(&mut s, "show warnings").await, [TRUNCATED_ROW]);
        assert_eq!(rows(&mut s, "show count(*) warnings").await, [["1"]]);
    }
    assert!(s.take_notices().is_empty());
    assert_eq!(s.take_sent().len(), 4);
}

#[tokio::test]
async fn the_counts_are_those_of_the_statement_before() {
    let Some(mut s) = session().await else { return };
    run(&mut s, CAST).await;
    assert_eq!(rows(&mut s, "select @@warning_count").await, [["1"]]);
    run(&mut s, CAST).await;
    assert_eq!(rows(&mut s, "select @@error_count;").await, [["0"]]);
}

#[tokio::test]
async fn show_errors_tells_why_the_statement_failed() {
    let Some(mut s) = session().await else { return };
    let failed = s.execute("select * from df_it_missing", 100).await;
    let message = failed.expect_err("no such table").message;
    let expected = [["Error", "1146", message.as_str()]];
    assert_eq!(rows(&mut s, "show errors").await, expected);
    assert_eq!(rows(&mut s, "show count(*) errors").await, [["1"]]);
    // Last: unlike `show`, the server empties the area after a `select` of the count.
    assert_eq!(rows(&mut s, "select @@error_count").await, [["1"]]);
}

#[tokio::test]
async fn get_diagnostics_reads_the_warning() {
    let Some(mut s) = session().await else { return };
    run(&mut s, CAST).await;
    run(
        &mut s,
        "get diagnostics condition 1 @df_it_message = message_text",
    )
    .await;
    assert_eq!(
        rows(&mut s, "select @df_it_message").await,
        [[TRUNCATED_ROW[2]]]
    );
}

#[tokio::test]
async fn two_statements_in_one_text_are_still_refused() {
    let Some(mut s) = session().await else { return };
    for sql in [
        "select 1; select 2",
        "show warnings; select 2",
        "select @@warning_count; select 2",
    ] {
        let error = s.execute(sql, 100).await.expect_err(sql);
        assert_eq!(error.code.as_deref(), Some("1064"), "{sql}: {error}");
    }
}
