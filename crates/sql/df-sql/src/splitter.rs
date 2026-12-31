//! Splits a script into statements at top-level semicolons, as `psql` does.

use std::ops::Range;

use crate::Dialect;
use crate::lexer::{Token, TokenKind, tokenize, tokenize_as};

/// The words [`Statement::kind`] names. Kept short on purpose: unlike a server's reserved
/// words, none of them is likely to be a password typed alone.
const KINDS: &[&str] = &[
    "alter",
    "analyze",
    "auth",
    "begin",
    "call",
    "comment",
    "commit",
    "copy",
    "create",
    "db",
    "deallocate",
    "declare",
    "delete",
    "describe",
    "drop",
    "end",
    "exec",
    "execute",
    "explain",
    "fetch",
    "grant",
    "insert",
    "lock",
    "merge",
    "prepare",
    "refresh",
    "reindex",
    "release",
    "replace",
    "reset",
    "revoke",
    "rollback",
    "savepoint",
    "select",
    "set",
    "show",
    "start",
    "truncate",
    "update",
    "use",
    "vacuum",
    "values",
    "with",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement<'a> {
    /// Byte range in the script, without surrounding whitespace, comments or `;`.
    pub span: Range<usize>,
    pub text: &'a str,
}

impl Statement<'_> {
    /// The first keyword, lower-cased: enough to tell a query from a command.
    pub fn first_keyword(&self) -> Option<String> {
        tokenize(self.text)
            .iter()
            .find(|t| !t.kind.is_trivia())
            .filter(|t| t.kind == TokenKind::Word)
            .map(|t| t.text(self.text).to_ascii_lowercase())
    }

    /// The first keyword if it is one known to start a statement, else `other`: for where
    /// nothing the user typed may be written, such as a log.
    pub fn kind(&self) -> &'static str {
        let first = self.first_keyword();
        KINDS
            .iter()
            .copied()
            .find(|kind| first.as_deref() == Some(*kind))
            .unwrap_or("other")
    }

    /// The first `count` words and symbols, lower-cased and without comments, for what
    /// takes more than the first keyword to tell.
    pub fn leading_tokens(&self, count: usize) -> Vec<String> {
        tokenize(self.text)
            .iter()
            .filter(|t| !t.kind.is_trivia())
            .take(count)
            .map(|t| t.text(self.text).to_ascii_lowercase())
            .collect()
    }

    /// Whether the statement changes data, schema or permissions, judged from its first
    /// keyword. A read-only connection blocks these before sending them; the server's
    /// own read-only setting catches what this misses (a function that writes, a
    /// data-modifying `with`).
    pub fn is_write(&self) -> bool {
        matches!(
            self.first_keyword().as_deref(),
            Some(
                "insert"
                    | "update"
                    | "delete"
                    | "merge"
                    | "truncate"
                    | "create"
                    | "alter"
                    | "drop"
                    | "grant"
                    | "revoke"
                    | "comment"
                    | "reindex"
                    | "cluster"
                    | "vacuum"
                    | "refresh"
            )
        )
    }
}

/// [`split_as`] for PostgreSQL.
pub fn split(script: &str) -> Vec<Statement<'_>> {
    split_as(Dialect::Postgres, script)
}

/// The statements of `script`, with the comments and quotes of `dialect`. Semicolons
/// inside parentheses or inside a `CREATE ... BEGIN ATOMIC ... END` body do not end the
/// statement.
pub fn split_as(dialect: Dialect, script: &str) -> Vec<Statement<'_>> {
    split_tokens(&tokenize_as(dialect, script), script)
}

/// [`split_as`] for who has read the tokens of `script` already; whitespace may be left out.
pub fn split_tokens<'a>(tokens: &[Token], script: &'a str) -> Vec<Statement<'a>> {
    let mut statements = Vec::new();
    let mut current: Option<Range<usize>> = None;
    let mut nesting = Nesting::default();

    for token in tokens {
        if token.kind == TokenKind::Semicolon && nesting.is_top_level() {
            push(&mut statements, script, current.take());
            nesting = Nesting::default();
            continue;
        }
        if token.kind.is_trivia() {
            continue;
        }
        nesting.track(token, script);
        current = Some(match current {
            Some(range) => range.start..token.span.end,
            None => token.span.clone(),
        });
    }
    push(&mut statements, script, current);
    statements
}

/// [`statement_at_as`] for PostgreSQL.
pub fn statement_at(script: &str, offset: usize) -> Option<Statement<'_>> {
    statement_at_as(Dialect::Postgres, script, offset)
}

/// The statement a console runs for a caret at byte `offset`: the one it is in, or else
/// the last one that starts before it, so a caret just after `;` runs that statement.
pub fn statement_at_as(dialect: Dialect, script: &str, offset: usize) -> Option<Statement<'_>> {
    let statements = split_as(dialect, script);
    let before = statements.iter().rposition(|s| s.span.start <= offset);
    statements.into_iter().nth(before.unwrap_or(0))
}

fn push<'a>(statements: &mut Vec<Statement<'a>>, script: &'a str, span: Option<Range<usize>>) {
    if let Some(span) = span {
        statements.push(Statement {
            text: &script[span.clone()],
            span,
        });
    }
}

