//! Which table a reference of the statement stands for, and how one offered is written.

use df_sql::Dialect;
use df_sql::quote::ident_for;
use df_sql::refactor::cte_names;
use df_sql::references::TableReference;

use crate::{CoreError, Explorer};

/// The first of `items` that `written` names. PostgreSQL's names are already as its catalog
/// has them. On the others the server's settings say whether case matters: where it does,
/// what runs is written exactly, so the exact name wins; else one that differs only in case.
pub(crate) fn named<'i, T>(
    dialect: Dialect,
    items: &'i [T],
    name: impl Fn(&T) -> Option<&str>,
    written: &str,
) -> Option<&'i T> {
    let find = |same: &dyn Fn(&str) -> bool| items.iter().find(|item| name(item).is_some_and(same));
    find(&|name| name == written).or_else(|| {
        let written = written.to_lowercase();
        find(&|name| dialect != Dialect::Postgres && name.to_lowercase() == written)
    })
}

/// The schema `written` as the explorer lists it, or as written when it does not.
pub(super) async fn listed_schema(
    dialect: Dialect,
    written: String,
    explorer: &mut Explorer,
) -> Result<String, CoreError> {
    if dialect == Dialect::Postgres {
        return Ok(written);
    }
    let schemas = explorer.cached_schemas().await?;
    let listed = named(dialect, &schemas, |schema| Some(schema), &written).cloned();
    Ok(listed.unwrap_or(written))
}

/// The tables of the tab's current schema that the statement can name without it.
pub(super) struct CurrentSchema<'a> {
    dialect: Dialect,
    name: &'a str,
    tables: Vec<String>,
}

impl<'a> CurrentSchema<'a> {
    /// `tables` are those the schema `name` has. A `with` clause of `statement` takes a
    /// name away from them.
    pub fn new(
        dialect: Dialect,
        name: &'a str,
        tables: impl IntoIterator<Item = String>,
        statement: &str,
    ) -> Self {
        let ctes = cte_names(dialect, statement);
        let is_cte = |table: &String| named(dialect, &ctes, |cte| Some(cte), table).is_some();
        Self {
            dialect,
            name,
            tables: tables.into_iter().filter(|table| !is_cte(table)).collect(),
        }
    }

    fn has(&self, table: &str) -> bool {
        named(self.dialect, &self.tables, |name| Some(name), table).is_some()
    }
}

/// `schema.table` as completion inserts it.
pub(super) fn qualified(dialect: Dialect, schema: &str, table: &str) -> String {
    let (schema, table) = (ident_for(dialect, schema), ident_for(dialect, table));
    format!("{schema}.{table}")
}

/// How the statement names a column's table: by its alias, else as it wrote the table,
/// which `schema` and `table` spell.
pub(super) fn qualifier(
    dialect: Dialect,
    reference: &TableReference,
    schema: &str,
    table: &str,
) -> String {
    match &reference.alias {
        Some(alias) => ident_for(dialect, &alias.name).into_owned(),
        None if reference.schema.is_some() => qualified(dialect, schema, table),
        None => ident_for(dialect, table).into_owned(),
    }
}

/// The name to insert for a table the statement does not have yet. MySQL, MariaDB and SQLite
/// need no schema for one of the session's own, unless the statement's `with` takes its name.
pub(super) fn offered_name(
    dialect: Dialect,
    current: Option<&CurrentSchema<'_>>,
    schema: &str,
    table: &str,
) -> String {
    let bare = matches!(dialect, Dialect::MySql | Dialect::Sqlite)
        && current.is_some_and(|c| c.name == schema && c.tables.iter().any(|t| t == table));
    match bare {
        true => ident_for(dialect, table).into_owned(),
        false => qualified(dialect, schema, table),
    }
}

pub(super) fn alias(reference: &TableReference) -> Option<&str> {
    reference.alias.as_ref().map(|alias| alias.name.as_str())
}

/// Whether `word` is an alias or a table's name among `references`, even one whose schema
/// is unknown.
pub(super) fn is_alias_or_table(
    dialect: Dialect,
    references: &[TableReference],
    word: &str,
) -> bool {
    named(dialect, references, alias, word).is_some()
        || named(dialect, references, |r| Some(&r.table.name), word).is_some()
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
            .filter(|c| c.has(&reference.table.name))
            .map(|c| c.name),
    }
}
