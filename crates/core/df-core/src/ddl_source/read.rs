//! Reading the statements that define tables, indexes and sequences. What is not one
//! of them, and what they say that is not understood, is reported and never guessed.

mod table;

use df_driver_api::{IndexDefinition, SequenceDefinition};
use df_sql::{Code, split};

use super::{DdlCatalog, DdlTable};
use crate::compare::NotCompared;

/// Statements that define no object of the catalog.
const IGNORED: [&str; 14] = [
    "analyze", "begin", "comment", "commit", "delete", "grant", "insert", "revoke", "rollback",
    "select", "set", "start", "update", "vacuum",
];

impl DdlCatalog {
    pub(super) fn read(scripts: &[String], default_schema: &str) -> Self {
        let mut catalog = Self::default();
        catalog
            .schemas
            .entry(default_schema.to_owned())
            .or_default();
        let statements: Vec<Reader<'_>> = scripts
            .iter()
            .flat_map(|script| split(script))
            .map(|statement| Reader {
                code: Code::read(statement.text).0,
                default_schema,
            })
            .collect();
        // Tables first: an index or a constraint may be written in an earlier file.
        let (tables, others): (Vec<_>, Vec<_>) = statements
            .iter()
            .partition(|statement| statement.table_name_at().is_some());
        for statement in tables {
            statement.create_table(&mut catalog);
        }
        for statement in others {
            statement.other(&mut catalog);
        }
        for schema in catalog.schemas.values_mut() {
            for table in schema.tables.values_mut() {
                table::order_constraints(table);
            }
        }
        catalog
    }
}

struct Reader<'a> {
    code: Code<'a>,
    default_schema: &'a str,
}

impl Reader<'_> {
    /// The first token after `words` from `at`, which may all be left out.
    fn skip(&self, at: usize, words: &[&str]) -> usize {
        (at..self.code.len())
            .find(|&i| !self.code.is_any(i, words))
            .unwrap_or(self.code.len())
    }

    /// `[schema.]name` at `at`: both, and the token after them.
    fn name(&self, at: usize) -> Option<(String, String, usize)> {
        let first = self.code.name(at)?;
        if self.code.is_symbol(at + 1, ".") {
            Some((first, self.code.name(at + 2)?, at + 3))
        } else {
            Some((self.default_schema.to_owned(), first, at + 1))
        }
    }

    /// Where the name of a `create table` starts; `None` for any other statement.
    fn table_name_at(&self) -> Option<usize> {
        let at = self.skip(1, &["global", "local", "temp", "temporary", "unlogged"]);
        (self.code.is(0, "create") && self.code.is(at, "table"))
            .then(|| self.skip(at + 1, &["if", "not", "exists"]))
    }

    fn skipped(&self, catalog: &mut DdlCatalog, reason: &str) {
        let start: Vec<&str> = (0..self.code.len().min(4))
            .map(|i| self.code.text(i))
            .collect();
        catalog.not_loaded.push(NotCompared {
            object: format!("{}…", start.join(" ")),
            reason: reason.to_owned(),
        });
    }

    fn other(&self, catalog: &mut DdlCatalog) {
        let code = &self.code;
        if code.is_empty() || code.is_any(0, &IGNORED) {
            return;
        }
        let read = if code.is(0, "create") && (code.is(1, "index") || code.is(2, "index")) {
            self.create_index(catalog)
        } else if code.is(0, "create") && code.is(1, "sequence") {
            self.create_sequence(catalog)
        } else if code.is(0, "alter") && code.is(1, "table") {
            self.alter_table(catalog)
        } else {
            None
        };
        if read.is_none() {
            self.skipped(catalog, "DDL data sources do not read this statement");
        }
    }

    fn table_mut<'c>(
        catalog: &'c mut DdlCatalog,
        schema: &str,
        table: &str,
    ) -> Option<&'c mut DdlTable> {
        catalog.schemas.get_mut(schema)?.tables.get_mut(table)
    }

    fn create_index(&self, catalog: &mut DdlCatalog) -> Option<()> {
        let code = &self.code;
        let unique = code.is(1, "unique");
        let at = self.skip(
            1,
            &["unique", "index", "concurrently", "if", "not", "exists"],
        );
        let (name, mut at) = if code.is(at, "on") {
            (None, at + 1)
        } else {
            (code.name(at), at + 2)
        };
        at = self.skip(at, &["only"]);
        let (schema, table, mut at) = self.name(at)?;
        let method = if code.is(at, "using") {
            at += 2;
            code.name(at - 1)?
        } else {
            "btree".to_owned()
        };
        if code.text(at) != "(" {
            return None;
        }
        let elements = code.slice(at, code.len() - 1).to_owned();
        let columns: Vec<String> = (at + 1..code.closing(at))
            .filter_map(|i| code.name(i))
            .collect();
        let name = name.unwrap_or_else(|| format!("{table}_{}_idx", columns.join("_")));
        let definition = &mut Self::table_mut(catalog, &schema, &table)?.definition;
        definition.indexes.push(IndexDefinition {
            schema,
            name,
            table,
            unique,
            method,
            elements,
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        });
        Some(())
    }

    /// Only the name and the numbers that say where it starts and how it steps.
    fn create_sequence(&self, catalog: &mut DdlCatalog) -> Option<()> {
        let code = &self.code;
        let (schema, name, at) = self.name(self.skip(2, &["if", "not", "exists"]))?;
        let number = |word: &str| {
            let at = (at..code.len()).find(|&i| code.is(i, word))?;
            let at = self.skip(at + 1, &["by", "with"]);
            let sign = if code.is_symbol(at, "-") { -1 } else { 1 };
            let at = at + usize::from(sign < 0);
            code.text(at).parse::<i64>().ok().map(|value| sign * value)
        };
        let sequence = SequenceDefinition {
            start: number("start").unwrap_or(1),
            increment: number("increment").unwrap_or(1),
            ..table::sequence(&schema, &name, "bigint")
        };
        let found = catalog.schemas.entry(schema).or_default();
        found.sequences.insert(name, sequence);
        Some(())
    }

    /// `add constraint`, which is read; anything else leaves the table incomplete.
    fn alter_table(&self, catalog: &mut DdlCatalog) -> Option<()> {
        let (schema, table, at) = self.name(self.skip(2, &["if", "exists", "only"]))?;
        let found = Self::table_mut(catalog, &schema, &table)?;
        let constraint = self.code.is(at, "add")
            && self.code.is_any(
                at + 1,
                &["constraint", "primary", "unique", "foreign", "check"],
            );
        if !constraint || !self.table_constraint(&table, at + 1, self.code.len(), found) {
            found.incomplete = Some("an `alter table` of the files is not read".to_owned());
        }
        Some(())
    }
}
