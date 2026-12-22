//! The tables to offer after `join`, those a foreign key reaches first.

use df_driver_api::ForeignKey;
use df_sql::quote;
use df_sql::references::{JoinSite, TableReference};

use super::{Suggestion, SuggestionKind};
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
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let tables = load(&site.tables, explorer).await?;
    Ok(offer(site, &tables))
}

/// Every table of the schemas the query names. A key that points into the query belongs
/// to the other table, so all of them have to be described.
async fn load(
    references: &[TableReference],
    explorer: &mut Explorer,
) -> Result<Vec<Table>, CoreError> {
    let mut schemas: Vec<&str> = Vec::new();
    for schema in references.iter().filter_map(|r| r.schema.as_ref()) {
        if !schemas.contains(&schema.name.as_str()) {
            schemas.push(&schema.name);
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

fn offer(site: &JoinSite, tables: &[Table]) -> Vec<Suggestion> {
    // A table written without its schema depends on the search path, so it is left out.
    let sources: Vec<Source<'_>> = site
        .tables
        .iter()
        .filter_map(|reference| {
            let schema = &reference.schema.as_ref()?.name;
            let table = tables
                .iter()
                .find(|t| &t.schema == schema && t.name == reference.table.name)?;
            let qualifier = match &reference.alias {
                Some(alias) => quote::ident(&alias.name).into_owned(),
                None => quote::qualified(&table.schema, &table.name),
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
    // Stable: tables the query does not have yet move ahead of those it already joins.
    joins.sort_by_key(|(schema, name, _)| {
        sources
            .iter()
            .any(|s| s.table.schema == *schema && s.table.name == *name)
    });

    let others = tables.iter().filter(|table| {
        !joins
            .iter()
            .any(|(schema, name, _)| table.schema == *schema && table.name == *name)
    });
    let others: Vec<Suggestion> = others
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
