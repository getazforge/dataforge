use df_driver_api::{DriverError, Engine, ExecOutcome, Session};

use super::tx_words::{is_commit, opens_after_begin, words};

/// Who ends transactions: the server after each statement, or the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TxMode {
    #[default]
    Auto,
    Manual,
}

/// The session's transaction as the tab and status bar show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxState {
    Idle,
    InTransaction,
    /// A statement failed inside the transaction, and only a rollback is allowed until
    /// it ends.
    Failed,
}

impl TxState {
    pub fn is_open(self) -> bool {
        self != Self::Idle
    }
}

/// What opens a transaction. T-SQL reads a bare `begin` as the start of a block.
pub(crate) fn begin_statement(engine: Engine) -> &'static str {
    match engine {
        Engine::SqlServer => "begin transaction",
        _ => "begin",
    }
}

/// What ends a transaction without storing it. SQL Server rolls some failures back by
/// itself, and then refuses a bare `rollback`: the tab could never leave the transaction.
pub(crate) fn rollback_statement(engine: Engine) -> &'static str {
    match engine {
        Engine::SqlServer => "if @@trancount > 0 rollback",
        _ => "rollback",
    }
}

/// The transaction a statement left behind, asked of the server on the same session
/// before anything else is sent. SQL Server rolls it back on some errors, keeps it
/// usable on others, keeps one that a failed batch had opened, and keeps it on a
/// rollback to a savepoint or a commit of a nested level. MySQL, MariaDB and SQLite keep
/// it after most errors and end it on some, which their drivers can tell. `None` where
/// the engine needs no asking, or when the server does not answer.
pub(crate) async fn state_after_failure(
    session: &mut dyn Session,
    engine: Engine,
) -> Option<TxState> {
    let Some(sql) = state_statement(engine) else {
        return Some(match session.in_transaction().await.ok()?? {
            true => TxState::InTransaction,
            false => TxState::Idle,
        });
    };
    reported_state(&session.execute(sql, 1).await.ok()?)
}

/// The transaction the session is in, to tell it from one opened after it ended. `None`
/// where the engine needs no asking, or when the server does not answer.
pub(super) async fn transaction_id(session: &mut dyn Session, engine: Engine) -> Option<String> {
    state_statement(engine)?;
    let answer = session.execute("select current_transaction_id()", 1).await;
    single_value(&answer.ok()?).map(str::to_owned)
}

fn state_statement(engine: Engine) -> Option<&'static str> {
    (engine == Engine::SqlServer).then_some("select xact_state()")
}

fn reported_state(answer: &ExecOutcome) -> Option<TxState> {
    match single_value(answer)? {
        "0" => Some(TxState::Idle),
        "1" => Some(TxState::InTransaction),
        // Uncommittable: it can only be rolled back.
        "-1" => Some(TxState::Failed),
        _ => None,
    }
}

fn single_value(answer: &ExecOutcome) -> Option<&str> {
    let ExecOutcome::Rows(set) = answer else {
        return None;
    };
    set.rows.first()?.first()?.as_deref()
}

/// Whether the error of `statement`, which left no transaction, says nothing of whether
/// its work was stored or rolled back.
pub(super) fn leaves_outcome_unknown(
    engine: Engine,
    statement: &df_sql::Statement<'_>,
    error: &DriverError,
) -> bool {
    let code = error.code.as_deref();
    match engine {
        // A procedure or dynamic SQL returned with another transaction count than it
        // started with. It may have committed.
        Engine::SqlServer => code == Some("266"),
        // The server commits before it runs a DDL statement, which can then fail, even on
        // a deadlock or a lock timeout; a procedure can commit before it fails. Only
        // those two errors, on a commit or on a statement that cannot commit, say the
        // work was rolled back.
        Engine::MySql | Engine::MariaDb => {
            let rolls_back = matches!(code, Some("1205" | "1213"))
                && matches!(
                    statement.first_keyword().as_deref(),
                    Some("select" | "insert" | "update" | "delete" | "replace" | "with")
                );
            !rolls_back && !is_commit(engine, statement)
        }
        _ => false,
    }
}

/// What marks a point inside a transaction to go back to.
pub(crate) fn savepoint_statement(engine: Engine, name: &str) -> String {
    match engine {
        Engine::SqlServer => format!("save transaction {name}"),
        _ => format!("savepoint {name}"),
    }
}

