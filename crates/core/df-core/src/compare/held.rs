//! What goes out of the script with a column: PostgreSQL refuses an index or a generated
//! column that reads a column that was not added, and a foreign key to one. An extra column
//! that stays keeps its indexes.

use df_driver_api::{ColumnDefault, ConstraintDefinition, IndexDefinition, TableDefinition};
use df_sql::lexer::{Token, TokenKind, tokenize};
use df_sql::quote::unquote_ident;

use super::{Comparison, Difference};

impl Comparison {
    /// Whether the script leaves a difference as it is, by itself or with a column.
    pub fn is_left_out(&self, at: usize) -> bool {
        self.left_out.contains(&at) || self.held_by(at).next().is_some()
    }

    /// The left out columns that take this index or generated column difference with them.
    pub fn held_by(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let difference = self.differences.get(at);
        self.left_out.iter().copied().filter(move |&column| {
            column != at && difference.is_some_and(|found| self.needs(found, column))
        })
    }

    /// Whether the script cannot, or must not, take on `difference` without `column`.
    fn needs(&self, difference: &Difference, column: usize) -> bool {
        match difference {
            Difference::MissingColumn { table, column: of } => match &of.default {
                ColumnDefault::Generated { expression, .. } => self
                    .not_added(column, table)
                    .any(|name| uses(expression, name)),
                _ => false,
            },
            Difference::MissingIndex { table, index }
            | Difference::ChangedIndex { table, index } => self
                .not_added(column, table)
                .any(|name| uses(&index.elements, name)),
            Difference::ExtraIndex { table, name } => {
                let kept = self.target_table(table);
                let index = kept.and_then(|t| t.indexes.iter().find(|i| i.name == *name));
                matches!(
                    (index, self.differences.get(column)),
                    (Some(index), Some(Difference::ExtraColumn { table: of, name }))
                        if of == table && uses(&index.elements, name)
                )
            }
            _ => false,
        }
    }

    /// The columns of `table` the script does not add when the difference at `column` is
    /// left out: that one, if it is a missing column, and the generated ones reading it.
    fn not_added<'a>(&'a self, column: usize, table: &'a str) -> impl Iterator<Item = &'a str> {
        let name = match self.differences.get(column) {
            Some(Difference::MissingColumn { table: of, column }) if of == table => {
                Some(column.name.as_str())
            }
            _ => None,
        };
        let generated = self.differences.iter().filter_map(move |difference| {
            let Difference::MissingColumn { table: of, column } = difference else {
                return None;
            };
            let ColumnDefault::Generated { expression, .. } = &column.default else {
                return None;
            };
            (of == table && uses(expression, name?)).then_some(column.name.as_str())
        });
        name.into_iter().chain(generated)
    }

    /// Whether a new table's foreign key has to go without being created: it points to a
    /// column that is not added, or to a unique index held back with one, and the target
    /// has no other key there.
    pub(super) fn holds_key(&self, key: &ConstraintDefinition) -> bool {
        let Some((_, table)) = key
            .references
            .as_ref()
            .filter(|(schema, _)| *schema == self.target)
        else {
            return false;
        };
        let Some(columns) = referenced_columns(&key.definition) else {
            return false;
        };
        let not_added = |column: &usize| {
            self.not_added(*column, table)
                .any(|name| columns.iter().any(|c| c == name))
        };
        let backs = |index: &IndexDefinition| {
            index.unique && key_columns(&index.elements).is_some_and(|of| same(&of, &columns))
        };
        let mut held_back = false;
        let mut created = false;
        for (at, difference) in self.differences.iter().enumerate() {
            if let Difference::MissingIndex { table: of, index }
            | Difference::ChangedIndex { table: of, index } = difference
                && of == table
                && backs(index)
            {
                held_back |= self.held_by(at).next().is_some();
                created |= !self.is_left_out(at);
            }
        }
        let there = self.target_table(table).is_some_and(|definition| {
            definition.indexes.iter().any(backs)
                || definition.constraints.iter().any(|constraint| {
                    let sql = &constraint.definition;
                    (sql.starts_with("PRIMARY KEY") || sql.starts_with("UNIQUE"))
                        && key_columns(sql).is_some_and(|of| same(&of, &columns))
                })
        });
        self.left_out.iter().any(not_added) || held_back && !created && !there
    }

    fn target_table(&self, name: &str) -> Option<&TableDefinition> {
        let compared = self.tables.iter().find(|t| t.name == name)?;
        compared.target.as_ref()
    }
}

/// Whether the column is named in `sql`: an index's columns and clauses, or the
/// expression of a generated column.
fn uses(sql: &str, column: &str) -> bool {
    let tokens = significant(sql);
    tokens.iter().enumerate().any(|(at, token)| {
        let text = token.text(sql);
        match token.kind {
            TokenKind::QuotedIdent => unquote_ident(text).is_some_and(|name| name == column),
            TokenKind::Word => {
                // A function, a clause or a schema, a cast's type, a collation or `nulls last`.
                let called = tokens
                    .get(at + 1)
                    .is_some_and(|next| next.kind == TokenKind::OpenParen || next.text(sql) == ".");
                let named = at.checked_sub(1).is_some_and(|before| {
                    let before = tokens[before].text(sql);
                    before == ":"
                        || before == "."
                        || before.eq_ignore_ascii_case("collate")
                        || before.eq_ignore_ascii_case("nulls")
                });
                !called && !named && text.to_ascii_lowercase() == column
            }
            _ => false,
        }
    })
}

fn significant(sql: &str) -> Vec<Token> {
    let mut tokens = tokenize(sql);
    tokens.retain(|token| !token.kind.is_trivia());
    tokens
}

/// The columns a foreign key points to, from its definition.
fn referenced_columns(key: &str) -> Option<Vec<String>> {
    let tokens = significant(key);
    let references = tokens
        .iter()
        .find(|token| token.text(key).eq_ignore_ascii_case("references"))?;
    key_columns(&key[references.span.end..])
}

/// The names of the first parenthesized list in `sql`, without what orders them. `None`
/// with an expression among them, or with a `where`: no foreign key can use such an index.
fn key_columns(sql: &str) -> Option<Vec<String>> {
    let tokens = significant(sql);
    if tokens
        .iter()
        .any(|t| t.text(sql).eq_ignore_ascii_case("where"))
    {
        return None;
    }
    let open = tokens.iter().position(|t| t.kind == TokenKind::OpenParen)?;
    let list = &tokens[open + 1..];
    let list = &list[..list.iter().position(|t| t.kind == TokenKind::CloseParen)?];
    if list.iter().any(|t| t.kind == TokenKind::OpenParen) {
        return None;
    }
    list.split(|t| t.text(sql) == ",")
        .map(|element| {
            let first = element.first()?;
            let text = first.text(sql);
            match first.kind {
                TokenKind::QuotedIdent => unquote_ident(text),
                _ => Some(text.to_ascii_lowercase()),
            }
        })
        .collect()
}

/// Whether two keys are on the same columns, in any order.
fn same(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|column| b.contains(column))
}
