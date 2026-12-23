//! DDL generated from the catalog: the script of one table, of one view, or of a whole
//! schema.
//!
//! A schema script creates its types, then its tables, so that no foreign key points to
//! a table created later, then their indexes, then its views and materialized views,
//! each after the ones of the schema it reads. A materialized view comes with its
//! comment and indexes. Routines, triggers, sequences, the comments of types and
//! tables, owners and grants are not part of it.

pub(crate) mod order;
pub(crate) mod table;
#[cfg(test)]
mod tests;
mod types;
mod view;

pub use view::view_ddl;

use df_driver_api::{Engine, Session, TableDefinition, TableEntry};

use crate::CoreError;
use crate::schema::postgres_only;

/// The script of one table, created in `target_schema`: the table's own schema, or
/// another one to copy it there. References to itself follow it; its types and the
/// tables it points to stay where they are.
pub async fn table_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    table: &str,
    target_schema: &str,
) -> Result<String, CoreError> {
    postgres_only(engine)?;
    let definition = session
        .table_definition(schema, table)
        .await?
        .ok_or_else(|| CoreError::TableNotFound(format!("{schema}.{table}")))?;
    if !definition.ordinary {
        return Err(CoreError::NoDdl(format!("{schema}.{table}")));
    }
    let named = table::Named {
        schema,
        name: table,
        definition,
    };
    Ok(script(&table::statements(&[named], target_schema)))
}

/// The script that recreates `schema` on a database that does not have it.
pub async fn schema_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
) -> Result<String, CoreError> {
    postgres_only(engine)?;
    let types = session.type_definitions(schema).await?;
    let objects = session.list_schema(schema).await?;
    let (read, left_out) = read_listed(session, schema, objects.tables).await?;
    let (names, definitions): (Vec<String>, Vec<TableDefinition>) = read.into_iter().unzip();
    let tables: Vec<table::Named> = names
        .iter()
        .zip(definitions)
        .map(|(name, definition)| table::Named {
            schema,
            name,
            definition,
        })
        .collect();

    let mut statements = vec![df_sql::ddl::create_schema(schema)];
    statements.extend(types::statements(schema, &types));
    statements.extend(table::statements(&tables, schema));
    let views = [objects.views, objects.materialized_views].concat();
    statements.extend(view::schema_statements(session, schema, &views).await?);
    let notes: String = left_out
        .iter()
        .map(|name| {
            format!(
                "-- not included, not an ordinary table: {}\n",
                df_sql::quote::qualified(schema, name).replace(['\r', '\n'], " ")
            )
        })
        .collect();
    Ok(notes + &script(&statements))
}

/// The ordinary tables of `schema` in the listing's order, so the same schema always
/// gives the same script, and the names of the tables that are not ordinary.
pub(crate) async fn read_tables(
    session: &mut dyn Session,
    schema: &str,
) -> Result<(Vec<(String, TableDefinition)>, Vec<String>), CoreError> {
    let entries = session.list_schema(schema).await?.tables;
    read_listed(session, schema, entries).await
}

/// [`read_tables`] of a schema that is already listed.
async fn read_listed(
    session: &mut dyn Session,
    schema: &str,
    entries: Vec<TableEntry>,
) -> Result<(Vec<(String, TableDefinition)>, Vec<String>), CoreError> {
    let mut tables = Vec::new();
    let mut left_out = Vec::new();
    for entry in entries {
        match session.table_definition(schema, &entry.name).await? {
            Some(definition) if definition.ordinary => tables.push((entry.name, definition)),
            _ => left_out.push(entry.name),
        }
    }
    Ok((tables, left_out))
}

fn script(statements: &[String]) -> String {
    statements
        .iter()
        .map(|statement| format!("{statement};\n"))
        .collect()
}
