//! The index differences that go out of the script with a column: PostgreSQL refuses an
//! index on a column that was not added, and an extra column that stays keeps its indexes.

use df_driver_api::IndexDefinition;
use df_sql::lexer::{TokenKind, tokenize};
use df_sql::quote::unquote_ident;

use super::{Comparison, Difference};

impl Comparison {
    /// Whether the script leaves a difference as it is, by itself or with a column.
    pub fn is_left_out(&self, at: usize) -> bool {
        self.left_out.contains(&at) || self.held_by(at).next().is_some()
    }

    /// The left out columns that take this index difference with them.
    pub fn held_by(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        // The index, and whether the script would create it.
        let index = self
            .differences
            .get(at)
            .and_then(|difference| match difference {
                Difference::MissingIndex { table, index }
                | Difference::ChangedIndex { table, index } => Some((table, index, true)),
                Difference::ExtraIndex { table, name } => {
                    let compared = self.tables.iter().find(|t| t.name == *table)?;
                    let indexes = &compared.target.as_ref()?.indexes;
                    let index = indexes.iter().find(|i| i.name == *name)?;
                    Some((table, index, false))
                }
                _ => None,
            });
        self.left_out.iter().copied().filter(move |&column| {
            index.is_some_and(
                |(table, index, created)| match self.differences.get(column) {
                    Some(Difference::MissingColumn { table: of, column }) => {
                        created && of == table && uses(index, &column.name)
                    }
                    Some(Difference::ExtraColumn { table: of, name }) => {
                        !created && of == table && uses(index, name)
                    }
                    _ => false,
                },
            )
        })
    }
}

/// Whether the column is named in the index's columns, expressions or clauses.
fn uses(index: &IndexDefinition, column: &str) -> bool {
    let elements = index.elements.as_str();
    let mut tokens = tokenize(elements);
    tokens.retain(|token| !token.kind.is_trivia());
    tokens.iter().enumerate().any(|(at, token)| {
        let text = token.text(elements);
        match token.kind {
            TokenKind::QuotedIdent => unquote_ident(text).is_some_and(|name| name == column),
            TokenKind::Word => {
                // A function or a clause, a cast's type, a collation or `nulls last`.
                let called = tokens
                    .get(at + 1)
                    .is_some_and(|next| next.kind == TokenKind::OpenParen);
                let named = at.checked_sub(1).is_some_and(|before| {
                    let before = tokens[before].text(elements);
                    before == ":"
                        || before.eq_ignore_ascii_case("collate")
                        || before.eq_ignore_ascii_case("nulls")
                });
                !called && !named && text.to_ascii_lowercase() == column
            }
            _ => false,
        }
    })
}
