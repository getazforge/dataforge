//! Which table a reference of the statement stands for.

use df_sql::refactor::cte_names;
use df_sql::references::TableReference;

/// The tables of the tab's current schema that the statement can name without it.
pub(super) struct CurrentSchema<'a> {
    name: &'a str,
    tables: Vec<String>,
}

impl<'a> CurrentSchema<'a> {
    /// `tables` are those the schema `name` has. A `with` clause of `statement` takes a
    /// name away from them.
    pub fn new(name: &'a str, tables: impl IntoIterator<Item = String>, statement: &str) -> Self {
        let ctes = cte_names(statement);
        let tables = tables.into_iter().filter(|t| !ctes.contains(t)).collect();
        Self { name, tables }
    }
}

/// The schema of the table `reference` names: the one written, or else the current one
/// when it has that table. Without a current schema the search path is unknown.
pub(super) fn schema_of<'a>(
    reference: &'a TableReference,
    current: Option<&CurrentSchema<'a>>,
) -> Option<&'a str> {
    match &reference.schema {
        Some(schema) => Some(&schema.name),
        None => current
            .filter(|c| c.tables.contains(&reference.table.name))
            .map(|c| c.name),
    }
}
