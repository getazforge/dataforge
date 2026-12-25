//! The transaction of a query tab and of a table tab after SQL Server fails a statement.
//! They run when `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests.
//! The states expected are what `sqlcmd` shows for the same statements. Each test works
//! in its own table.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "../../../drivers/df-driver-mssql/tests/support/mod.rs"]
mod support;

use df_core::plan::plan_tree;
use df_core::{CoreError, ParamValues, QueryTab, ScriptMode, TableGrid, TxEnd, TxMode, TxState};
use df_driver_api::{Engine, ExecOutcome};
use df_driver_mssql::MssqlSession;
use support::{DropOnExit, rows, run, session, test_server};

/// Creates `dbo.{name}` of this process and returns it with a second session.
async fn table(id: &str) -> Option<(String, DropOnExit, MssqlSession)> {
    let mut other = session().await?;
    let name = format!("df_tx_{}_{id}", std::process::id());
    let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
    let definition = "(id int primary key, qty int)";
    run(&mut other, &format!("create table dbo.{name} {definition}")).await;
    Some((name, cleanup, other))
}

async fn tab(mode: TxMode) -> QueryTab {
    let (config, _) = test_server().unwrap();
    let session = Box::new(session().await.unwrap());
    QueryTab::new(session, &config, mode)
}

async fn manual_tab() -> QueryTab {
    tab(TxMode::Manual).await
}

async fn manual_grid(table: &str) -> TableGrid {
    let session = Box::new(session().await.unwrap());
    let mut grid = TableGrid::open(session, Engine::SqlServer, "dbo", table, 10)
        .await
        .unwrap();
    grid.set_tx_mode(TxMode::Manual);
    grid
}

async fn send(tab: &mut QueryTab, sql: &str) -> Result<(), CoreError> {
    let result = tab.run_statement(sql, &ParamValues::new()).await;
    result.outcome.map(|_| ())
}

async fn ok(tab: &mut QueryTab, sql: &str) {
    send(tab, sql).await.unwrap();
}

/// `id:qty` of every row, as another session sees them.
async fn stored(session: &mut MssqlSession, table: &str) -> Vec<String> {
    let sql = format!("select concat(id, ':', qty) from dbo.{table} order by id");
    let set = rows(session, &sql).await;
    set.rows
        .into_iter()
        .filter_map(|mut r| r.remove(0))
        .collect()
}

