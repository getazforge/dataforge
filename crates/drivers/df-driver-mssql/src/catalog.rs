//! What the catalog views of the connected database say its schemas hold. Listing a
//! schema reads names only.

use df_driver_api::{
    DriverError, ErrorKind, ExecOutcome, Param, RoutineEntry, RoutineKind, Row, SchemaObjects,
    Session, TableEntry,
};

use crate::MssqlSession;

/// The server's own schemas. Ids 16384 to 16399 are the fixed database roles' (`db_*`),
/// which a user's schema of a similar name does not get.
const SYSTEM: &str =
    "(name in ('sys', 'INFORMATION_SCHEMA', 'guest') or schema_id between 16384 and 16399)";

/// Type code (`sys.objects.type`, without its `char(2)` padding), name and whether a table is partitioned, sorted by byte as the
/// other drivers sort. A table is partitioned when its rows are on a partition scheme.
const OBJECTS: &str = "select rtrim(o.type), \
       o.name, \
       case when exists (select 1 from sys.indexes i \
         join sys.partition_schemes p on p.data_space_id = i.data_space_id \
         where i.object_id = o.object_id and i.index_id in (0, 1)) then 1 else 0 end \
     from sys.objects o \
     join sys.schemas s on s.schema_id = o.schema_id \
     where s.name = ? and o.is_ms_shipped = 0 \
       and o.type in ('U', 'V', 'P', 'PC', 'FN', 'IF', 'TF', 'FS', 'FT') \
     order by o.name collate Latin1_General_BIN2";

pub(crate) async fn list_schemas(session: &mut MssqlSession) -> Result<Vec<String>, DriverError> {
    schemas(session, "not").await
}

pub(crate) async fn list_system_schemas(
    session: &mut MssqlSession,
) -> Result<Vec<String>, DriverError> {
    schemas(session, "").await
}

async fn schemas(session: &mut MssqlSession, not: &str) -> Result<Vec<String>, DriverError> {
    let sql = format!(
        "select name from sys.schemas where {not} {SYSTEM} \
         order by name collate Latin1_General_BIN2"
    );
    let rows = query(session, &sql, &[]).await?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

/// A schema that does not exist holds nothing, as with PostgreSQL.
pub(crate) async fn list_schema(
    session: &mut MssqlSession,
    schema: &str,
) -> Result<SchemaObjects, DriverError> {
    let params = [Some(Param::Text(schema.to_owned()))];
    let mut objects = SchemaObjects::default();
    for row in query(session, OBJECTS, &params).await? {
        let name = text(&row, 1);
        match text(&row, 0).as_str() {
            // `partitions` stays empty: a partition is not a table of its own.
            "U" => objects.tables.push(TableEntry {
                name,
                partitioned: flag(&row, 2),
                ..TableEntry::default()
            }),
            "V" => objects.views.push(name),
            code => objects.routines.push(RoutineEntry {
                kind: routine_kind(code)?,
                name,
                arguments: String::new(),
            }),
        }
    }
    Ok(objects)
}

/// `PC`, `FS` and `FT` are the CLR ones.
fn routine_kind(code: &str) -> Result<RoutineKind, DriverError> {
    match code {
        "P" | "PC" => Ok(RoutineKind::Procedure),
        "FN" | "IF" | "TF" | "FS" | "FT" => Ok(RoutineKind::Function),
        other => Err(DriverError::new(
            ErrorKind::Server,
            format!("unknown object type `{other}`"),
        )),
    }
}

pub(crate) async fn query(
    session: &mut MssqlSession,
    sql: &str,
    params: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    match session.execute_with_params(sql, params, usize::MAX).await? {
        ExecOutcome::Rows(set) => Ok(set.rows),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}

/// The cell at `index`, for a column that is never null.
pub(crate) fn text(row: &Row, index: usize) -> String {
    cell(row, index).unwrap_or_default()
}

pub(crate) fn cell(row: &Row, index: usize) -> Option<String> {
    row.get(index).cloned().flatten()
}

/// A `bit` column or a `case` that gives 0 or 1.
pub(crate) fn flag(row: &Row, index: usize) -> bool {
    text(row, index) == "1"
}
