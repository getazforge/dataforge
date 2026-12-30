//! What is worth knowing of an object at a glance: its definition, and about how many rows
//! it has.

use df_driver_api::{Engine, ErrorKind, RoutineEntry, Session};
use df_sql::ddl;

use crate::grid::quoting::qualified;
use crate::plan::plan_tree;
use crate::{CoreError, ObjectKind, QueryTab, table_ddl, view_ddl};

/// The script that creates the object. Where the engine's cannot be written yet, a
/// relation's columns, one per line, and a routine's signature.
pub async fn definition(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    kind: &ObjectKind,
    name: &str,
    routine: Option<&RoutineEntry>,
) -> Result<String, CoreError> {
    let script = match kind {
        ObjectKind::Schema => return Ok(ddl::create_schema(schema)),
        ObjectKind::Routine => {
            let arguments = routine.map_or("", |routine| &routine.arguments);
            let signature = ddl::routine_signature(schema, name, arguments);
            return match session.routine_source(&signature).await {
                Ok(source) => Ok(ddl::lowercase_keywords(&source)),
                Err(error) if error.kind == ErrorKind::Unsupported => Ok(signature),
                Err(error) => Err(error.into()),
            };
        }
        ObjectKind::Table | ObjectKind::Partition { .. } => {
            table_ddl(engine, session, schema, name, schema).await
        }
        ObjectKind::View | ObjectKind::MaterializedView => {
            view_ddl(engine, session, schema, name).await
        }
    };
    match script {
        Err(error) if has_no_script(&error) => columns(session, schema, name).await,
        script => script,
    }
}

/// Whether DataForge cannot write the script, as opposed to the server failing.
fn has_no_script(error: &CoreError) -> bool {
    match error {
        CoreError::UnsupportedDdl(_) | CoreError::NoDdl(_) | CoreError::NotAPlainTable(_) => true,
        CoreError::Driver(error) => error.kind == ErrorKind::Unsupported,
        _ => false,
    }
}

async fn columns(session: &mut dyn Session, schema: &str, name: &str) -> Result<String, CoreError> {
    let details = session.describe_table(schema, name).await?;
    let lines = details.columns.iter().map(|column| {
        let not_null = if column.nullable { "" } else { " not null" };
        format!("{} {}{not_null}\n", column.name, column.type_name)
    });
    Ok(lines.collect())
}

/// How many rows the server's planner expects a read of the whole table to return; no row
/// is read.
pub async fn estimated_rows(
    engine: Engine,
    tab: &mut QueryTab,
    schema: &str,
    table: &str,
) -> Result<Option<f64>, CoreError> {
    let read = format!("select * from {}", qualified(engine, schema, table));
    let mut node = plan_tree(engine, tab, &read).await?;
    // The statement itself, which has no figures of its own on every engine.
    while node.estimated_rows.is_none() && node.children.len() == 1 {
        node = node.children.remove(0);
    }
    Ok(node.estimated_rows)
}

#[cfg(test)]
mod tests {
    use df_driver_api::{ColumnInfo, TableDefinition, TableDetails, ViewDefinition};

    use super::*;
    use crate::test_session::Scripted;

    fn column(name: &str, nullable: bool) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: "int".into(),
            nullable,
            enum_labels: Vec::new(),
        }
    }

    fn session() -> Scripted {
        let table = TableDefinition {
            ordinary: true,
            ..TableDefinition::default()
        };
        Scripted {
            tables: vec![("t".into(), table), ("odd".into(), Default::default())],
            views: vec![ViewDefinition {
                schema: "s".into(),
                name: "v".into(),
                materialized: false,
                source: "select id from t".into(),
                comment: None,
                options: Vec::new(),
                reads: Vec::new(),
            }],
            refused: vec!["unread".into()],
            details: Some(TableDetails {
                columns: vec![column("id", false), column("note", true)],
                ..TableDetails::default()
            }),
            ..Scripted::default()
        }
    }

    #[tokio::test]
    async fn an_object_without_a_script_shows_its_columns_or_its_signature() {
        let columns = "id int not null\nnote int\n";
        let entry = RoutineEntry {
            name: "f".into(),
            kind: df_driver_api::RoutineKind::Function,
            arguments: "a integer".into(),
        };
        for (engine, kind, name, expected) in [
            (Engine::SqlServer, ObjectKind::Table, "t", columns),
            (Engine::Postgres, ObjectKind::Table, "odd", columns),
            (Engine::Sqlite, ObjectKind::View, "unread", columns),
            (Engine::Postgres, ObjectKind::Routine, "f", "s.f(a integer)"),
        ] {
            let mut session = session();
            let found = definition(engine, &mut session, "s", &kind, name, Some(&entry)).await;
            assert_eq!(found.unwrap(), expected, "{engine} {name}");
        }
    }

    #[tokio::test]
    async fn a_sqlite_view_shows_its_script() {
        let (engine, kind) = (Engine::Sqlite, ObjectKind::View);
        let found = definition(engine, &mut session(), "s", &kind, "v", None).await;
        let script = "create view \"s\".\"v\" as\nselect id from t;\n";
        assert_eq!(found.unwrap(), script);
    }

    #[tokio::test]
    async fn a_table_shows_its_script_and_one_that_is_gone_says_so() {
        let mut session = session();
        let mut read = async |name| {
            let (engine, kind) = (Engine::Postgres, ObjectKind::Table);
            definition(engine, &mut session, "s", &kind, name, None).await
        };
        assert!(read("t").await.unwrap().starts_with("create table s.t"));
        assert!(matches!(
            read("gone").await,
            Err(CoreError::TableNotFound(_))
        ));
    }
}
