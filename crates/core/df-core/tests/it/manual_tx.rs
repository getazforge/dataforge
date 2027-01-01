//! A manual transaction after a failed statement, on the engines whose server keeps it.
//! SQLite uses a file of its own. The MySQL and MariaDB ones run when
//! `DF_TEST_MYSQL_PORT` or `DF_TEST_MARIADB_PORT` is set.

use df_core::{
    CoreError, OnError, ParamValues, QueryTab, ScriptMode, TableGrid, TxEnd, TxMode, TxState,
};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session};
use df_driver_mysql::connect;

use crate::failed_commit::{sqlite, sqlite_config};
use crate::mysql::support::{DropOnExit, server_of};
use crate::mysql::turn::shared_turn;

const SERVERS: [Engine; 2] = [Engine::MySql, Engine::MariaDb];

/// A server's config and password, with a new table of its own in it.
struct Table {
    config: ConnectionConfig,
    password: Option<String>,
    name: String,
}

impl Table {
    async fn session(&self) -> Box<dyn Session> {
        match &self.password {
            None => sqlite(&self.config).await,
            Some(password) => Box::new(connect(&self.config, Some(password)).await.unwrap()),
        }
    }

    async fn tab(&self) -> QueryTab {
        QueryTab::new(self.session().await, &self.config, TxMode::Manual)
    }

