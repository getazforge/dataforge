//! DDL generated from the catalog: the script of one table, or of a whole schema.
//!
//! A schema script creates its types, then its tables, so that no foreign key points to
//! a table created later, then their indexes. Views, routines, triggers, sequences,
//! comments, owners and grants are not part of it.

mod order;
mod table;
mod types;

use std::collections::HashMap;

use df_driver_api::{Session, TableDefinition};

use crate::CoreError;

/// The script of one table, created in `target_schema`: the table's own schema, or
/// another one to copy it there. References to itself follow it; its types and the
/// tables it points to stay where they are.
pub async fn table_ddl(
    session: &mut dyn Session,
    schema: &str,
    table: &str,
    target_schema: &str,
) -> Result<String, CoreError> {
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
pub async fn schema_ddl(session: &mut dyn Session, schema: &str) -> Result<String, CoreError> {
    let types = session.type_definitions(schema).await?;
    let listed = session.list_schema(schema).await?.tables;
    let mut definitions: HashMap<String, TableDefinition> = HashMap::new();
    let mut left_out = Vec::new();
    for entry in &listed {
        match session.table_definition(schema, &entry.name).await? {
            Some(definition) if definition.ordinary => {
                definitions.insert(entry.name.clone(), definition);
            }
            _ => left_out.push(entry.name.as_str()),
        }
    }
    // In the listing's order, so the same schema always gives the same script.
    let tables: Vec<table::Named> = listed
        .iter()
        .filter_map(|entry| {
            Some(table::Named {
                schema,
                name: &entry.name,
                definition: definitions.remove(&entry.name)?,
            })
        })
        .collect();

    let mut statements = vec![df_sql::ddl::create_schema(schema)];
    statements.extend(types::statements(schema, &types));
    statements.extend(table::statements(&tables, schema));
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

fn script(statements: &[String]) -> String {
    statements
        .iter()
        .map(|statement| format!("{statement};\n"))
        .collect()
}