/// What undoes the work since the savepoint `name`; the transaction stays open.
pub(crate) fn rollback_to_statement(engine: Engine, name: &str) -> String {
    match engine {
        Engine::SqlServer => format!("rollback transaction {name}"),
        _ => format!("rollback to savepoint {name}"),
    }
}

/// What forgets the savepoint `name`; SQL Server has nothing for that.
pub(crate) fn release_statement(engine: Engine, name: &str) -> Option<String> {
    (engine != Engine::SqlServer).then(|| format!("release savepoint {name}"))
}

/// The transaction after a commit that failed. SQLite keeps it open, for the data to be
/// fixed and committed again. PostgreSQL has already rolled it back, as MySQL does.
pub(crate) fn after_failed_commit(engine: Engine, state: TxState) -> TxState {
    if engine == Engine::Sqlite && state.is_open() {
        TxState::InTransaction
    } else {
        TxState::Idle
    }
}

/// What a statement does to the transaction, judged from its first keywords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TxEffect {
    Begins,
    Ends,
    /// A T-SQL rollback. The name it may carry is a savepoint's, which keeps the
    /// transaction, or the transaction's own, which ends it: only the server can tell.
    RollsBack,
    /// A rollback that opens another transaction in place of the one it ends.
    Chains,
    /// A PostgreSQL rollback to a savepoint: it keeps the transaction, and makes one a
    /// failed statement had aborted usable again.
    ReturnsToSavepoint,
    None,
}

pub(crate) fn effect_of(engine: Engine, statement: &df_sql::Statement<'_>) -> TxEffect {
    // No Redis command is transaction control in SQL's words, and a key may look like it.
    // A MongoDB expression starts with `db`.
    if matches!(engine, Engine::Redis | Engine::MongoDb) {
        return TxEffect::None;
    }
    let tsql = engine == Engine::SqlServer;
    match statement.first_keyword().as_deref() {
        // In T-SQL `begin` and `end` also delimit blocks, and `start` and `abort` are
        // not transaction control.
        Some("begin") if tsql && !begins_tsql_transaction(statement.text) => TxEffect::None,
        Some("start" | "end" | "abort") if tsql => TxEffect::None,
        Some("rollback") if tsql => TxEffect::RollsBack,
        // T-SQL has no `and chain`: the words after `commit` never say what is left.
        Some("commit") if tsql => TxEffect::Ends,
        Some("begin" | "start") => TxEffect::Begins,
        Some("rollback" | "abort") if chains(statement.text) => TxEffect::Chains,
        Some("rollback") if engine == Engine::Postgres && names_savepoint(statement.text) => {
            TxEffect::ReturnsToSavepoint
        }
        // `rollback to savepoint` and `commit ... and chain` keep the transaction open.
        Some("commit" | "end" | "rollback" | "abort") if !keeps_transaction(statement.text) => {
            TxEffect::Ends
        }
        _ => TxEffect::None,
    }
}

fn begins_tsql_transaction(text: &str) -> bool {
    opens_after_begin(words(text).get(1))
}

/// Whether the statement says `and chain`, comments between the two words or not.
fn chains(text: &str) -> bool {
    words(text).windows(2).any(|w| w == ["and", "chain"])
}

/// Whether a `rollback` goes `to` a savepoint, after `work` or `transaction` or neither.
fn names_savepoint(text: &str) -> bool {
    words(text).iter().skip(1).take(2).any(|word| word == "to")
}

