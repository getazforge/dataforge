//! Where a statement that writes, or calls, names what it acts on.

use super::column_site::in_comment;
use super::{TableReference, Words};
use crate::Dialect;

/// What the table being typed is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteSite {
    /// Its rows change, which a view can take too.
    Rows,
    /// `truncate`, which only a table takes.
    Truncate,
}

/// Whether `caret`, a byte offset, comes after `insert into`, `update`, `delete from`,
/// `truncate [table]` or `merge into` and a space.
pub fn write_site(dialect: Dialect, sql: &str, caret: usize) -> Option<WriteSite> {
    let words = Words::new(dialect, sql);
    let at = words.spaced_word_before(caret, &["into", "from", "update", "truncate", "table"])?;
    let before = at.checked_sub(1);
    match words.keyword(at)?.as_str() {
        "into" if words.is(before, &["insert", "merge"]) => Some(WriteSite::Rows),
        "from" if words.is(before, &["delete"]) => Some(WriteSite::Rows),
        "update" if words.starts_statement(at) => Some(WriteSite::Rows),
        "truncate" if words.starts_statement(at) => Some(WriteSite::Truncate),
        "table" => before
            .filter(|&at| words.is(Some(at), &["truncate"]) && words.starts_statement(at))
            .map(|_| WriteSite::Truncate),
        _ => None,
    }
}

/// The table of `insert into t (` when `caret`, a byte offset, is where one of its columns
/// is listed.
pub fn insert_columns_site(dialect: Dialect, sql: &str, caret: usize) -> Option<TableReference> {
    if in_comment(dialect, sql, caret) {
        return None;
    }
    let words = Words::new(dialect, sql);
    let mut at = words.tokens.iter().rposition(|t| t.span.start < caret)?;
    // Back over the columns already listed.
    while words.symbol(at, ",") {
        words.part(at.checked_sub(1)?)?;
        at = at.checked_sub(2)?;
    }
    if !words.symbol(at, "(") {
        return None;
    }
    let qualified = at > 2 && words.symbol(at - 2, ".");
    let name = at.checked_sub(if qualified { 3 } else { 1 })?;
    let inserted =
        words.is(name.checked_sub(1), &["into"]) && words.is(name.checked_sub(2), &["insert"]);
    let (table, end) = words.name_at(name)?;
    (inserted && end == at).then_some(table)
}

/// Whether `caret`, a byte offset, comes after the word that calls a procedure and a space.
pub fn call_site(dialect: Dialect, sql: &str, caret: usize) -> bool {
    let calls: &[&str] = match dialect {
        Dialect::Postgres | Dialect::MySql => &["call"],
        Dialect::SqlServer => &["exec", "execute"],
        Dialect::Sqlite => &[],
    };
    Words::new(dialect, sql)
        .spaced_word_before(caret, calls)
        .is_some()
}
