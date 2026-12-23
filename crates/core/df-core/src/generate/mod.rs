//! DDL generated from the catalog: the script of one table, of one view, or of a whole
//! schema.
//!
//! A schema script creates its types, then its sequences, so that column defaults can
//! read them, then its tables, so that no foreign key points to a table created later,
//! then their indexes, then the columns' ownership of sequences, then its views and
//! materialized views, each after the ones of the schema it reads. Sequences, tables and
//! materialized views come with their comments, and the last two with their indexes.
//! Partitioned and foreign tables, and the views that need them, are only named in a
//! note. Routines, triggers, the current values of sequences, the comments of types,
//! constraints and view columns, owners and grants are not part of it.

pub(crate) mod order;
mod sequences;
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
    let sequences = session.sequence_definitions(schema).await?;
    let objects = session.list_schema(schema).await?;
    // Listed under their parent, and no more part of the script than it is.
    let partitions: Vec<String> = objects
        .tables
        .iter()
        .flat_map(|table| table.partitions.clone())
        .collect();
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
    statements.extend(sequences::statements(&sequences));
    statements.extend(table::statements(&tables, schema));
    statements.extend(sequences::ownership(&sequences, &tables));
    let views = [objects.views, objects.materialized_views].concat();
    let unscripted = [left_out.as_slice(), &partitions].concat();
    let views = view::schema_statements(session, schema, &views, &unscripted).await?;
    statements.extend(views.statements);

    let tables_left_out = left_out
        .iter()
        .map(|name| note(schema, "not an ordinary table", name));
    let views_left_out = views.left_out.iter().map(|(name, read)| {
        let read = df_sql::quote::qualified(schema, read);
        note(
            schema,
            &format!("reads {read}, which is not included"),
            name,
        )
    });
    let notes: String = tables_left_out.chain(views_left_out).collect();
    Ok(notes + &script(&statements))
}

/// A comment line about an object the script leaves out. A name or reason cannot end it.
fn note(schema: &str, reason: &str, name: &str) -> String {
    let line = format!(
        "not included, {reason}: {}",
        df_sql::quote::qualified(schema, name)
    );
    format!("-- {}\n", line.replace(['\r', '\n'], " "))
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