#[derive(Default)]
struct Nesting {
    parens: usize,
    blocks: usize,
    is_create: Option<bool>,
}

impl Nesting {
    fn is_top_level(&self) -> bool {
        self.parens == 0 && self.blocks == 0
    }

    fn track(&mut self, token: &Token, script: &str) {
        match token.kind {
            TokenKind::OpenParen => self.parens += 1,
            TokenKind::CloseParen => self.parens = self.parens.saturating_sub(1),
            TokenKind::Word => self.track_word(&token.text(script).to_ascii_lowercase()),
            _ => {}
        }
    }

    fn track_word(&mut self, word: &str) {
        let is_create = *self.is_create.get_or_insert(word == "create");
        if !is_create {
            return;
        }
        match word {
            "begin" | "case" => self.blocks += 1,
            "end" => self.blocks = self.blocks.saturating_sub(1),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(script: &str) -> Vec<&str> {
        split(script).into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn classifies_writes_by_their_first_keyword() {
        let is_write = |sql| split(sql)[0].is_write();
        assert!(is_write("INSERT into t values (1)"));
        assert!(is_write("/* c */ drop table t"));
        assert!(!is_write("select * from t"));
        assert!(!is_write("explain select 1"));
    }

    #[test]
    fn splits_on_top_level_semicolons() {
        assert_eq!(
            texts("insert into t values (1);\n insert into t values (2) ; commit"),
            vec![
                "insert into t values (1)",
                "insert into t values (2)",
                "commit"
            ]
        );
    }

    #[test]
    fn ignores_semicolons_in_strings_comments_and_parens() {
        assert_eq!(
            texts("select ';' -- ;\n; create rule r as on insert to t do (select 1; select 2);"),
            vec![
                "select ';'",
                "create rule r as on insert to t do (select 1; select 2)"
            ]
        );
    }

    #[test]
    fn each_dialect_has_its_own_comments_and_quotes() {
        // A script, the dialect that reads two statements in it, and one that ends the first
        // elsewhere.
        for (script, two, other) in [
            (
                "select 1 # a; b\n; select 2",
                Dialect::MySql,
                Dialect::Sqlite,
            ),
            (
                r"select 'a\'; b'; select 2",
                Dialect::MySql,
                Dialect::Postgres,
            ),
            ("select `a;b`; select 2", Dialect::MySql, Dialect::SqlServer),
            ("select [a;b]; select 2", Dialect::SqlServer, Dialect::MySql),
            (
                "select $$a;b$$; select 2",
                Dialect::Postgres,
                Dialect::MySql,
            ),
        ] {
            let read = split_as(two, script);
            assert_eq!(read.len(), 2, "{two} {script}");
            assert_ne!(split_as(other, script)[0], read[0], "{other} {script}");
            let last = statement_at_as(two, script, script.len()).map(|s| s.text);
            assert_eq!(last, Some("select 2"), "{two} {script}");
        }
    }

    #[test]
    fn keeps_atomic_function_bodies_whole() {
        let script =
            "create function f() returns int begin atomic select 1; select 2; end; select 3";
        assert_eq!(
            texts(script),
            vec![
                "create function f() returns int begin atomic select 1; select 2; end",
                "select 3"
            ]
        );
    }

    #[test]
    fn begin_as_a_transaction_command_is_its_own_statement() {
        assert_eq!(
            texts("begin; select 1; end;"),
            vec!["begin", "select 1", "end"]
        );
    }

    #[test]
    fn drops_empty_statements_and_reports_spans() {
        let script = " ;; select 1 ; ";
        let statements = split(script);
        assert_eq!(statements.len(), 1);
        assert_eq!(&script[statements[0].span.clone()], "select 1");
    }

    #[test]
    fn first_keyword_skips_comments() {
        let statements = split("/* x */ -- y\n  WITH a as (select 1) select * from a");
        assert_eq!(statements[0].first_keyword().as_deref(), Some("with"));
    }

    #[test]
    fn kind_names_only_known_statement_words() {
        let kind = |sql| split(sql)[0].kind();
        assert_eq!(kind("/* x */ -- y\n  SeLeCt 1"), "select");
        assert_eq!(kind("AUTH ann secret"), "auth");
        assert_eq!(kind("Password"), "other");
        assert_eq!(kind("(select 1)"), "other");
    }

    #[test]
    fn leading_tokens_are_lower_cased_words_and_symbols() {
        let statement = &split("/* a */ SHOW Count(*) -- b\n warnings")[0];
        assert_eq!(
            statement.leading_tokens(6),
            ["show", "count", "(", "*", ")", "warnings"]
        );
        assert_eq!(statement.leading_tokens(1), ["show"]);
    }

    #[test]
    fn statement_at_picks_the_statement_under_the_caret() {
        let script = "select 1;
select 2; 

select 3";
        let at = |offset| statement_at(script, offset).map(|s| s.text);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1"));
        assert_eq!(at(12), Some("select 2"));
        assert_eq!(at(21), Some("select 2"));
        assert_eq!(at(script.len()), Some("select 3"));
        assert_eq!(statement_at("  -- nothing", 0), None);
    }
}
