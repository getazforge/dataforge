//! The table definitions a script is made of.

use std::collections::BTreeMap;

use df_driver_api::{Session, TableDefinition, TableEntry};

use super::table::Named;
use crate::CoreError;

/// Definitions by schema and name.
pub(super) type Tables = BTreeMap<(String, String), TableDefinition>;

/// Whether a script can create what `definition` describes: not a foreign table or a view.
pub(super) fn scriptable(definition: &TableDefinition) -> bool {
    definition.ordinary || definition.partition_key.is_some()
}

/// `table` and its partitions at every level, and those that cannot be scripted.
pub(super) async fn read_tree(
    session: &mut dyn Session,
    schema: &str,
    table: &str,
    definition: TableDefinition,
) -> Result<(Tables, Vec<(String, String)>), CoreError> {
    let mut pending = definition.partitions.clone();
    let mut tables = Tables::from([((schema.to_owned(), table.to_owned()), definition)]);
    let mut left_out = Vec::new();
    while let Some((schema, name)) = pending.pop() {
        match session.table_definition(&schema, &name).await? {
            Some(definition) if scriptable(&definition) => {
                pending.extend(definition.partitions.iter().cloned());
                tables.insert((schema, name), definition);
            }
            _ => left_out.push((schema, name)),
        }
    }
    left_out.sort();
    Ok((tables, left_out))
}

/// The tables and partitions of a listed schema, and the names of those that cannot be
/// scripted.
pub(super) async fn read_schema(
    session: &mut dyn Session,
    schema: &str,
    entries: &[TableEntry],
) -> Result<(Tables, Vec<String>), CoreError> {
    let mut tables = Tables::new();
    let mut left_out = Vec::new();
    for entry in entries {
        for name in std::iter::once(&entry.name).chain(&entry.partitions) {
            let key = (schema.to_owned(), name.clone());
            // A sub-partitioned partition is listed under its parent and by itself.
            if tables.contains_key(&key) || left_out.contains(name) {
                continue;
            }
            match session.table_definition(schema, name).await? {
                Some(definition) if scriptable(&definition) => {
                    tables.insert(key, definition);
                }
                // Partitions of a table of another schema are listed under its name.
                None if *name == entry.name && !entry.partitions.is_empty() => {}
                _ => left_out.push(name.clone()),
            }
        }
    }
    Ok((tables, left_out))
}

/// Each table that is not a partition of another one of `tables`, by name, directly
/// followed by its partitions in their order.
pub(super) fn in_tree_order(mut tables: Tables) -> Vec<((String, String), TableDefinition)> {
    let is_root = |definition: &TableDefinition| {
        definition.partition_of.as_ref().is_none_or(|parent| {
            !tables.contains_key(&(parent.schema.clone(), parent.table.clone()))
        })
    };
    let mut pending: Vec<(String, String)> = tables
        .iter()
        .filter(|(_, definition)| is_root(definition))
        .map(|(key, _)| key.clone())
        .rev()
        .collect();
    let mut ordered = Vec::with_capacity(tables.len());
    while let Some(key) = pending.pop() {
        if let Some(definition) = tables.remove(&key) {
            pending.extend(definition.partitions.iter().rev().cloned());
            ordered.push((key, definition));
        }
    }
    ordered
}

/// The tables of a script under `names`, which [`in_tree_order`] gave.
pub(super) fn named(
    names: &[(String, String)],
    definitions: Vec<TableDefinition>,
) -> Vec<Named<'_>> {
    names
        .iter()
        .zip(definitions)
        .map(|((schema, name), definition)| Named {
            schema,
            name,
            definition,
        })
        .collect()
}

/// The ordinary tables of `schema` in the listing's order, so the same schema always
/// gives the same result, and the names of the other tables of the listing.
pub(crate) async fn read_tables(
    session: &mut dyn Session,
    schema: &str,
) -> Result<(Vec<(String, TableDefinition)>, Vec<String>), CoreError> {
    let entries = session.list_schema(schema).await?.tables;
    read_ordinary(session, schema, &entries).await
}

/// [`read_tables`] of a schema that is already listed.
pub(super) async fn read_ordinary(
    session: &mut dyn Session,
    schema: &str,
    entries: &[TableEntry],
) -> Result<(Vec<(String, TableDefinition)>, Vec<String>), CoreError> {
    let mut tables = Vec::new();
    let mut left_out = Vec::new();
    for entry in entries {
        match session.table_definition(schema, &entry.name).await? {
            Some(definition) if definition.ordinary => {
                tables.push((entry.name.clone(), definition));
            }
            _ => left_out.push(entry.name.clone()),
        }
    }
    Ok((tables, left_out))
}
