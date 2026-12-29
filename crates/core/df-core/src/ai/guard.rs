//! What a statement has to look like to be sent at all. The server enforces read-only
//! where it can (see `read`); this keeps out what would get around that, and on SQL
//! Server, which has no read-only mode, everything that is not a plain read.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::lexer::{Token, TokenKind, tokenize_as};

use super::AiError;
use crate::schema::dialect;

/// Words that start a T-SQL statement, which needs no `;` after the one before it, and
/// the functions that send a statement of their own to another server.
const TSQL_REFUSED: &[&str] = &[
    "add",
    "alter",
    "backup",
    "begin",
    "break",
    "bulk",
    "checkpoint",
    "commit",
    "conversation",
    "create",
    "dbcc",
    "deallocate",
    "declare",
    "delete",
    "deny",
    "disable",
    "drop",
    "dump",
    "enable",
    "exec",
    "execute",
    "goto",
    "grant",
    "if",
    "insert",
    "kill",
    "load",
    "merge",
    "open",
    "opendatasource",
    "openquery",
    "openrowset",
    "print",
    "raiserror",
    "readtext",
    "receive",
    "reconfigure",
    "restore",
    "return",
    "revert",
    "revoke",
    "rollback",
    "save",
    "send",
    "set",
    "setuser",
    "shutdown",
    "throw",
    "truncate",
    "update",
    "updatetext",
    "use",
    "waitfor",
    "while",
    "writetext",
];

const NOT_ONE: &str = "send exactly one statement";

/// `sql` as the one read it holds, without its `;`, or why it is not sent.
pub(super) fn statement(engine: Engine, sql: &str) -> Result<&str, AiError> {
    let dialect = dialect::of(engine).map_err(|_| AiError::Unsupported(engine))?;
    let tokens = tokenize_as(dialect, sql);
    // MySQL and MariaDB run what such a comment holds.
    let runs = |token: &Token| {
        let text = token.text(sql);
        text.starts_with("/*!") || text.starts_with("/*M!")
    };
    if dialect == Dialect::MySql && tokens.iter().any(runs) {
        return Err(AiError::Refused("executable comments are not allowed"));
    }
    let mut code: Vec<&Token> = tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .collect();
    while code.last().is_some_and(|t| t.kind == TokenKind::Semicolon) {
        code.pop();
    }
    let (Some(first), Some(last)) = (code.first(), code.last()) else {
        return Err(AiError::Refused(NOT_ONE));
    };
    if code.iter().any(|t| t.kind == TokenKind::Semicolon) {
        return Err(AiError::Refused(NOT_ONE));
    }
    check_words(engine, &words(sql, &code))?;
    Ok(&sql[first.span.start..last.span.end])
}

/// The tokens in lower case; one that is not a word or a parenthesis is left empty.
fn words(sql: &str, code: &[&Token]) -> Vec<String> {
    code.iter()
        .map(|token| match token.kind {
            TokenKind::Word | TokenKind::OpenParen => token.text(sql).to_ascii_lowercase(),
            _ => String::new(),
        })
        .collect()
}

fn check_words(engine: Engine, words: &[String]) -> Result<(), AiError> {
    let reads: &[&str] = match engine {
        Engine::Postgres => &["select", "with", "values", "table", "show"],
        Engine::MySql | Engine::MariaDb => &[
            "select", "with", "values", "table", "show", "describe", "desc",
        ],
        Engine::Sqlite => &["select", "with", "values"],
        _ => &["select", "with"],
    };
    let first = words.iter().find(|word| *word != "(");
    if !first.is_some_and(|word| reads.contains(&word.as_str())) {
        return Err(AiError::Refused("only statements that read are allowed"));
    }
    let has = |refused: &[&str]| words.iter().any(|word| refused.contains(&word.as_str()));
    // `select into` creates a table, and MySQL's writes a file on the server, which its
    // read-only transaction allows.
    if has(&["into"]) {
        return Err(AiError::Refused("`into` writes"));
    }
    if engine == Engine::SqlServer {
        // A sequence that has moved does not move back, and no rollback or plan tells.
        // The other servers refuse to move one in a read-only transaction.
        if words.windows(2).any(|pair| pair == ["next", "value"]) {
            return Err(AiError::Refused("moving a sequence writes"));
        }
        if has(TSQL_REFUSED) {
            return Err(AiError::Refused(
                "on SQL Server only a plain select is allowed",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
