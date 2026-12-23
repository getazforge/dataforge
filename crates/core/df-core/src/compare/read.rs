//! Reading both schemas the same way.

use df_driver_api::{ColumnDefault, Engine, Session, TableDefinition};
use df_sql::requalify;

use super::{Comparison, diff};
use crate::generate::read_tables;
use crate::schema::Dialect;
use crate::{CoreError, TxState};

type Tables = Vec<(String, TableDefinition)>;

/// Compares the tables of two schemas. They are read in a read-only transaction with
/// an empty search path, so that the server qualifies every name outside `pg_catalog`
/// on both sides alike.
///
/// `tx_state` is the transaction of `session`. An open one is refused: the `rollback`
/// that ends the read would discard its work.
pub async fn compare_schemas(
    engine: Engine,
    session: &mut dyn Session,
    tx_state: TxState,
    origin: &str,
    target: &str,
) -> Result<Comparison, CoreError> {
    Dialect::postgres_only(engine)?;
    if tx_state.is_open() {
        return Err(CoreError::CompareInTransaction);
    }
    let schemas = session.list_schemas().await?;
    if let Some(missing) = [origin, target]
        .into_iter()
        .find(|name| !schemas.iter().any(|schema| schema == name))
    {
        return Err(CoreError::SchemaNotFound(missing.to_owned()));
    }
    session.execute("begin read only", 0).await?;
    let read = read_both(session, origin, target).await;
    let ended = session.execute("rollback", 0).await;
    let ((mut origin_tables, origin_skipped), (target_tables, target_skipped)) = read?;
    ended?;

    for (_, definition) in &mut origin_tables {
        move_to(definition, origin, target);
    }
    // A table that is skipped on one side is neither missing nor extra on the other.
    let mut skipped = [origin_skipped, target_skipped].concat();
    skipped.sort();
    skipped.dedup();
    let compared = |tables: Tables| -> Tables {
        tables
            .into_iter()
            .filter(|(name, _)| !skipped.contains(name))
            .collect()
    };
    Ok(Comparison {
        target: target.to_owned(),
        differences: diff::differences(&compared(origin_tables), &compared(target_tables)),
        skipped,
    })
}

async fn read_both(
    session: &mut dyn Session,
    origin: &str,
    target: &str,
) -> Result<((Tables, Vec<String>), (Tables, Vec<String>)), CoreError> {
    session
        .execute("set local search_path to pg_catalog", 0)
        .await?;
    let origin = read_tables(session, origin).await?;
    let target = read_tables(session, target).await?;
    Ok((origin, target))
}

/// Rewrites a definition read from schema `from` as it would read in schema `to`.
pub(super) fn move_to(definition: &mut TableDefinition, from: &str, to: &str) {
    let rewrite = |sql: &mut String| *sql = requalify(sql, from, to);
    for column in &mut definition.columns {
        rewrite(&mut column.type_name);
        if let Some(collation) = &mut column.collation {
            rewrite(collation);
        }
        match &mut column.default {
            ColumnDefault::Expression(expression) | ColumnDefault::Generated { expression, .. } => {
                rewrite(expression)
            }
            ColumnDefault::None | ColumnDefault::Identity { .. } => {}
        }
    }
    for constraint in &mut definition.constraints {
        rewrite(&mut constraint.definition);
        if let Some((schema, _)) = &mut constraint.references
            && schema == from
        {
            to.clone_into(schema);
        }
    }
    for index in &mut definition.indexes {
        to.clone_into(&mut index.schema);
        rewrite(&mut index.elements);
    }
}
