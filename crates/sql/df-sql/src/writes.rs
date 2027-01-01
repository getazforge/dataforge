//! Whether a script may change something, for what is asked before it runs.

use crate::Dialect;
use crate::lexer::{Token, TokenKind, tokenize_as};

/// What starts a statement that reads, unless a word of [`CHANGES`] follows.
const READS: [&str; 13] = [
    "select",
    "with",
    "explain",
    "describe",
    "desc",
    "values",
    "table",
    "use",
    "begin",
    "commit",
    "end",
    "rollback",
    "savepoint",
];

/// What makes a statement that starts by reading write after all. SQL Server takes one
/// statement after another with nothing in between, so any of them can follow.
const CHANGES: [&str; 22] = [
    "insert", "update", "delete", "merge", "into", "analyze", "analyse", "truncate", "create",
    "alter", "drop", "exec", "execute", "call", "grant", "revoke", "deny", "kill", "backup",
    "restore", "dbcc", "shutdown",
];

/// What makes a `set` reach further than its own session.
const SERVER_WIDE: [&str; 4] = ["global", "persist", "persist_only", "password"];

/// Whether running `script` may change something. What cannot be told to only read counts
/// as a write, a text that cannot be read whole included: a question too many costs less
/// than one too few.
pub fn may_write(dialect: Dialect, script: &str) -> bool {
    // A string, name or comment left open takes the last `;` with it.
    let closed = format!("{script}\n;");
    let tokens = tokenize_as(dialect, &closed);
    let is_whole = tokens
        .last()
        .is_some_and(|token| token.kind == TokenKind::Semicolon);
    let runs_a_comment = tokens
        .iter()
        .any(|token| token.kind == TokenKind::Comment && is_code(dialect, token.text(&closed)));
    let code: Vec<_> = tokens
        .into_iter()
        .filter(|token| !token.kind.is_trivia())
        .collect();
    !is_whole
        || runs_a_comment
        || code
            .split(|token| token.kind == TokenKind::Semicolon)
            .any(|statement| statement_may_write(dialect, &words(statement, &closed)))
}

/// MySQL and MariaDB run what is in `/*! */` and `/*M! */`.
fn is_code(dialect: Dialect, comment: &str) -> bool {
    dialect == Dialect::MySql && (comment.starts_with("/*!") || comment.starts_with("/*M!"))
}

fn words(statement: &[Token], script: &str) -> Vec<String> {
    statement
        .iter()
        .map(|token| token.text(script).to_ascii_lowercase())
        .collect()
}

fn statement_may_write(dialect: Dialect, words: &[String]) -> bool {
    let has = |listed: &[&str]| words.iter().any(|word| listed.contains(&word.as_str()));
    // `(select 1) union (select 2)` reads.
    let Some(first) = words.iter().find(|word| *word != "(") else {
        return !words.is_empty();
    };
    match first.as_str() {
        // What it shows can be named as a change is: `show create table`.
        "show" => dialect == Dialect::SqlServer,
        "set" => has(&CHANGES) || has(&SERVER_WIDE),
        // MySQL also starts and stops replication.
        "start" => words.get(1).is_none_or(|word| word != "transaction") || has(&CHANGES),
        "release" => words.get(1).is_none_or(|word| word != "savepoint") || has(&CHANGES),
        first => !READS.contains(&first) || has(&CHANGES),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{MySql, Postgres, SqlServer, Sqlite};

    #[test]
    fn only_what_surely_reads_is_not_a_write() {
        let reads = [
            (Postgres, "select * from orders"),
            (Postgres, "with a as (select 1) select * from a"),
            (Postgres, "explain select 1"),
            (Postgres, "(select 1) union (select 2)"),
            (Postgres, "begin; commit"),
            (Postgres, "start transaction; release savepoint a"),
            (Postgres, "set search_path to sales"),
            (Postgres, "select 'delete' as \"update\" -- insert"),
            (Postgres, "select $$drop table t$$"),
            (MySql, "show create table orders; describe orders"),
            (MySql, r"select 'a\'; delete from b' # drop"),
            (SqlServer, "use shop select [drop] from t"),
            (Sqlite, ""),
        ];
        for (dialect, sql) in reads {
            assert!(!may_write(dialect, sql), "{sql}");
        }
        let writes = [
            (Postgres, "update orders set total = 0"),
            (Postgres, "select 1; delete from orders"),
            (
                Postgres,
                "with gone as (delete from orders returning *) select * from gone",
            ),
            (Postgres, "explain analyze delete from orders"),
            (Postgres, "select * into copy from orders"),
            (Postgres, "call archive()"),
            (MySql, "replace into orders values (1)"),
            (MySql, "set global read_only = 0"),
            (MySql, "set password = 'x'"),
            (MySql, "start replica"),
            // One statement after another, as a T-SQL batch has them.
            (SqlServer, "exec archive"),
            (SqlServer, "begin tran delete from t where a = 1"),
            (SqlServer, "set nocount on update t set a = 1 where b = 2"),
            (SqlServer, "select 1 drop view v"),
            (SqlServer, "use shop exec archive"),
        ];
        for (dialect, sql) in writes {
            assert!(may_write(dialect, sql), "{sql}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_a_write() {
        for (dialect, sql) in [
            (Postgres, "select 'open"),
            (Postgres, "select \"open"),
            (Postgres, "select $a$ open $b$"),
            (Postgres, "select 1 /* open"),
            (Postgres, "select 1 /* /* */"),
            (MySql, "select `open"),
            (SqlServer, "select [open"),
            (Postgres, "frobnicate the table"),
            (Postgres, "?"),
            (Postgres, "("),
        ] {
            assert!(may_write(dialect, sql), "{sql}");
        }
    }

    #[test]
    fn each_dialect_hides_a_statement_in_its_own_way() {
        // To PostgreSQL the quote ends the string there, and to MySQL it does not.
        let sql = r"select 'a\'; delete from t -- '";
        assert!(may_write(Postgres, sql));
        assert!(!may_write(MySql, r"select 'a\'; delete from t -- '"));
        assert!(may_write(MySql, r"select 'a\\'; delete from t -- '"));
        for sql in ["select 1 /*! into outfile 'x' */", "select 1 /*M! , f() */"] {
            assert!(may_write(MySql, sql), "{sql}");
            assert!(!may_write(Postgres, sql), "{sql}");
        }
    }
}