fn keeps_transaction(text: &str) -> bool {
    let words: Vec<String> = text
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    words.iter().any(|w| w == "to") || words.windows(2).any(|w| w[0] == "and" && w[1] == "chain")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect_on(engine: Engine, sql: &str) -> TxEffect {
        effect_of(engine, &df_sql::split(sql)[0])
    }

    fn effect(sql: &str) -> TxEffect {
        effect_on(Engine::Postgres, sql)
    }

    #[test]
    fn a_tsql_block_is_not_a_transaction() {
        let tsql = |sql: &str| effect_on(Engine::SqlServer, sql);
        for sql in [
            "begin transaction",
            "BEGIN TRAN t1",
            "begin /* a */ tran",
            "begin distributed transaction",
            "begin distributed tran",
        ] {
            assert_eq!(tsql(sql), TxEffect::Begins, "{sql}");
        }
        for sql in [
            "begin select 1 end",
            "begin\n  delete from t",
            "begin try select 1",
            "begin catch end catch",
            "begin atomic select 1",
            "begin",
            "end",
            "end try",
        ] {
            assert_eq!(tsql(sql), TxEffect::None, "{sql}");
        }
        for sql in [
            "commit",
            "commit tran",
            "commit transaction t1",
            "commit /* back to work */",
        ] {
            assert_eq!(tsql(sql), TxEffect::Ends, "{sql}");
        }
        for sql in [
            "rollback",
            "ROLLBACK TRAN sp1",
            "rollback transaction [my point]",
            "rollback transaction @point",
        ] {
            assert_eq!(tsql(sql), TxEffect::RollsBack, "{sql}");
        }
        assert_eq!(effect("end"), TxEffect::Ends);
        assert_eq!(effect_on(Engine::MySql, "begin"), TxEffect::Begins);
    }

    #[test]
    fn reads_what_sql_server_says_is_left_of_a_transaction() {
        let answer = |value: &str| {
            reported_state(&ExecOutcome::Rows(df_driver_api::RowSet {
                rows: vec![vec![Some(value.to_owned())]],
                ..df_driver_api::RowSet::default()
            }))
        };
        assert_eq!(answer("0"), Some(TxState::Idle));
        assert_eq!(answer("1"), Some(TxState::InTransaction));
        assert_eq!(answer("-1"), Some(TxState::Failed));
        assert_eq!(answer("<ShowPlanXML/>"), None);
        assert_eq!(
            reported_state(&ExecOutcome::Command { rows_affected: 0 }),
            None
        );
    }

    #[test]
    fn only_sql_server_is_asked() {
        assert!(state_statement(Engine::SqlServer).is_some());
        for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
            assert_eq!(state_statement(engine), None);
        }
    }

    #[test]
    fn recognises_transaction_control() {
        assert_eq!(effect("BEGIN"), TxEffect::Begins);
        assert_eq!(
            effect("start transaction isolation level serializable"),
            TxEffect::Begins
        );
        assert_eq!(effect("commit"), TxEffect::Ends);
        assert_eq!(effect("rollback"), TxEffect::Ends);
        assert_eq!(effect("insert into t values (1)"), TxEffect::None);
    }

    #[test]
    fn only_sqlite_keeps_a_transaction_whose_commit_failed() {
        for state in [TxState::InTransaction, TxState::Failed] {
            let after = |engine| after_failed_commit(engine, state);
            assert_eq!(after(Engine::Sqlite), TxState::InTransaction);
            assert_eq!(after(Engine::Postgres), TxState::Idle);
            assert_eq!(after(Engine::MySql), TxState::Idle);
        }
        assert_eq!(
            after_failed_commit(Engine::Sqlite, TxState::Idle),
            TxState::Idle
        );
    }

    #[test]
    fn writes_savepoints_as_each_engine_does() {
        let written = |engine| {
            (
                savepoint_statement(engine, "a"),
                release_statement(engine, "a"),
                rollback_to_statement(engine, "a"),
            )
        };
        let standard = (
            "savepoint a".to_owned(),
            Some("release savepoint a".to_owned()),
            "rollback to savepoint a".to_owned(),
        );
        assert_eq!(written(Engine::Postgres), standard);
        assert_eq!(written(Engine::MySql), standard);
        assert_eq!(
            written(Engine::SqlServer),
            (
                "save transaction a".to_owned(),
                None,
                "rollback transaction a".to_owned()
            )
        );
    }

    #[test]
    fn a_chained_rollback_replaces_the_transaction() {
        for sql in [
            "rollback and chain",
            "ROLLBACK WORK AND /* a */ CHAIN",
            "abort and chain",
        ] {
            assert_eq!(effect(sql), TxEffect::Chains, "{sql}");
        }
        assert_eq!(effect("rollback and no chain"), TxEffect::Ends);
    }

    #[test]
    fn savepoint_rollback_and_chained_commit_keep_it_open() {
        assert_eq!(effect("commit and chain"), TxEffect::None);
        for sql in [
            "rollback to savepoint a",
            "ROLLBACK TO a",
            "rollback transaction to savepoint a",
            "rollback work /* b */ to \"My point\"",
        ] {
            assert_eq!(effect(sql), TxEffect::ReturnsToSavepoint, "{sql}");
            assert_eq!(effect_on(Engine::MySql, sql), TxEffect::None, "{sql}");
        }
    }
}
