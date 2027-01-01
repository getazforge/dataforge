//! The words of a statement, and what they say T-SQL may do to a transaction past its
//! first one.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::lexer::{TokenKind, tokenize, tokenize_as};

use super::transaction::{TxEffect, effect_of};

/// Whether the statement is a commit the server can run. One it cannot parse, such as
/// `commit garbage`, ends nothing: it fails like any other statement.
pub(super) fn is_commit(engine: Engine, statement: &df_sql::Statement<'_>) -> bool {
    ends_by(engine, statement, ["commit", "end"])
}

/// The same for a rollback of the whole transaction, not one back to a savepoint.
pub(super) fn is_rollback(engine: Engine, statement: &df_sql::Statement<'_>) -> bool {
    ends_by(engine, statement, ["rollback", "abort"])
}

/// Whether the statement is nothing but the end of a transaction by one of `verbs`, the
/// first of which is also T-SQL's.
fn ends_by(engine: Engine, statement: &df_sql::Statement<'_>, verbs: [&str; 2]) -> bool {
    let words = words(statement.text);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if engine == Engine::SqlServer
        && let [first, "tran" | "transaction", ..] = words.as_slice()
        && *first == verbs[0]
    {
        return names_one_transaction_at_most(statement.text);
    }
    let [first, rest @ ..] = words.as_slice() else {
        return false;
    };
    if !verbs.contains(first) {
        return false;
    }
    let rest = match rest {
        ["work" | "transaction", rest @ ..] => rest,
        _ => rest,
    };
    matches!(rest, [] | ["and", "chain"] | ["and", "no", "chain"])
}

/// Whether nothing but a name follows `commit transaction` or `rollback transaction`:
/// a word, a delimited identifier or a variable.
fn names_one_transaction_at_most(text: &str) -> bool {
    let tokens: Vec<_> = tokenize_as(Dialect::SqlServer, text)
        .into_iter()
        .filter(|t| !t.kind.is_trivia() && t.kind != TokenKind::Semicolon)
        .collect();
    match tokens.get(2..).unwrap_or_default() {
        [] => true,
        [name] => matches!(name.kind, TokenKind::Word | TokenKind::QuotedIdent),
        [at, name] => at.text(text) == "@" && name.kind == TokenKind::Word,
        _ => false,
    }
}

/// A [`is_commit`] that opens no other transaction in place of the one it ends.
pub(super) fn is_plain_commit(engine: Engine, statement: &df_sql::Statement<'_>) -> bool {
    is_commit(engine, statement)
        && !matches!(words(statement.text).as_slice(), [.., and, chain]
        if and == "and" && chain == "chain")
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
        TxEffect::Ends | TxEffect::RollsBack | TxEffect::Chains => true,
        TxEffect::Begins => goes_on_to_move(engine, statement),
        TxEffect::ReturnsToSavepoint => false,
        TxEffect::None => engine == Engine::SqlServer && moves_from_inside(&words(statement.text)),
    }
}

/// Whether a T-SQL batch commits, rolls back or opens a transaction after its first
/// word: one that starts with transaction control needs no `;` to do more.
pub(super) fn goes_on_to_move(engine: Engine, statement: &df_sql::Statement<'_>) -> bool {
    engine == Engine::SqlServer
        && words(statement.text)
            .get(1..)
            .is_some_and(moves_from_inside)
}

/// Words that commit, roll back or open a transaction inside a T-SQL block or batch, or
/// that run code which may.
fn moves_from_inside(words: &[String]) -> bool {
    words
        .iter()
        .enumerate()
        .any(|(at, word)| match word.as_str() {
            "commit" | "rollback" | "save" | "exec" | "execute" => true,
            "begin" => opens_after_begin(words.get(at + 1)),
            _ => false,
        })
}

/// Whether the word after a T-SQL `begin` makes it a transaction rather than a block.
pub(super) fn opens_after_begin(next: Option<&String>) -> bool {
    matches!(
        next.map(String::as_str),
        Some("tran" | "transaction" | "distributed")
    )
}

/// The statement's tokens in lower case. One that is not a word is left empty: it cannot
/// be part of transaction control.
pub(super) fn words(text: &str) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::scripted::scripted_tab;
    use crate::query::{ParamValues, TxMode};

    /// Batches that start with transaction control and move the transaction again.
    const GOES_ON: [&str; 5] = [
        "begin transaction insert into t values (1) commit",
        "begin tran update t set x = 1 if @@error <> 0 rollback",
        "begin distributed transaction exec dbo.p",
        "commit begin transaction",
        "rollback begin tran",
    ];

    fn asked(engine: Engine, sql: &str) -> bool {
        may_have_moved(engine, &df_sql::split(sql)[0], true)
    }

    fn goes_on(sql: &str) -> bool {
        goes_on_to_move(Engine::SqlServer, &df_sql::split(sql)[0])
    }

    #[test]
    fn only_a_commit_the_server_can_parse_is_one() {
        let commits = |sql: &str| is_commit(Engine::Postgres, &df_sql::split(sql)[0]);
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
    fn only_sql_server_commits_a_named_transaction() {
        let commits = |engine, sql: &str| is_commit(engine, &df_sql::split(sql)[0]);
        for sql in [
            "commit tran",
            "COMMIT TRANSACTION t1;",
            "commit /* a */ tran [my point]",
            "commit tran \"my point\"",
            "commit transaction @name",
        ] {
            assert!(commits(Engine::SqlServer, sql), "{sql}");
        }
        for sql in ["commit tran 1", "commit tran a b", "commit tran a select 1"] {
            assert!(!commits(Engine::SqlServer, sql), "{sql}");
        }
        for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
            for sql in ["commit tran", "commit transaction t1"] {
                assert!(!commits(engine, sql), "{engine}: {sql}");
            }
        }
    }

    #[test]
    fn only_tsql_that_can_move_a_transaction_from_inside_is_asked_about() {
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
    fn a_batch_that_starts_with_transaction_control_is_asked_about_when_it_goes_on() {
        for sql in GOES_ON {
            assert!(asked(Engine::SqlServer, sql), "{sql}");
            assert!(goes_on(sql), "{sql}");
        }
        for sql in [
            "begin transaction",
            "BEGIN TRAN t1;",
            "begin distributed transaction",
            "begin tran /* commit */",
            "commit",
            "commit transaction t1",
            "rollback",
            "rollback tran point",
        ] {
            assert!(!goes_on(sql), "{sql}");
        }
        assert!(!asked(Engine::SqlServer, "begin transaction"));
    }

    #[tokio::test]
    async fn other_engines_are_sent_nothing_but_the_statement() {
        for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
            for sql in GOES_ON {
                let mut tab = scripted_tab(engine, TxMode::Auto, &[]);
                tab.run_statement(sql, &ParamValues::new()).await;
                assert_eq!(tab.take_sent(), [sql], "{engine}");
            }
        }
    }
}
