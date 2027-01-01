//! The columns to offer: of one table after its name and a dot, or of all those of a query
//! where a column is written on its own.

use df_driver_api::ColumnInfo;
use df_sql::Dialect;
use df_sql::quote::ident_for;
use df_sql::references::TableReference;

use super::resolve::{CurrentSchema, listed_schema, named, qualifier, schema_of};
use super::{Suggestion, SuggestionKind};
use crate::{CoreError, Explorer};

/// The current schema's tables and views, read only for a statement that leaves a schema out.
pub(super) async fn current_tables<'a>(
    dialect: Dialect,
    references: &[TableReference],
    statement: &str,
    current_schema: Option<&'a str>,
    explorer: &mut Explorer,
) -> Result<Option<CurrentSchema<'a>>, CoreError> {
    let Some(name) = current_schema.filter(|_| references.iter().any(|r| r.schema.is_none()))
    else {
        return Ok(None);
    };
    let objects = explorer.schema(name).await?;
    let tables = objects.tables.iter().map(|t| t.name.clone());
    let names = tables.chain(objects.views.iter().cloned());
    Ok(Some(CurrentSchema::new(dialect, name, names, statement)))
}

/// The columns of `schema.table`, in table order.
pub(super) async fn of_table(
    dialect: Dialect,
    schema: String,
    table: &str,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let schema = listed_schema(dialect, schema, explorer).await?;
    let details = explorer.table(&schema, table).await?;
    Ok(details
        .columns
        .iter()
        .map(|column| suggestion(dialect, column, None))
        .collect())
}

/// The columns of the tables of `references` that are in the catalog, in the order the
/// statement names them.
pub(super) async fn in_tables(
    dialect: Dialect,
    references: &[TableReference],
    statement: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let current = current_tables(dialect, references, statement, current_schema, explorer).await?;
    let mut tables = Vec::new();
    for reference in references {
        let Some(schema) = schema_of(reference, current.as_ref()) else {
            continue;
        };
        let schema = listed_schema(dialect, schema.to_owned(), explorer).await?;
        let name = &reference.table.name;
        let columns = explorer.table(&schema, name).await?.columns.clone();
        tables.push((qualifier(dialect, reference, &schema, name), columns));
    }
    Ok(offer(dialect, &tables))
}

/// `tables` are `(qualifier, columns)`. A name that two of them have is inserted with the
/// qualifier of the one it comes from.
fn offer(dialect: Dialect, tables: &[(String, Vec<ColumnInfo>)]) -> Vec<Suggestion> {
    let has = |columns: &[ColumnInfo], name: &str| {
        named(dialect, columns, |c| Some(&c.name), name).is_some()
    };
    let mut suggestions = Vec::new();
    for (at, (qualifier, columns)) in tables.iter().enumerate() {
        for column in columns {
            let shared = tables
                .iter()
                .enumerate()
                .any(|(other, (_, theirs))| other != at && has(theirs, &column.name));
            suggestions.push(suggestion(
                dialect,
                column,
                shared.then_some(qualifier.as_str()),
            ));
        }
    }
    suggestions
}

fn suggestion(dialect: Dialect, column: &ColumnInfo, qualifier: Option<&str>) -> Suggestion {
    let name = ident_for(dialect, &column.name);
    Suggestion {
        name: column.name.clone(),
        kind: SuggestionKind::Column {
            type_name: column.type_name.clone(),
        },
        insert: match qualifier {
            Some(qualifier) => format!("{qualifier}.{name}"),
            None => name.into_owned(),
        },
    }
}
