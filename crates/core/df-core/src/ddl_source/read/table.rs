//! `create table`: its columns and constraints, written as the server would print them.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, ForeignKey, KeyInfo, SequenceDefinition,
};
use df_sql::lexer::TokenKind;
use df_sql::quote::{ident, qualified};

use super::super::types;
use super::super::{DdlCatalog, DdlTable};
use super::Reader;

/// What ends a column's type or default.
const COLUMN_CLAUSES: [&str; 9] = [
    "check",
    "collate",
    "constraint",
    "default",
    "generated",
    "not",
    "null",
    "primary",
    "references",
];

const NOT_UNDERSTOOD: &str = "a part of its definition is not read";

pub(super) fn sequence(schema: &str, name: &str, data_type: &str) -> SequenceDefinition {
    SequenceDefinition {
        schema: schema.to_owned(),
        name: name.to_owned(),
        data_type: data_type.to_owned(),
        start: 1,
        increment: 1,
        min_value: 1,
        max_value: match data_type {
            "smallint" => i16::MAX.into(),
            "integer" => i32::MAX.into(),
            _ => i64::MAX,
        },
        cache: 1,
        cycle: false,
        comment: None,
        owned_by: None,
    }
}

/// Keys, then checks, then foreign keys, as the catalog query orders them.
pub(super) fn order_constraints(table: &mut DdlTable) {
    table.definition.constraints.sort_by_key(|constraint| {
        ["PRIMARY", "UNIQUE", "CHECK", "FOREIGN"]
            .iter()
            .position(|start| constraint.definition.starts_with(start))
    });
    // The driver lists keys and foreign keys by name.
    table.keys.sort_by(|a, b| a.name.cmp(&b.name));
    table.foreign_keys.sort_by(|a, b| a.name.cmp(&b.name));
    for key in table.keys.iter().filter(|key| key.primary) {
        for column in &mut table.definition.columns {
            column.not_null |= key.columns.contains(&column.name);
        }
    }
}

fn column_list(columns: &[String]) -> String {
    let columns: Vec<_> = columns.iter().map(|column| ident(column)).collect();
    columns.join(", ")
}

