//! Reading both schemas the same way.

use std::collections::BTreeSet;

use df_driver_api::{ColumnDefault, Engine, Session, TableDefinition};
use df_sql::requalify;

use super::{Comparison, diff};
use crate::generate::read_tables;
use crate::schema::postgres_only;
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
    begin_read(engine, session, tx_state, &[origin, target]).await?;
    let read = read_both(session, origin, target).await;
    let ended = end_read(session).await;
    let ((origin_tables, origin_skipped), (target_tables, target_skipped)) = read?;
    ended?;

    Ok(Comparison::of(
        (origin, origin_tables),
        (target, target_tables),
        [origin_skipped, target_skipped].concat(),
    ))
}

impl Comparison {
    /// Compares the tables read from two schemas. One that is `skipped` on one side is
    /// neither missing nor extra on the other.
    pub fn of(
        (origin, mut origin_tables): (&str, Tables),
        (target, mut target_tables): (&str, Tables),
        mut skipped: Vec<String>,
    ) -> Self {
        skipped.sort();
        skipped.dedup();
        origin_tables.retain(|(name, _)| !skipped.contains(name));
        target_tables.retain(|(name, _)| !skipped.contains(name));
        let mut moved = origin_tables.clone();
        for (_, definition) in &mut moved {
            move_to(definition, origin, target);
        }
        Self {
            origin: origin.to_owned(),
            target: target.to_owned(),
            differences: diff::differences(&moved, &target_tables),
            tables: diff::paired(origin_tables, target_tables),
            left_out: BTreeSet::new(),
            skipped,
            not_compared: Vec::new(),
        }
    }
}

/// Opens the read-only transaction `schemas` are read in, with an empty search path.
/// The caller ends it with [`end_read`], whatever the read gave.
pub(super) async fn begin_read(
    engine: Engine,
    session: &mut dyn Session,
    tx_state: TxState,
    schemas: &[&str],
) -> Result<(), CoreError> {
    postgres_only(engine)?;
    if tx_state.is_open() {
        return Err(CoreError::CompareInTransaction);
    }
    let existing = session.list_schemas().await?;
    if let Some(missing) = schemas
        .iter()
        .find(|name| !existing.iter().any(|schema| schema == *name))
    {
        return Err(CoreError::SchemaNotFound((*missing).to_owned()));
    }
    session.execute("begin read only", 0).await?;
    if let Err(error) = session
        .execute("set local search_path to pg_catalog", 0)
        .await
    {
        end_read(session).await?;
        return Err(error.into());
    }
    Ok(())
}

pub(super) async fn end_read(session: &mut dyn Session) -> Result<(), CoreError> {
    session.execute("rollback", 0).await?;
    Ok(())
}

async fn read_both(
    session: &mut dyn Session,
    origin: &str,
    target: &str,
) -> Result<((Tables, Vec<String>), (Tables, Vec<String>)), CoreError> {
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
