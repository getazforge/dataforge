//! The tables to offer after `join`, those a foreign key reaches first.

use df_driver_api::ForeignKey;
use df_sql::quote;
use df_sql::references::{JoinSite, TableReference};

use super::resolve::{CurrentSchema, schema_of};
use super::{Suggestion, SuggestionKind, outside};
use crate::{CoreError, Explorer};

struct Table {
    schema: String,
    name: String,
    foreign_keys: Vec<ForeignKey>,
}

/// A table of the query, with how the `on` condition refers to it.
struct Source<'a> {
    table: &'a Table,
    qualifier: String,
}

pub(super) async fn suggest(
    site: &JoinSite,
    statement: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let tables = load(&site.tables, current_schema, explorer).await?;
    Ok(offer(site, statement, current_schema, &tables))
}

/// Every table of the schemas the query names and of the current one. A key that points into the query belongs
/// to the other table, so all of them have to be described.
async fn load(
    references: &[TableReference],
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Table>, CoreError> {
    let named = references
        .iter()
        .filter_map(|r| Some(r.schema.as_ref()?.name.as_str()));
    let mut schemas: Vec<&str> = Vec::new();
    for schema in named.chain(current_schema) {
        if !schemas.contains(&schema) {
            schemas.push(schema);
        }
    }
    let mut tables = Vec::new();
    for schema in schemas {
        let objects = explorer.schema(schema).await?;
        let names: Vec<String> = objects.tables.iter().map(|t| t.name.clone()).collect();
        for name in names {
            let foreign_keys = explorer.table(schema, &name).await?.foreign_keys.clone();
            tables.push(Table {
                schema: schema.to_owned(),
                name,
                foreign_keys,
            });
        }
    }
    Ok(tables)
}

fn offer(
    site: &JoinSite,
    statement: &str,
    current_schema: Option<&str>,
    tables: &[Table],
) -> Vec<Suggestion> {
    let current = current_schema.map(|schema| {
        let names = tables.iter().filter(|t| t.schema == schema);
        CurrentSchema::new(schema, names.map(|t| t.name.clone()), statement)
    });
    let sources: Vec<Source<'_>> = site
        .tables
        .iter()
        .filter_map(|reference| {
            let schema = schema_of(reference, current.as_ref())?;
            let table = tables
                .iter()
                .find(|t| t.schema == schema && t.name == reference.table.name)?;
            let qualifier = match &reference.alias {
                Some(alias) => quote::ident(&alias.name).into_owned(),
                None if reference.schema.is_some() => quote::qualified(&table.schema, &table.name),
                None => quote::ident(&table.name).into_owned(),
            };
            Some(Source { table, qualifier })
        })
        .collect();

    let mut joins: Vec<(&str, &str, String)> = Vec::new();
    for source in sources.iter().filter(|_| site.takes_on) {
        for key in &source.table.foreign_keys {
            let (schema, name) = (&key.referenced_schema, &key.referenced_table);
            let columns = key.columns.iter().zip(&key.referenced_columns);
            joins.push((schema, name, join_text(site, source, schema, name, columns)));
        }
        for other in tables {
            for key in &other.foreign_keys {
                if key.referenced_schema != source.table.schema
                    || key.referenced_table != source.table.name
                {
                    continue;
                }
                let columns = key.referenced_columns.iter().zip(&key.columns);
                let text = join_text(site, source, &other.schema, &other.name, columns);
                joins.push((&other.schema, &other.name, text));
            }
        }
    }
    // Stable: tables the query does not have yet move ahead of those it already joins,
    // and within each group those of the current schema lead.
    joins.sort_by_key(|(schema, name, _)| {
        let joined = sources
            .iter()
            .any(|s| s.table.schema == *schema && s.table.name == *name);
        (joined, outside(schema, current_schema))
    });

    let mut others: Vec<&Table> = tables
        .iter()
        .filter(|table| {
            !joins
                .iter()
                .any(|(schema, name, _)| table.schema == *schema && table.name == *name)
        })
        .collect();
    others.sort_by_key(|table| outside(&table.schema, current_schema));
    let others: Vec<Suggestion> = others
        .into_iter()
        .map(|table| Suggestion {
            name: table.name.clone(),
            kind: SuggestionKind::Table,
            insert: quote::qualified(&table.schema, &table.name),
        })
        .collect();
    joins
        .into_iter()
        .map(|(_, name, insert)| Suggestion {
            name: name.to_owned(),
            kind: SuggestionKind::Join,
            insert,
        })
        .chain(others)
        .collect()
}

/// `schema.table alias on source.a = alias.b and ...`, from `(source, joined)` columns.
fn join_text<'a>(
    site: &JoinSite,
    source: &Source<'_>,
    schema: &str,
    table: &str,
    columns: impl Iterator<Item = (&'a String, &'a String)>,
) -> String {
    let alias = new_alias(table, &site.names_in_use);
    let alias = quote::ident(&alias);
    let condition: Vec<String> = columns
        .map(|(ours, theirs)| {
            format!(
                "{}.{} = {alias}.{}",
                source.qualifier,
                quote::ident(ours),
                quote::ident(theirs)
            )
        })
        .collect();
    format!(
        "{} {alias} on {}",
        quote::qualified(schema, table),
        condition.join(" and ")
    )
}

/// The table's first letter, with a number when the statement already uses it.
fn new_alias(table: &str, names_in_use: &[String]) -> String {
    let letter: String = table
        .chars()
        .find(|c| c.is_alphabetic())
        .unwrap_or('t')
        .to_lowercase()
        .collect();
    let mut alias = letter.clone();
    let mut number = 0;
    while names_in_use.contains(&alias) {
        number += 1;
        alias = format!("{letter}{number}");
    }
    alias
}

#[cfg(test)]
mod tests;
