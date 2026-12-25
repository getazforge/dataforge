use df_driver_api::{DriverError, Engine, ExecOutcome, Session};
use df_sql::lexer::{TokenKind, tokenize};

/// Who ends transactions: the server after each statement, or the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxMode {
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
/// rollback to a savepoint or a commit of a nested level. `None` where the engine needs
/// no asking, or when the server does not answer.
pub(crate) async fn state_after_failure(
    session: &mut dyn Session,
    engine: Engine,
) -> Option<TxState> {
    let sql = state_statement(engine)?;
    reported_state(&session.execute(sql, 1).await.ok()?)
}

fn state_statement(engine: Engine) -> Option<&'static str> {
    (engine == Engine::SqlServer).then_some("select xact_state()")
}

fn reported_state(answer: &ExecOutcome) -> Option<TxState> {
    let ExecOutcome::Rows(set) = answer else {
        return None;
    };
    match set.rows.first()?.first()?.as_deref()? {
        "0" => Some(TxState::Idle),
        "1" => Some(TxState::InTransaction),
        // Uncommittable: it can only be rolled back.
        "-1" => Some(TxState::Failed),
        _ => None,
    }
}

/// Whether the server must be asked what a statement left of the transaction. A failed
/// batch may have rolled it back or left one it opened, a rollback may only have gone
/// back to a savepoint, a T-SQL commit may only have left a nested level, and T-SQL can
/// move it from the middle of a statement.
pub(super) fn may_have_moved(
    engine: Engine,
    statement: &df_sql::Statement<'_>,
    succeeded: bool,
) -> bool {
    match effect_of(engine, statement) {
        _ if !succeeded => true,
        TxEffect::Ends | TxEffect::RollsBack => true,
        TxEffect::None => engine == Engine::SqlServer && moves_from_inside(statement.text),
        TxEffect::Begins => false,
    }
}

/// Words that commit, roll back or open a transaction inside a T-SQL block or batch, or
/// that run code which may.
fn moves_from_inside(text: &str) -> bool {
    let words = words(text);
    words
        .iter()
        .enumerate()
        .any(|(at, word)| match word.as_str() {
            "commit" | "rollback" | "save" | "exec" | "execute" => true,
            "begin" => opens_after_begin(words.get(at + 1)),
            _ => false,
        })
}

/// Error 266: a procedure or dynamic SQL returned with another transaction count than it
/// started with. It may have committed, so it says nothing of what was stored.
pub(super) fn leaves_outcome_unknown(error: &DriverError) -> bool {
    error.code.as_deref() == Some("266")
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

/// Whether the statement is a commit the server can run. One it cannot parse, such as
/// `commit garbage`, ends nothing: it fails like any other statement.
pub(super) fn is_commit(statement: &df_sql::Statement<'_>) -> bool {
    let words = words(statement.text);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let ["commit" | "end", rest @ ..] = words.as_slice() else {
        return false;
    };
    let rest = match rest {
        ["work" | "transaction", rest @ ..] => rest,
        _ => rest,
    };
    matches!(rest, [] | ["and", "chain"] | ["and", "no", "chain"])
}

/// The statement's tokens in lower case. One that is not a word is left empty: it cannot
/// be part of transaction control.
fn words(text: &str) -> Vec<String> {
    tokenize(text)
        .iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| (t.kind, t.text(text)))
        .filter(|&(_, text)| text != ";")
        .map(|(kind, text)| match kind {
            TokenKind::Word => text.to_ascii_lowercase(),
            _ => String::new(),
        })
        .collect()
}

/// What a statement does to the transaction, judged from its first keywords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TxEffect {
    Begins,
    Ends,
    /// A T-SQL rollback. The name it may carry is a savepoint's, which keeps the
    /// transaction, or the transaction's own, which ends it: only the server can tell.
    RollsBack,
    None,
}

pub(crate) fn effect_of(engine: Engine, statement: &df_sql::Statement<'_>) -> TxEffect {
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

/// Whether the word after a T-SQL `begin` makes it a transaction rather than a block.
fn opens_after_begin(next: Option<&String>) -> bool {
    matches!(
        next.map(String::as_str),
        Some("tran" | "transaction" | "distributed")
    )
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
    fn only_tsql_that_can_move_a_transaction_from_inside_is_asked_about() {
        let asked = |engine, sql: &str| may_have_moved(engine, &df_sql::split(sql)[0], true);
        for sql in [
            "if @@trancount > 0 commit",
            "begin try select 1 end try begin catch ROLLBACK end catch",
            "if 1 = 1 begin transaction",
            "if 1 = 1 begin /* a */ tran",
            "select 1 begin distributed transaction",
            "if 1 = 1 save transaction a",
            "exec dbo.p",
            "execute ('select 1')",
        ] {
            assert!(asked(Engine::SqlServer, sql), "{sql}");
            for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
                assert!(!asked(engine, sql), "{engine}: {sql}");
            }
        }
        for sql in [
            "select 'commit', 'exec' -- rollback",
            "insert into t values (1) /* begin tran */",
            "select [a], \"rollback\" from t",
            "select committed, executed from transactions",
            "begin select 1 end",
            "begin try select 1 end try begin catch end catch",
            "begin transaction",
        ] {
            assert!(!asked(Engine::SqlServer, sql), "{sql}");
        }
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
    fn only_a_commit_the_server_can_parse_is_one() {
        let commits = |sql: &str| is_commit(&df_sql::split(sql)[0]);
        for sql in [
            "commit",
            "COMMIT work;",
            "end transaction",
            "/* a */ commit -- b",
            "commit and chain",
            "end and no chain",
        ] {
            assert!(commits(sql), "{sql}");
        }
        for sql in [
            "commit garbage",
            "commit 1",
            "commit and",
            "commit prepared 'a'",
            "rollback",
            "select 1",
        ] {
            assert!(!commits(sql), "{sql}");
        }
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
    fn savepoint_rollback_and_chained_commit_keep_it_open() {
        assert_eq!(effect("rollback to savepoint a"), TxEffect::None);
        assert_eq!(effect("commit and chain"), TxEffect::None);
    }
}
