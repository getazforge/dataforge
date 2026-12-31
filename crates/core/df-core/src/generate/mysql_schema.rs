//! A MySQL or MariaDB database as the script that creates it on a server that does not
//! have it: the database with its default character set and collation, MariaDB's
//! sequences, so that column defaults can read them, its tables, so that no foreign key
//! points to a table created later, the foreign keys that close a cycle, then its views,
//! each after the ones of the database it reads.
//!
//! A partitioned table, a view the server cannot show whole and every view that reads
//! one of those are left out, each with a note. Routines, triggers, events, the current
//! values of sequences, grants and definers are not part of it, so a view that calls a
//! function needs it there first. What a table or a view leaves out of its own script is
//! left out here too. A foreign key to another database needs that table to be there.

use df_driver_api::{
    ConstraintDefinition, ErrorKind, SequenceDefinition, Session, TableDefinition, ViewDefinition,
};
use df_sql::ddl::Constraint;
use df_sql::ddl::mysql::{add_constraint, create_database, create_sequence};
use df_sql::quote::mysql_ident;

use super::order::dependency_order;
use super::sequences::options as sequence_options;
use super::{comment, mysql, mysql_view, read, script, view};
use crate::CoreError;

/// Views the driver can read, and those it refuses with its reason for each.
struct Views {
    found: Vec<ViewDefinition>,
    refused: Vec<(String, String)>,
}

pub(super) async fn script_of(
    session: &mut dyn Session,
    database: &str,
) -> Result<String, CoreError> {
    let defaults = session
        .schema_defaults(database)
        .await?
        .ok_or_else(|| CoreError::SchemaNotFound(database.to_owned()))?;
    let sequences = session.sequence_definitions(database).await?;
    let objects = session.list_schema(database).await?;
    let (tables, partitioned) = read::read_ordinary(session, database, &objects.tables).await?;
    let views = read_views(session, database, &objects.views).await?;

    let mut statements = vec![create_database(
        database,
        &defaults.character_set,
        &defaults.collation,
    )];
    statements.extend(sequences.iter().map(|found| sequence(database, found)));
    statements.extend(table_statements(database, &tables)?);

    let mut unscripted = partitioned.clone();
    unscripted.extend(views.refused.iter().map(|(name, _)| name.clone()));
    let definitions: Vec<&ViewDefinition> = views.found.iter().collect();
    let (order, unread) = view::in_read_order(database, &definitions, &unscripted);
    for index in order {
        statements.push(mysql_view::statement(definitions[index])?);
    }

    let name = |name: &str| format!("{}.{}", mysql_ident(database), mysql_ident(name));
    let note = |reason: &str, left_out: &str| {
        comment(&format!("not included, {reason}: {}", name(left_out)))
    };
    let tables_left_out = partitioned
        .iter()
        .map(|table| note("a partitioned table", table));
    let views_refused = views
        .refused
        .iter()
        .map(|(view, reason)| note(reason, view));
    let views_unread = unread.iter().map(|(view, read)| {
        note(
            &format!("reads {}, which is not included", name(read)),
            view,
        )
    });
    let notes: String = tables_left_out
        .chain(views_refused)
        .chain(views_unread)
        .collect();
    Ok(notes + &script(&statements))
}

pub(super) fn sequence(database: &str, found: &SequenceDefinition) -> String {
    create_sequence(
        database,
        &found.name,
        &sequence_options(found),
        found.comment.as_deref(),
    )
}

async fn read_views(
    session: &mut dyn Session,
    database: &str,
    names: &[String],
) -> Result<Views, CoreError> {
    let mut views = Views {
        found: Vec::with_capacity(names.len()),
        refused: Vec::new(),
    };
    for name in names {
        match session.describe_view(database, name).await {
            Ok(Some(view)) => views.found.push(view),
            Ok(None) => {
                return Err(CoreError::ObjectNotFound(format!("view {database}.{name}")));
            }
            Err(error) if error.kind == ErrorKind::Unsupported => {
                views.refused.push((name.clone(), error.message));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(views)
}

/// Each table after those of the database its foreign keys point to. In a cycle one
/// table has to go first: its keys to the tables not created yet are added at the end.
fn table_statements(
    database: &str,
    tables: &[(String, TableDefinition)],
) -> Result<Vec<String>, CoreError> {
    let referenced = |constraint: &ConstraintDefinition| {
        let (schema, table) = constraint.references.as_ref()?;
        tables
            .iter()
            .position(|(name, _)| schema == database && name == table)
    };
    let dependencies: Vec<Vec<usize>> = tables
        .iter()
        .map(|(_, definition)| {
            definition
                .constraints
                .iter()
                .filter_map(referenced)
                .collect()
        })
        .collect();

    let mut created = vec![false; tables.len()];
    let (mut statements, mut later_keys) = (Vec::new(), Vec::new());
    for index in dependency_order(&dependencies) {
        let (name, definition) = &tables[index];
        created[index] = true;
        let (inline, later): (Vec<_>, Vec<_>) = definition
            .constraints
            .iter()
            .cloned()
            .partition(|c| referenced(c).is_none_or(|table| created[table]));
        let definition = TableDefinition {
            constraints: inline,
            ..definition.clone()
        };
        statements.push(mysql::statement(database, name, &definition, database)?);
        later_keys.extend(later.into_iter().map(|key| {
            let key = Constraint {
                name: key.name,
                definition: key.definition,
            };
            add_constraint(database, name, &key)
        }));
    }
    statements.extend(later_keys);
    Ok(statements)
}