impl Reader<'_> {
    pub(super) fn create_table(&self, catalog: &mut DdlCatalog) {
        let code = &self.code;
        let Some((schema, name, open)) = self.table_name_at().and_then(|at| self.name(at)) else {
            return self.skipped(catalog, "its name is not understood");
        };
        if code.text(open) != "(" {
            return self.skipped(catalog, "only a `create table` with its columns is read");
        }
        let close = code.closing(open);
        let mut table = DdlTable::default();
        table.definition.ordinary = true;
        let mut sequences = Vec::new();
        let mut start = open + 1;
        while start < close {
            let end = self.element_end(start, close);
            let constraint = code.is_any(
                start,
                &[
                    "constraint",
                    "primary",
                    "unique",
                    "foreign",
                    "check",
                    "exclude",
                    "like",
                ],
            );
            let read = if constraint {
                self.table_constraint(&name, start, end, &mut table)
            } else {
                self.column(&schema, &name, start, end, &mut table, &mut sequences)
            };
            if !read {
                table.incomplete = Some(NOT_UNDERSTOOD.to_owned());
            }
            start = end + 1;
        }
        // Partitioning, inheritance and the like change what the table is.
        if (close + 1..code.len()).any(|i| code.is_any(i, &["inherits", "partition"])) {
            table.incomplete = Some("partitioned and inherited tables are not read".to_owned());
        }
        let found = catalog.schemas.entry(schema).or_default();
        found.sequences.extend(sequences);
        found.tables.insert(name, table);
    }

    /// The comma that ends the element at `start`, or `close`.
    fn element_end(&self, start: usize, close: usize) -> usize {
        let mut i = start;
        while i < close {
            match self.code.kind(i) {
                Some(TokenKind::OpenParen) => i = self.code.closing(i),
                _ if self.code.text(i) == "," => return i,
                _ => {}
            }
            i += 1;
        }
        close
    }

    /// The names in the parentheses at `open`, and the token after them.
    fn names_in(&self, open: usize) -> Option<(Vec<String>, usize)> {
        if self.code.text(open) != "(" {
            return None;
        }
        let close = self.code.closing(open);
        let names = (open + 1..close)
            .filter_map(|i| self.code.name(i))
            .collect();
        Some((names, close + 1))
    }

    /// The end of an expression that starts at `from`.
    fn expression_end(&self, from: usize, end: usize) -> usize {
        let mut i = from;
        while i < end {
            if self.code.kind(i) == Some(TokenKind::OpenParen) {
                i = self.code.closing(i);
            } else if i > from && self.code.is_any(i, &COLUMN_CLAUSES) {
                return i;
            }
            i += 1;
        }
        end
    }

    fn column(
        &self,
        schema: &str,
        table: &str,
        start: usize,
        end: usize,
        found: &mut DdlTable,
        sequences: &mut Vec<(String, SequenceDefinition)>,
    ) -> bool {
        let code = &self.code;
        let Some(name) = code.name(start) else {
            return false;
        };
        let type_end = (start + 1..end)
            .find(|&i| code.is_any(i, &COLUMN_CLAUSES))
            .unwrap_or(end);
        let mut column = ColumnDefinition {
            name: name.clone(),
            ..ColumnDefinition::default()
        };
        let written = code.name(start + 1).unwrap_or_default();
        if let Some(integer) = types::serial(&written) {
            column.type_name = integer.to_owned();
            column.not_null = true;
            column.default = ColumnDefault::Identity { always: false };
            let owner = format!("{table}_{name}_seq");
            let mut made = sequence(schema, &owner, integer);
            made.owned_by = Some((table.to_owned(), name.clone()));
            sequences.push((owner, made));
        } else {
            column.type_name = types::canonical(code, start + 1, type_end, self.default_schema);
        }

        let mut i = type_end;
        let mut constraint = None;
        let mut understood = true;
        while i < end {
            let next = if code.is(i, "constraint") {
                constraint = code.name(i + 1);
                i + 2
            } else if code.is(i, "not") && code.is(i + 1, "null") {
                column.not_null = true;
                i + 2
            } else if code.is(i, "null") {
                i + 1
            } else if code.is(i, "default") {
                let to = self.expression_end(i + 1, end);
                if to > i + 1 && !(to == i + 2 && code.is(i + 1, "null")) {
                    let expression = code.slice(i + 1, to - 1).to_owned();
                    column.default = ColumnDefault::Expression(expression);
                }
                to
            } else if code.is(i, "collate") {
                let at = if code.is_symbol(i + 2, ".") {
                    i + 3
                } else {
                    i + 1
                };
                column.collation = code.name(at).map(|c| qualified("pg_catalog", &c));
                at + 1
            } else if code.is(i, "generated") {
                match self.generated(i, &mut column) {
                    Some(next) => next,
                    None => return false,
                }
            } else if code.is(i, "primary") || code.is(i, "unique") {
                let primary = code.is(i, "primary");
                let next = i + 1 + usize::from(primary);
                self.key(table, constraint.take(), primary, vec![name.clone()], found);
                next
            } else if code.is(i, "references") {
                let columns = vec![name.clone()];
                let to = self.expression_end(i + 1, end);
                understood &= self.foreign_key(table, constraint.take(), columns, i, to, found);
                to
            } else if code.is(i, "check") && code.text(i + 1) == "(" {
                let close = code.closing(i + 1);
                let name = constraint
                    .take()
                    .unwrap_or_else(|| format!("{table}_{name}_check"));
                self.check(name, i + 1, close, found);
                close + 1
            } else {
                return false;
            };
            i = next;
        }
        found.definition.columns.push(column);
        understood
    }

    /// `generated { always | by default } as identity`, or `as (expression) stored`.
    fn generated(&self, at: usize, column: &mut ColumnDefinition) -> Option<usize> {
        let code = &self.code;
        let always = code.is(at + 1, "always");
        let mut i = at + if always { 2 } else { 3 };
        if !code.is(i, "as") {
            return None;
        }
        i += 1;
        if code.is(i, "identity") {
            column.not_null = true;
            column.default = ColumnDefault::Identity { always };
            i += 1;
            // Its sequence options.
            return Some(match code.text(i) {
                "(" => code.closing(i) + 1,
                _ => i,
            });
        }
        if code.text(i) != "(" {
            return None;
        }
        let close = code.closing(i);
        column.default = ColumnDefault::Generated {
            expression: code.slice(i + 1, close - 1).to_owned(),
            stored: code.is(close + 1, "stored"),
        };
        Some(close + 2)
    }

    /// A constraint of the whole table, in the tokens `start..end`.
    pub(super) fn table_constraint(
        &self,
        table: &str,
        start: usize,
        end: usize,
        found: &mut DdlTable,
    ) -> bool {
        let code = &self.code;
        let (constraint, at) = if code.is(start, "constraint") {
            (code.name(start + 1), start + 2)
        } else {
            (None, start)
        };
        // Several actions in one `alter table` are not read.
        if self.element_end(at, end) != end {
            return false;
        }
        if code.is(at, "primary") || code.is(at, "unique") {
            let primary = code.is(at, "primary");
            let Some((columns, _)) = self.names_in(at + 1 + usize::from(primary)) else {
                return false;
            };
            self.key(table, constraint, primary, columns, found);
            true
        } else if code.is(at, "foreign") {
            let Some((columns, next)) = self.names_in(at + 2) else {
                return false;
            };
            self.foreign_key(table, constraint, columns, next, end, found)
        } else if code.is(at, "check") && code.text(at + 1) == "(" {
            let name = constraint.unwrap_or_else(|| format!("{table}_check"));
            self.check(name, at + 1, code.closing(at + 1), found);
            true
        } else {
            // `exclude`, `like` and the like.
            false
        }
    }

    fn key(
        &self,
        table: &str,
        name: Option<String>,
        primary: bool,
        columns: Vec<String>,
        found: &mut DdlTable,
    ) {
        let name = name.unwrap_or_else(|| match primary {
            true => format!("{table}_pkey"),
            false => format!("{table}_{}_key", columns.join("_")),
        });
        let kind = if primary { "PRIMARY KEY" } else { "UNIQUE" };
        found.definition.constraints.push(ConstraintDefinition {
            name: name.clone(),
            definition: format!("{kind} ({})", column_list(&columns)),
            references: None,
        });
        found.keys.push(KeyInfo {
            name,
            columns,
            primary,
        });
    }

    fn check(&self, name: String, open: usize, close: usize, found: &mut DdlTable) {
        found.definition.constraints.push(ConstraintDefinition {
            name,
            definition: format!("CHECK {}", self.code.slice(open, close)),
            references: None,
        });
    }

    /// The `references` clause that starts at `at` and ends at `end`.
    fn foreign_key(
        &self,
        table: &str,
        name: Option<String>,
        columns: Vec<String>,
        at: usize,
        end: usize,
        found: &mut DdlTable,
    ) -> bool {
        let code = &self.code;
        let Some((schema, referenced, next)) = code
            .is(at, "references")
            .then(|| self.name(at + 1))
            .flatten()
        else {
            return false;
        };
        let (referenced_columns, next) = self.names_in(next).unwrap_or((Vec::new(), next));
        let name = name.unwrap_or_else(|| format!("{table}_{}_fkey", columns.join("_")));
        let mut definition = format!(
            "FOREIGN KEY ({}) REFERENCES {}",
            column_list(&columns),
            qualified(&schema, &referenced)
        );
        if !referenced_columns.is_empty() {
            definition = format!("{definition}({})", column_list(&referenced_columns));
        }
        // `on delete`, `deferrable` and the other options, as written.
        if next < end {
            definition = format!("{definition} {}", code.slice(next, end - 1));
        }
        found.definition.constraints.push(ConstraintDefinition {
            name: name.clone(),
            definition,
            references: Some((schema.clone(), referenced.clone())),
        });
        found.foreign_keys.push(ForeignKey {
            name,
            columns,
            referenced_schema: schema,
            referenced_table: referenced,
            referenced_columns,
        });
        true
    }
}