    /// The ids another session sees.
    async fn stored(&self) -> Vec<String> {
        let sql = format!("select id from {} order by id", self.name);
        match self.session().await.execute(&sql, 100).await.unwrap() {
            ExecOutcome::Rows(set) => set
                .rows
                .into_iter()
                .map(|r| r[0].clone().unwrap())
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    async fn create(self) -> Self {
        let sql = format!("create table {} (id int primary key, n int)", self.name);
        self.session().await.execute(&sql, 0).await.unwrap();
        self
    }
}

async fn sqlite_table(name: &str) -> Table {
    Table {
        config: sqlite_config(name),
        password: None,
        name: "t".to_owned(),
    }
    .create()
    .await
}

/// `None`, and the test is skipped, where the server's port is not set.
async fn server_table(engine: Engine, name: &str) -> Option<(Table, DropOnExit)> {
    let (config, password) = server_of(engine, false)?;
    let name = format!("df_it_{name}_{}", std::process::id());
    let cleanup = DropOnExit::on(engine, [format!("table {name}")]);
    let table = Table {
        config,
        password: Some(password),
        name,
    };
    Some((table.create().await, cleanup))
}

async fn succeeds(tab: &mut QueryTab, sql: &str) {
    let result = tab.run_statement(sql, &ParamValues::new()).await;
    assert!(result.outcome.is_ok(), "{sql}: {result:?}");
}

/// A failed statement leaves the transaction: what ran before it and after it is stored
/// by the commit, with and without savepoints, typed one by one or in a script.
async fn goes_on_after_a_failure(table: Table) {
    let t = &table.name;
    let mut tab = table.tab().await;
    let insert = |id: u32| format!("insert into {t} (id) values ({id})");

    succeeds(&mut tab, &insert(1)).await;
    let refused = tab.run_statement(&insert(1), &ParamValues::new()).await;
    assert!(refused.outcome.is_err(), "{refused:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    assert!(table.stored().await.is_empty());
    tab.commit().await.unwrap();
    assert_eq!(table.stored().await, ["1"]);

    for sql in [insert(2), "savepoint s".to_owned(), insert(3)] {
        succeeds(&mut tab, &sql).await;
    }
    for sql in [insert(1), "rollback to nowhere".to_owned()] {
        let refused = tab.run_statement(&sql, &ParamValues::new()).await;
        assert!(refused.outcome.is_err(), "{refused:?}");
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{sql}");
    }
    succeeds(&mut tab, "rollback to savepoint s").await;
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.commit().await.unwrap();
    assert_eq!(table.stored().await, ["1", "2"]);

    let script = format!("{}; {}; {};", insert(4), insert(1), insert(5));
    let run = tab
        .run_script(&script, ScriptMode::PerStatement(OnError::Continue))
        .await;
    assert_eq!(run.failed(), 1, "{run:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    tab.commit().await.unwrap();
    assert_eq!(table.stored().await, ["1", "2", "4", "5"]);
}

#[tokio::test]
async fn sqlite_goes_on_after_a_failed_statement() {
    goes_on_after_a_failure(sqlite_table("goes-on").await).await;
}

#[tokio::test]
async fn mysql_and_mariadb_go_on_after_a_failed_statement() {
    let _turn = shared_turn().await;
    for engine in SERVERS {
        let Some((table, _cleanup)) = server_table(engine, "goes_on").await else {
            continue;
        };
        goes_on_after_a_failure(table).await;
    }
}

/// SQLite rolls the whole transaction back where a statement asks it to on a conflict.
#[tokio::test]
async fn sqlite_shows_a_transaction_it_rolled_back() {
    let table = sqlite_table("rolled-back").await;
    let mut tab = table.tab().await;
    let conflict = "insert or rollback into t (id) values (1)";

    succeeds(&mut tab, "insert into t (id) values (1)").await;
    let lost = tab.run_statement(conflict, &ParamValues::new()).await;
    assert!(
        matches!(lost.outcome, Err(CoreError::RolledBackByServer(_))),
        "{lost:?}"
    );
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert!(table.stored().await.is_empty());

    let script = format!("insert into t (id) values (1); {conflict};");
    let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
    assert!(
        matches!(run.transaction, Some(TxEnd::RolledBack)),
        "{run:?}"
    );
    assert!(table.stored().await.is_empty());
}

/// The same under a table grid, which has a savepoint to go back to when submitting into
/// an open transaction.
#[tokio::test]
async fn a_sqlite_grid_shows_a_transaction_it_rolled_back() {
    let table = sqlite_table("grid-rolled-back").await;
    let mut other = table.session().await;
    let trigger = "create trigger stop before insert on t when new.n = 13 \
                   begin select raise(rollback, 'stopped'); end";
    other.execute(trigger, 0).await.unwrap();
    let mut grid = TableGrid::open(table.session().await, Engine::Sqlite, "main", "t", 10)
        .await
        .unwrap();
    grid.set_tx_mode(TxMode::Manual);
    let row =
        |id: &str, n: &str| vec![("id".into(), Some(id.into())), ("n".into(), Some(n.into()))];

    grid.insert_row(row("1", "1")).unwrap();
    grid.submit().await.unwrap();
    grid.insert_row(row("2", "13")).unwrap();
    let lost = grid.submit().await;
    assert!(
        matches!(lost, Err(CoreError::RolledBackByServer(_))),
        "{lost:?}"
    );
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert!(grid.window().rows.is_empty());
    assert!(table.stored().await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn mysql_and_mariadb_show_a_transaction_a_deadlock_rolled_back() {
    let _turn = shared_turn().await;
    for engine in SERVERS {
        let Some((table, _cleanup)) = server_table(engine, "deadlock").await else {
            continue;
        };
        let t = &table.name;
        let mut other = table.session().await;
        let rows = format!("insert into {t} values (1, 0), (2, 0)");
        other.execute(&rows, 0).await.unwrap();
        let (mut first, mut second) = (table.tab().await, table.tab().await);
        let lock = |id: u32| format!("update {t} set n = n + 1 where id = {id}");
        succeeds(&mut first, &lock(1)).await;
        succeeds(&mut second, &lock(2)).await;

        // Each now waits for the other, and the server picks one of them to roll back.
        let (two, one, values) = (lock(2), lock(1), ParamValues::new());
        let (a, b) = tokio::join!(
            first.run_statement(&two, &values),
            second.run_statement(&one, &values)
        );
        let (lost, mut loser, kept, mut winner) = match (&a.outcome, &b.outcome) {
            (Err(_), Ok(_)) => (a, first, b, second),
            _ => (b, second, a, first),
        };
        assert!(kept.outcome.is_ok(), "{engine}: {kept:?}");
        assert!(
            matches!(&lost.outcome, Err(CoreError::RolledBackByServer(e)) if e.code.as_deref() == Some("1213")),
            "{engine}: {lost:?}"
        );
        assert_eq!(loser.tx_state(), TxState::Idle, "{engine}");
        assert_eq!(winner.tx_state(), TxState::InTransaction, "{engine}");

        // The loser's commit has nothing to store, and the winner's stores both rows.
        loser.take_sent();
        loser.commit().await.unwrap();
        assert!(loser.take_sent().is_empty(), "{engine}");
        winner.commit().await.unwrap();
        let sql = format!("select sum(n) from {t}");
        let ExecOutcome::Rows(sum) = other.execute(&sql, 1).await.unwrap() else {
            panic!("{engine}: no rows");
        };
        assert_eq!(sum.rows[0][0].as_deref(), Some("2"), "{engine}");
    }
}

// These tests can end with a transaction still open, which locks the table its cleanup
// drops. The cleanup blocks its thread, so the connection needs another one to close on.

/// With `innodb_rollback_on_timeout` off, its default, a lock timeout undoes only the
/// statement. Reading the server's errors still answers after it was asked.
#[tokio::test(flavor = "multi_thread")]
async fn mysql_and_mariadb_keep_the_transaction_after_a_lock_timeout() {
    let _turn = shared_turn().await;
    for engine in SERVERS {
        let Some((table, _cleanup)) = server_table(engine, "timeout").await else {
            continue;
        };
        let t = &table.name;
        let mut holder = table.tab().await;
        succeeds(&mut holder, &format!("insert into {t} values (1, 0)")).await;
        let mut tab = table.tab().await;
        succeeds(&mut tab, "set innodb_lock_wait_timeout = 1").await;
        succeeds(&mut tab, &format!("insert into {t} values (2, 0)")).await;

        let blocked = format!("insert into {t} values (1, 0)");
        let result = tab.run_statement(&blocked, &ParamValues::new()).await;
        assert!(
            matches!(&result.outcome, Err(CoreError::Driver(e)) if e.code.as_deref() == Some("1205")),
            "{engine}: {result:?}"
        );
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{engine}");
        let errors = tab.run_statement("show errors", &ParamValues::new()).await;
        assert!(
            matches!(&errors.outcome, Ok(ExecOutcome::Rows(set)) if !set.rows.is_empty()),
            "{engine}: {errors:?}"
        );
        tab.commit().await.unwrap();
        assert_eq!(table.stored().await, ["2"], "{engine}");
    }
}

/// The server commits before a DDL statement, which then fails: nothing was rolled back.
#[tokio::test(flavor = "multi_thread")]
async fn mysql_and_mariadb_do_not_call_an_implicit_commit_a_rollback() {
    let _turn = shared_turn().await;
    for engine in SERVERS {
        let Some((table, _cleanup)) = server_table(engine, "implicit").await else {
            continue;
        };
        let t = &table.name;
        let mut tab = table.tab().await;
        let again = format!("create table {t} (id int)");

        succeeds(&mut tab, &format!("insert into {t} (id) values (1)")).await;
        let result = tab.run_statement(&again, &ParamValues::new()).await;
        assert!(
            matches!(result.outcome, Err(CoreError::TransactionEnded(_))),
            "{engine}: {result:?}"
        );
        assert_eq!(tab.tx_state(), TxState::Idle, "{engine}");
        assert_eq!(table.stored().await, ["1"], "{engine}");

        let script = format!("insert into {t} (id) values (2); {again};");
        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
        assert_eq!(
            run.summary().last().map(String::as_str),
            Some("a statement ended the script's transaction: check what was stored"),
            "{engine}"
        );
        assert_eq!(table.stored().await, ["1", "2"], "{engine}");

        // A lock timeout too: the change waits for the table another transaction reads.
        let mut reader = table.tab().await;
        succeeds(&mut reader, &format!("select * from {t}")).await;
        succeeds(&mut tab, "set lock_wait_timeout = 1").await;
        succeeds(&mut tab, &format!("insert into {t} (id) values (3)")).await;
        let alter = format!("alter table {t} add column x int");
        let result = tab.run_statement(&alter, &ParamValues::new()).await;
        assert!(
            matches!(&result.outcome, Err(CoreError::TransactionEnded(e)) if e.code.as_deref() == Some("1205")),
            "{engine}: {result:?}"
        );
        assert_eq!(table.stored().await, ["1", "2", "3"], "{engine}");
    }
}
