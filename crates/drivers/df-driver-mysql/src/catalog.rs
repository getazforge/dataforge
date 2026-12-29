//! What the server's `information_schema` says it holds, and how its rows are read.
//! Listing a database reads names only; columns, keys and indexes load when a table is
//! described.

use df_driver_api::{
    DriverError, ErrorKind, ExecOutcome, Param, RoutineEntry, RoutineKind, Row, SchemaDefaults,
    SchemaObjects, TableEntry,
};

use crate::MySqlSession;

/// The databases, MySQL's schemas, without the server's own.
const SCHEMAS: &str = "select schema_name from information_schema.schemata \
     where schema_name not in ('information_schema', 'mysql', 'performance_schema', 'sys') \
     order by schema_name";

const DEFAULTS: &str = "select default_character_set_name, default_collation_name \
     from information_schema.schemata where schema_name = ?";

/// Base tables, MariaDB's system-versioned ones and views. `create_options` says `partitioned` for a partitioned table.
const RELATIONS: &str = "select table_name, table_type = 'VIEW', \
       create_options like '%partitioned%' \
     from information_schema.tables \
     where table_schema = ? and table_type in ('BASE TABLE', 'SYSTEM VERSIONED', 'VIEW') \
     order by table_name";

/// Routine names compare without case; the binary collation sorts them as the other
/// drivers do.
const ROUTINES: &str = "select routine_name, routine_type from information_schema.routines \
     where routine_schema = ? and routine_type in ('FUNCTION', 'PROCEDURE') \
     order by routine_name collate utf8mb3_bin";

pub(crate) async fn list_schemas(session: &mut MySqlSession) -> Result<Vec<String>, DriverError> {
    let rows = query(session, SCHEMAS, &[]).await?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

pub(crate) async fn schema_defaults(
    session: &mut MySqlSession,
    schema: &str,
) -> Result<Option<SchemaDefaults>, DriverError> {
    let params = [Some(Param::Text(schema.to_owned()))];
    let row = query(session, DEFAULTS, &params).await?.pop();
    Ok(row.map(|row| SchemaDefaults {
        character_set: text(&row, 0),
        collation: text(&row, 1),
    }))
}

/// A database that does not exist holds nothing, as with PostgreSQL.
pub(crate) async fn list_schema(
    session: &mut MySqlSession,
    schema: &str,
) -> Result<SchemaObjects, DriverError> {
    let params = [Some(Param::Text(schema.to_owned()))];
    let mut objects = SchemaObjects::default();
    for row in query(session, RELATIONS, &params).await? {
        let name = text(&row, 0);
        if flag(&row, 1) {
            objects.views.push(name);
        } else {
            // `partitions` stays empty: a MySQL partition cannot be opened as a table
            // by its name.
            objects.tables.push(TableEntry {
                name,
                partitioned: flag(&row, 2),
                ..TableEntry::default()
            });
        }
    }
    for row in query(session, ROUTINES, &params).await? {
        objects.routines.push(routine(&row)?);
    }
    Ok(objects)
}

/// MySQL has no overloads, so the name is enough to tell a routine.
fn routine(row: &Row) -> Result<RoutineEntry, DriverError> {
    let kind = match text(row, 1).as_str() {
        "FUNCTION" => RoutineKind::Function,
        "PROCEDURE" => RoutineKind::Procedure,
        other => {
            return Err(DriverError::new(
                ErrorKind::Server,
                format!("unknown routine type `{other}`"),
            ));
        }
    };
    Ok(RoutineEntry {
        name: text(row, 0),
        kind,
        arguments: String::new(),
    })
}

pub(crate) async fn query(
    session: &mut MySqlSession,
    sql: &str,
    params: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    match session.run_statement(sql, params, usize::MAX).await? {
        ExecOutcome::Rows(set) => Ok(set.rows),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}

/// The cell at `index`; none of the columns the catalog queries read is nullable.
pub(crate) fn text(row: &Row, index: usize) -> String {
    row.get(index).cloned().flatten().unwrap_or_default()
}

/// A comparison, which MySQL answers with 1 or 0.
pub(crate) fn flag(row: &Row, index: usize) -> bool {
    text(row, index) == "1"
}