fn rolled_back(outcome: Result<(), CoreError>) {
    assert!(
        matches!(outcome, Err(CoreError::RolledBackByServer(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn after_a_server_rollback_the_next_statement_begins_again() {
    let Some((table, _cleanup, mut other)) = table("abort").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    let mut tab = manual_tab().await;
    ok(&mut tab, "set xact_abort on").await;
    ok(&mut tab, &insert(1)).await;

    rolled_back(send(&mut tab, &insert(1)).await);
    assert_eq!(tab.tx_state(), TxState::Idle);

    ok(&mut tab, &insert(2)).await;
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.rollback().await.unwrap();
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_failure_the_server_survives_leaves_the_transaction_to_commit() {
    let Some((table, _cleanup, mut other)) = table("unique").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let mut tab = manual_tab().await;
    ok(&mut tab, "set xact_abort off").await;
    ok(&mut tab, &insert).await;

    let failed = send(&mut tab, &insert).await;
    assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);

    tab.commit().await.unwrap();
    assert_eq!(stored(&mut other, &table).await, ["1:1"]);
}

/// SQL Server does not keep an uncommittable transaction past its batch: it rolls it back
/// with error 3998.
#[tokio::test]
async fn a_transaction_doomed_in_a_try_block_is_gone_when_the_batch_ends() {
    let Some((table, _cleanup, mut other)) = table("doomed").await else {
        return;
    };
    let mut tab = manual_tab().await;
    ok(&mut tab, &format!("insert into dbo.{table} values (1, 1)")).await;

    let doom = format!(
        "begin try insert into dbo.{table} values (2, convert(int, 'abc')) end try \
         begin catch end catch"
    );
    let failed = send(&mut tab, &doom).await.unwrap_err();
    assert_eq!(
        failed.driver_error().and_then(|e| e.code.as_deref()),
        Some("3998")
    );
    assert!(matches!(failed, CoreError::RolledBackByServer(_)));
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_transaction_a_failed_batch_opened_is_shown_and_can_be_rolled_back() {
    let Some((table, _cleanup, mut other)) = table("batch").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let begins_first = format!("begin transaction\n{insert}\n{insert}");
    // Here the `begin` follows the error, past where the driver stops reading.
    let begins_after = format!("raiserror('no', 16, 1)\nbegin transaction\n{insert}");
    // Manual mode would begin before `raiserror`, not inside the batch.
    let cases = [
        (TxMode::Auto, &begins_first),
        (TxMode::Auto, &begins_after),
        (TxMode::Manual, &begins_first),
    ];
    for (mode, batch) in cases {
        let mut tab = tab(mode).await;
        let failed = send(&mut tab, batch).await;
        assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{batch}");

        tab.rollback().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::Idle);
        assert!(stored(&mut other, &table).await.is_empty());
    }
}

#[tokio::test]
async fn a_failed_batch_the_server_rolled_back_leaves_no_transaction() {
    let Some((table, _cleanup, mut other)) = table("batch_abort").await else {
        return;
    };
    let insert = format!("insert into dbo.{table} values (1, 1)");
    let mut tab = tab(TxMode::Auto).await;
    ok(&mut tab, "set xact_abort on").await;

    let failed = send(&mut tab, &format!("begin transaction\n{insert}\n{insert}")).await;
    assert!(matches!(failed, Err(CoreError::Driver(_))), "{failed:?}");
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert!(stored(&mut other, &table).await.is_empty());
}

#[tokio::test]
async fn a_rollback_to_a_savepoint_keeps_the_transaction_and_to_its_name_ends_it() {
    let Some((table, _cleanup, mut other)) = table("savepoint").await else {
        return;
    };
    let insert = |id: u8| format!("insert into dbo.{table} values ({id}, {id})");
    for mode in [TxMode::Auto, TxMode::Manual] {
        let mut tab = tab(mode).await;
        ok(&mut tab, "begin transaction outer_tx").await;
        ok(&mut tab, &insert(1)).await;
        ok(&mut tab, "save transaction point").await;
        ok(&mut tab, &insert(2)).await;

        ok(&mut tab, "rollback tran point").await;
        assert_eq!(tab.tx_state(), TxState::InTransaction);

        ok(&mut tab, "rollback transaction outer_tx").await;
        assert_eq!(tab.tx_state(), TxState::Idle);
        assert!(stored(&mut other, &table).await.is_empty());
    }
}

#[tokio::test]
async fn a_commit_of_a_nested_transaction_leaves_it_open() {
    let Some((table, _cleanup, mut other)) = table("nested").await else {
        return;
    };
    for (id, mode) in [(1, TxMode::Auto), (2, TxMode::Manual)] {
        let mut tab = tab(mode).await;
        ok(&mut tab, "begin transaction").await;
        ok(&mut tab, "begin transaction inner_tx").await;
        ok(
            &mut tab,
            &format!("insert into dbo.{table} values ({id}, {id})"),
        )
        .await;

        ok(&mut tab, "commit transaction inner_tx").await;
        assert_eq!(tab.tx_state(), TxState::InTransaction);
        ok(&mut tab, "commit").await;
        assert_eq!(tab.tx_state(), TxState::Idle);

        ok(&mut tab, "begin tran").await;
        ok(&mut tab, "begin tran").await;
        tab.commit().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::InTransaction);
        tab.commit().await.unwrap();
        assert_eq!(tab.tx_state(), TxState::Idle);
    }
    assert_eq!(stored(&mut other, &table).await, ["1:1", "2:2"]);
}

#[tokio::test]
async fn a_block_runs_inside_the_manual_transaction() {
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

#[tokio::test]
async fn a_statement_that_cannot_be_explained_keeps_the_transaction_open() {
    let Some((table, _cleanup, _other)) = table("explain").await else {
        return;
    };
    let mut tab = manual_tab().await;
    ok(&mut tab, &format!("insert into dbo.{table} values (1, 1)")).await;

    let statement = format!("select nope from dbo.{table}");
    assert!(
        plan_tree(Engine::SqlServer, &mut tab, &statement)
            .await
            .is_err()
    );
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.commit().await.unwrap();
}

#[tokio::test]
async fn a_submit_after_a_server_rollback_runs_in_a_new_transaction() {
    let Some((table, _cleanup, mut other)) = table("grid").await else {
        return;
    };
    run(
        &mut other,
        &format!("insert into dbo.{table} values (1, 1), (2, 2)"),
    )
    .await;
    let mut grid = manual_grid(&table).await;
    grid.edit_cell(0, "qty", Some("10".into())).unwrap();
    grid.submit().await.unwrap();

    // The conversion rolls back the whole transaction, the first submit with it.
    grid.edit_cell(1, "qty", Some("abc".into())).unwrap();
    rolled_back(grid.submit().await);
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert_eq!(grid.window().rows[0][1].as_deref(), Some("1"));
    assert_eq!(grid.pending().len(), 1);

    grid.revert(0);
    grid.edit_cell(1, "qty", Some("20".into())).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    grid.rollback().await.unwrap();
    assert_eq!(stored(&mut other, &table).await, ["1:1", "2:2"]);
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

#[tokio::test]
async fn a_script_in_one_transaction_stops_where_a_block_ends_it() {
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

#[tokio::test]
async fn a_script_in_one_transaction_stops_where_a_batch_ends_its_transaction() {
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
