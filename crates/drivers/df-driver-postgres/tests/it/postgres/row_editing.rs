//! What editing rows in place relies on: enum labels, the row locator and bound bytes.

use df_driver_api::{ExecOutcome, Param, Session};

use super::driver::{rows, run, session};

#[tokio::test]
async fn describes_enum_labels_and_the_row_locator() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_loc_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    for ddl in [
        "create schema {s}",
        "create type {s}.mood as enum ('sad', 'ok', 'happy')",
        "create table {s}.keyless (label text, mood {s}.mood)",
        "create table {s}.parts (at date) partition by range (at)",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }

    let keyless = s.describe_table(&schema, "keyless").await.unwrap();
    assert_eq!(keyless.row_locator.as_deref(), Some("ctid"));
    assert!(keyless.columns[0].enum_labels.is_empty());
    assert_eq!(keyless.columns[1].enum_labels, ["sad", "ok", "happy"]);
    let parts = s.describe_table(&schema, "parts").await.unwrap();
    assert_eq!(parts.row_locator, None);

    run(&mut s, &format!("drop schema {schema} cascade")).await;
}

#[tokio::test]
async fn a_row_locator_read_as_text_binds_back_to_exactly_one_row() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_tid_{}", std::process::id());
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    run(&mut s, &format!("create schema {schema}")).await;
    let table = format!("{schema}.t");
    run(&mut s, &format!("create table {table} (label text)")).await;
    run(
        &mut s,
        &format!("insert into {table} values ('dup'), ('dup')"),
    )
    .await;

    let located = rows(run(&mut s, &format!("select ctid, * from {table}")).await);
    assert_eq!(located[0][0].as_deref(), Some("(0,1)"));
    let update = format!("update {table} set label = $1 where ctid = $2");
    let params = [
        Some(Param::Text("one".to_owned())),
        located[0][0].clone().map(Param::Text),
    ];
    let outcome = s.execute_with_params(&update, &params, 0).await.unwrap();
    assert_eq!(outcome, ExecOutcome::Command { rows_affected: 1 });

    let labels = rows(run(&mut s, &format!("select label from {table} order by label")).await);
    assert_eq!(labels, [[Some("dup".to_owned())], [Some("one".to_owned())]]);
    run(&mut s, &format!("drop schema {schema} cascade")).await;
}

#[tokio::test]
async fn bytes_are_bound_into_a_bytea_and_nothing_else() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "create temporary table df_it_bytes (data bytea)").await;
    let bytes = [Some(Param::Bytes(vec![0x00, 0x27, 0x5C, 0xFF]))];
    let insert = "insert into df_it_bytes values ($1)";
    let outcome = s.execute_with_params(insert, &bytes, 0).await.unwrap();
    assert_eq!(outcome, ExecOutcome::Command { rows_affected: 1 });
    let stored = rows(run(&mut s, "select data from df_it_bytes").await);
    assert_eq!(stored, [[Some("\\x00275cff".to_owned())]]);

    // An integer would read the same four bytes as its own binary form.
    let sql = "select $1::int";
    assert!(s.execute_with_params(sql, &bytes, 1).await.is_err());
    let after = rows(run(&mut s, "select 1").await);
    assert_eq!(after, [[Some("1".to_owned())]]);
}
