//! Transaction control inside blocks, batches, procedures and dynamic SQL.

use super::{manual_tab, ok, send};
use crate::mssql::support::{DropOnExit, catalog_turn, rows, run};
use crate::mssql::tx_support::{stored, tab, table};
use df_core::plan::plan_tree;
use df_core::{CoreError, ParamValues, QueryTab, TxMode, TxState};
use df_driver_api::{Engine, ExecOutcome};
use df_driver_mssql::MssqlSession;

#[tokio::test]
async fn a_block_runs_inside_the_manual_transaction() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("block").await else {
        return;
    };
    let mut tab = manual_tab().await;
    let block = format!("begin insert into dbo.{table} values (1, 1) end");
    ok(&mut tab, &block).await;
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    plan_tree(Engine::SqlServer, &mut tab, &block)
        .await
        .unwrap();
    tab.rollback().await.unwrap();
    assert!(stored(&mut other, &table).await.is_empty());
}

/// A tab inside a transaction that has inserted row 1.
async fn tab_in_transaction(mode: TxMode, table: &str) -> QueryTab {
    let mut tab = tab(mode).await;
    if mode == TxMode::Auto {
        ok(&mut tab, "begin transaction").await;
    }
    ok(&mut tab, &format!("insert into dbo.{table} values (1, 1)")).await;
    tab
}

#[tokio::test]
async fn a_block_that_ends_the_transaction_leaves_the_tab_idle() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("inside_end").await else {
        return;
    };
    let caught = format!(
        "begin try insert into dbo.{table} values (1, 1) end try begin catch rollback end catch"
    );
    let cases: [(&str, &[&str]); 2] = [(&caught, &[]), ("if @@trancount > 0 commit", &["1:1"])];
    for mode in [TxMode::Auto, TxMode::Manual] {
        for (sql, kept) in cases {
            run(&mut other, &format!("delete from dbo.{table}")).await;
            let mut tab = tab_in_transaction(mode, &table).await;

            ok(&mut tab, sql).await;
            assert_eq!(tab.tx_state(), TxState::Idle, "{mode:?}: {sql}");
            assert_eq!(stored(&mut other, &table).await, kept, "{mode:?}: {sql}");
        }
    }
}

#[tokio::test]
async fn a_batch_that_opens_a_transaction_from_inside_shows_it() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("inside_open").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    for mode in [TxMode::Auto, TxMode::Manual] {
        for opening in ["if 1 = 1 begin transaction", "select 1 begin tran"] {
            let mut tab = tab(mode).await;
            ok(&mut tab, opening).await;
            assert_eq!(
                tab.tx_state(),
                TxState::InTransaction,
                "{mode:?}: {opening}"
            );

            ok(&mut tab, &insert).await;
            tab.rollback().await.unwrap();
            assert!(stored(&mut other, &table).await.is_empty());
        }
    }
}

/// SQL Server answers each with error 266: the transaction count changed.
#[tokio::test]
async fn procedures_and_dynamic_sql_that_move_the_transaction_are_noticed() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("inside_exec").await else {
        return;
    };
    let procedure = |kind: &str| format!("dbo.{table}_{kind}");
    let _procedures = DropOnExit::new(
        ["commit", "rollback", "begin"].map(|k| format!("procedure {}", procedure(k))),
    );
    for (kind, body) in [
        ("commit", "commit"),
        ("rollback", "rollback"),
        ("begin", "begin transaction"),
    ] {
        let create = format!("create procedure {} as {body}", procedure(kind));
        run(&mut other, &create).await;
    }
    let ending: [(String, &[&str]); 4] = [
        (format!("exec {}", procedure("commit")), &["1:1"]),
        (format!("exec {}", procedure("rollback")), &[]),
        ("exec ('commit')".to_owned(), &["1:1"]),
        // Without `exec`, only the error makes the tab ask.
        (procedure("commit"), &["1:1"]),
    ];
    let opening = [
        format!("exec {}", procedure("begin")),
        "exec ('begin transaction')".to_owned(),
    ];
    let code = |outcome: Result<(), CoreError>| {
        let error = outcome.unwrap_err();
        assert!(matches!(error, CoreError::Driver(_)), "{error:?}");
        error.driver_error().and_then(|e| e.code.clone())
    };
    for mode in [TxMode::Auto, TxMode::Manual] {
        for (sql, kept) in &ending {
            run(&mut other, &format!("delete from dbo.{table}")).await;
            let mut tab = tab_in_transaction(mode, &table).await;

            assert_eq!(code(send(&mut tab, sql).await).as_deref(), Some("266"));
            assert_eq!(tab.tx_state(), TxState::Idle, "{mode:?}: {sql}");
            assert_eq!(stored(&mut other, &table).await, *kept, "{mode:?}: {sql}");
        }
        for sql in &opening {
            let mut tab = tab(mode).await;
            assert_eq!(code(send(&mut tab, sql).await).as_deref(), Some("266"));
            assert_eq!(tab.tx_state(), TxState::InTransaction, "{mode:?}: {sql}");
            tab.rollback().await.unwrap();
        }
    }
}

/// The `@@trancount` of the tab's session, read from outside: a manual tab would begin a
/// transaction to be asked.
async fn open_count(other: &mut MssqlSession, spid: &str) -> String {
    let sql = format!(
        "select open_transaction_count from sys.dm_exec_sessions where session_id = {spid}"
    );
    rows(other, &sql).await.rows[0][0].clone().unwrap()
}

/// A tab and its server process id.
async fn tab_with_spid(mode: TxMode) -> (QueryTab, String) {
    let mut tab = tab(TxMode::Auto).await;
    let result = tab
        .run_statement("select @@spid", &ParamValues::new())
        .await;
    let Ok(ExecOutcome::Rows(set)) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    tab.set_tx_mode(mode).unwrap();
    (tab, set.rows[0][0].clone().unwrap())
}

#[tokio::test]
async fn a_batch_that_starts_with_transaction_control_and_goes_on_shows_what_is_left() {
    let _turn = catalog_turn().await;
    let Some((table, _cleanup, mut other)) = table("leading").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let committed = format!("begin transaction {insert} commit");
    let kept = format!("begin tran update dbo.{table} set qty = 9 if @@error <> 0 rollback");
    let undone = format!("begin tran {insert} if @@error = 0 rollback");
    // Whether a transaction is open before the batch, and `@@trancount` after it.
    let cases: [(bool, &str, &str); 7] = [
        (false, &committed, "0"),
        (true, &committed, "1"),
        (false, &kept, "1"),
        (false, &undone, "0"),
        (true, &undone, "0"),
        (true, "commit begin transaction", "1"),
        (true, "rollback begin tran", "1"),
    ];
    for mode in [TxMode::Auto, TxMode::Manual] {
        for (open, sql, count) in cases {
            run(&mut other, &format!("delete from dbo.{table}")).await;
            let (mut tab, spid) = tab_with_spid(mode).await;
            if open {
                ok(&mut tab, "begin transaction").await;
            }

            ok(&mut tab, sql).await;
            let server = open_count(&mut other, &spid).await;
            assert_eq!(server, count, "{mode:?}, open {open}: {sql}");
            assert_eq!(
                tab.tx_state().is_open(),
                server != "0",
                "{mode:?}, open {open}: {sql}"
            );
            tab.rollback().await.unwrap();
        }
    }
}
