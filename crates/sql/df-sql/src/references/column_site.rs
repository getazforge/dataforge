//! Where a column can be typed on its own, and the tables it can come from.

use super::{TableReference, Words, table_references_as};
use crate::lexer::{TokenKind, tokenize_as};
use crate::{Dialect, statement_at_as};

/// Words an expression can follow.
const BEFORE_OPERAND: [&str; 16] = [
    "select", "distinct", "all", "where", "and", "or", "not", "having", "on", "by", "case", "when",
    "then", "else", "like", "between",
];

/// Punctuation an expression can follow. `.` asks for the columns of one name, and `:` is
/// followed by a type.
const OPERATORS: [&str; 12] = [",", "=", "<", ">", "+", "-", "*", "/", "%", "|", "&", "!"];

/// The tables of the query at `caret`, a byte offset, when a column is expected there
/// without a qualifier: in its select list, `where`, `group by`, `having`, `order by` or an
/// `on`. A subquery has only its own tables, as has each side of a `union`.
pub fn column_site(dialect: Dialect, sql: &str, caret: usize) -> Option<Vec<TableReference>> {
    let in_comment = tokenize_as(dialect, sql).iter().any(|token| {
        token.kind == TokenKind::Comment && token.span.start < caret && caret <= token.span.end
    });
    if in_comment {
        return None;
    }
    let all = Words::new(dialect, sql);
    let last = all.tokens.iter().rev().find(|t| t.span.start < caret)?;
    let statement = statement_at_as(dialect, sql, last.span.start)?;
    let words = Words::new(dialect, statement.text);
    let caret = caret.checked_sub(statement.span.start)?;
    let before = words.tokens.iter().rposition(|t| t.span.start < caret)?;
    if !words.expects_operand(before, caret) || !words.in_column_clause(before) {
        return None;
    }
    let block = words.block_of(before);
    let mut tables = table_references_as(dialect, statement.text);
    tables.retain(|reference| {
        let start = reference.table.span.start;
        let at = words.tokens.partition_point(|t| t.span.start < start);
        words.block_of(at) == block && !words.is_insert_target(at)
    });
    Some(tables)
}

impl Words<'_> {
    /// Whether an expression can start at `caret`, which the token at `before` precedes.
    fn expects_operand(&self, before: usize, caret: usize) -> bool {
        let token = &self.tokens[before];
        match token.kind {
            TokenKind::OpenParen => true,
            TokenKind::Word => token.span.end < caret && self.is(Some(before), &BEFORE_OPERAND),
            TokenKind::Symbol => {
                let text = token.text(self.source);
                // `select *` and `a, *` name every column; they multiply nothing.
                let star = text == "*"
                    && before
                        .checked_sub(1)
                        .is_some_and(|at| self.is(Some(at), &["select"]) || self.symbol(at, ","));
                !star && token.span.end <= caret && OPERATORS.contains(&text)
            }
            _ => false,
        }
    }

    /// Whether the clause that the token at `at` is in names columns.
    fn in_column_clause(&self, at: usize) -> bool {
        let mut depth = 0;
        for at in (0..=at).rev() {
            match self.tokens[at].kind {
                TokenKind::CloseParen => depth += 1,
                TokenKind::OpenParen if depth > 0 => depth -= 1,
                TokenKind::Word if depth == 0 => match self.keyword(at).as_deref() {
                    Some("select" | "where" | "having" | "on" | "by") => return true,
                    // `extract(year from x)` is not a clause.
                    Some("from") if self.belongs_to_query(at) => return false,
                    Some("join" | "limit" | "offset" | "into" | "values" | "set") => return false,
                    _ => {}
                },
                _ => {}
            }
        }
        false
    }

    /// Where the query that the token at `at` belongs to starts: after the parenthesis of
    /// its subquery, or after a `union` and the like. Other parentheses are part of it.
    fn block_of(&self, at: usize) -> usize {
        let mut depth = 0;
        for at in (0..at).rev() {
            match self.tokens[at].kind {
                TokenKind::CloseParen => depth += 1,
                TokenKind::OpenParen if depth > 0 => depth -= 1,
                TokenKind::OpenParen if self.is(Some(at + 1), &["select", "with"]) => {
                    return at + 1;
                }
                _ if depth == 0 && self.is(Some(at), &["union", "intersect", "except"]) => {
                    return at + 1;
                }
                _ => {}
            }
        }
        0
    }

    /// Whether the name at `at` is the table an `insert` writes, which its query cannot read.
    fn is_insert_target(&self, at: usize) -> bool {
        // The name may have its schema before it.
        let name = if at > 1 && self.symbol(at - 1, ".") {
            at - 2
        } else {
            at
        };
        name > 1 && self.is(Some(name - 1), &["into"]) && self.is(Some(name - 2), &["insert"])
    }
}
