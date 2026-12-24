use df_driver_api::Engine;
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
    /// A statement failed inside the transaction; PostgreSQL rejects everything but
    /// a rollback until it ends.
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
    let words: Vec<String> = tokenize(statement.text)
        .iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| (t.kind, t.text(statement.text)))
        .filter(|&(_, text)| text != ";")
        // Anything but a word cannot be part of a commit.
        .map(|(kind, text)| match kind {
            TokenKind::Word => text.to_ascii_lowercase(),
            _ => String::new(),
        })
        .collect();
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

/// What a statement does to the transaction, judged from its first keywords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TxEffect {
    Begins,
    Ends,
    None,
}

pub(super) fn effect_of(statement: &df_sql::Statement<'_>) -> TxEffect {
    match statement.first_keyword().as_deref() {
        Some("begin" | "start") => TxEffect::Begins,
        // `rollback to savepoint` and `commit ... and chain` keep the transaction open.
        Some("commit" | "end" | "rollback" | "abort") if !keeps_transaction(statement.text) => {
            TxEffect::Ends
        }
        _ => TxEffect::None,
    }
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

    fn effect(sql: &str) -> TxEffect {
        effect_of(&df_sql::split(sql)[0])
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
