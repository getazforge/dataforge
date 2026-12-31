//! A script run in one transaction on SQL Server, when a statement of it ends that
//! transaction. They run when `DF_TEST_MSSQL_PORT` is set, with the variables of the
//! driver's tests. Each test works in its own table.

use super::support::{catalog_turn, run, test_server};
use super::tx_support::{stored, tab, table};
use df_core::{ParamValues, ScriptMode, TxEnd, TxMode, TxState};

#[tokio::test]
async fn a_script_in_one_transaction_stops_where_a_block_ends_it() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("inside_script").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    let script = format!("{};\nif @@trancount > 0 commit;\n{}", insert(1), insert(2));
    let mut tab = tab(TxMode::Auto).await;

    let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
    assert!(matches!(run.transaction, Some(TxEnd::Failed(_))), "{run:?}");
    assert_eq!(run.not_run, 1);
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert_eq!(stored(&mut other, &table).await, ["1:1"]);
}

#[tokio::test]
async fn a_script_in_one_transaction_stops_where_a_batch_ends_its_transaction() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("leading_script").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    // The middle batch, whether it ends the script's transaction, what is stored, and
    // whether a transaction is open afterwards.
    let cases: [(String, bool, &[&str], bool); 4] = [
        (
            format!("begin tran {} commit", insert(2)),
            false,
            &["1:1", "2:2", "3:3"],
            false,
        ),
        (
            format!("begin tran {} rollback", insert(2)),
            true,
            &[],
            false,
        ),
        ("commit begin transaction".to_owned(), true, &["1:1"], true),
        ("rollback begin tran".to_owned(), true, &[], true),
    ];
    for (batch, ends, kept, open) in cases {
        run(&mut other, &format!("delete from dbo.{table}")).await;
        let script = format!("{};\n{batch};\n{}", insert(1), insert(3));
        let mut tab = tab(TxMode::Auto).await;

        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
        let stopped = matches!(run.transaction, Some(TxEnd::Failed(_)));
        assert_eq!(stopped, ends, "{batch}: {run:?}");
        assert_eq!(run.not_run, usize::from(ends), "{batch}");
        assert_eq!(tab.tx_state().is_open(), open, "{batch}");
        tab.rollback().await.unwrap();
        assert_eq!(stored(&mut other, &table).await, kept, "{batch}");
    }
}

#[tokio::test]
async fn a_script_in_one_transaction_stops_at_its_own_commit_or_rollback() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("written_end").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    let cases: [(&str, &[&str]); 4] = [
        ("commit", &["1:1"]),
        ("commit tran", &["1:1"]),
        ("rollback", &[]),
        ("rollback transaction", &[]),
    ];
    for (end, kept) in cases {
        run(&mut other, &format!("delete from dbo.{table}")).await;
        let script = format!("{};\n{end};\n{}", insert(1), insert(2));
        let mut tab = tab(TxMode::Auto).await;

        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
        assert!(
            matches!(run.transaction, Some(TxEnd::Failed(_))),
            "{end}: {run:?}"
        );
        assert_eq!((run.succeeded(), run.not_run), (2, 1), "{end}");
        assert_eq!(tab.tx_state(), TxState::Idle, "{end}");
        assert_eq!(stored(&mut other, &table).await, kept, "{end}");
    }
}

#[tokio::test]
async fn a_script_that_ends_with_commit_tran_is_committed_by_the_script() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("own_commit").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    for end in [
        "commit tran",
        "commit transaction",
        "commit transaction [the load]",
    ] {
        run(&mut other, &format!("delete from dbo.{table}")).await;
        let mut tab = tab(TxMode::Auto).await;

        let script = format!("{insert};\n{end};");
        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;

        assert!(
            matches!(run.transaction, Some(TxEnd::CommittedByScript)),
            "{end}: {run:?}"
        );
        assert_eq!(tab.tx_state(), TxState::Idle, "{end}");
        assert_eq!(stored(&mut other, &table).await, ["1:1"], "{end}");
    }
}

/// A `commit tran` that does not compile leaves the transaction open; one with nothing to
/// commit leaves none.
#[tokio::test]
async fn a_failed_commit_tran_shows_what_the_server_holds() {
    if test_server().is_none() {
        return;
    }
    let mut tab = tab(TxMode::Manual).await;
    let params = ParamValues::new();
    assert!(tab.run_statement("select 1", &params).await.outcome.is_ok());

    let result = tab.run_statement("commit tran @undeclared", &params).await;
    assert!(result.outcome.is_err(), "{result:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);

    tab.rollback().await.unwrap();
    let result = tab.run_statement("commit tran", &params).await;
    assert!(result.outcome.is_err(), "{result:?}");
    assert_eq!(tab.tx_state(), TxState::Idle);
}

#[tokio::test]
async fn a_nested_pair_and_a_savepoint_rollback_let_the_script_commit() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("written_kept").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    let script = [
        "begin transaction".to_owned(),
        insert(1),
        "commit transaction".to_owned(),
        "save transaction point".to_owned(),
        insert(2),
        "rollback transaction point".to_owned(),
        insert(3),
    ]
    .join(";\n");
    let mut tab = tab(TxMode::Auto).await;

    let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
    assert!(matches!(run.transaction, Some(TxEnd::Committed)), "{run:?}");
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert_eq!(stored(&mut other, &table).await, ["1:1", "3:3"]);
}
