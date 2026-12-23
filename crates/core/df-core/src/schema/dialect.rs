//! Which engines DataForge can change the structure of.

use df_driver_api::Engine;
use df_sql::Dialect;

use crate::CoreError;

/// The syntax a change on `engine` is written in. An engine without its own DDL is
/// refused: PostgreSQL's is never sent to it.
pub(super) fn of(engine: Engine) -> Result<Dialect, CoreError> {
    match engine {
        Engine::Postgres => Ok(Dialect::Postgres),
        Engine::Sqlite => Ok(Dialect::Sqlite),
        Engine::MySql => Ok(Dialect::MySql),
        Engine::MariaDb | Engine::SqlServer | Engine::MongoDb | Engine::Redis => {
            Err(CoreError::UnsupportedDdl(engine))
        }
    }
}

/// For what only PostgreSQL can do: reading its catalog, and the view, index and
/// routine scripts, which no other engine takes as they are written.
pub(crate) fn postgres_only(engine: Engine) -> Result<(), CoreError> {
    match of(engine)? {
        Dialect::Postgres => Ok(()),
        Dialect::Sqlite | Dialect::MySql => Err(CoreError::UnsupportedDdl(engine)),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{IndexDefinition, ViewDefinition};

    use super::*;
    use crate::test_session::Scripted;
    use crate::{
        DbObject, ObjectAction, ScriptConfirmation, TableDesign, TxState, ViewChange,
        compare_schemas, schema_ddl, table_ddl, view_ddl,
    };

    #[test]
    fn refuses_every_change_on_an_engine_without_ddl_and_names_it() {
        let cases = [
            (Engine::MariaDb, "MariaDB"),
            (Engine::SqlServer, "SQL Server"),
            (Engine::MongoDb, "MongoDB"),
            (Engine::Redis, "Redis"),
        ];
        let rename = ObjectAction::Rename {
            object: DbObject::Schema {
                name: "s".to_owned(),
            },
            new_name: "u".to_owned(),
        };
        for (engine, name) in cases {
            let refusals = [
                ScriptConfirmation::create_table(engine, &TableDesign::default()).err(),
                ScriptConfirmation::modify_table(engine, "s", "t", &[]).err(),
                rename.preview(engine).err(),
            ];
            let message = format!("DataForge cannot change the structure of {name} databases yet");
            for refusal in refusals {
                assert_eq!(refusal.expect("refused").to_string(), message);
            }
        }
    }

    #[test]
    fn mysql_creates_and_modifies_tables_and_nothing_else() {
        assert!(ScriptConfirmation::create_table(Engine::MySql, &TableDesign::default()).is_ok());
        assert!(ScriptConfirmation::modify_table(Engine::MySql, "s", "t", &[]).is_ok());

        let table = || DbObject::Table {
            schema: "s".to_owned(),
            name: "t".to_owned(),
        };
        let actions = [
            ObjectAction::Drop {
                object: table(),
                if_exists: false,
                cascade: false,
            },
            ObjectAction::Rename {
                object: table(),
                new_name: "u".to_owned(),
            },
            ObjectAction::Truncate {
                schema: "s".to_owned(),
                table: "t".to_owned(),
                restart_identity: false,
            },
        ];
        for action in actions {
            let refusal = action.preview(Engine::MySql).err().expect("refused");
            assert_eq!(
                refusal.to_string(),
                "DataForge cannot change the structure of MySQL databases yet"
            );
        }
    }

    #[tokio::test]
    async fn refuses_what_only_postgres_can_do_before_anything_is_sent() {
        let cases = [
            (Engine::Sqlite, "SQLite"),
            (Engine::MySql, "MySQL"),
            (Engine::MariaDb, "MariaDB"),
            (Engine::SqlServer, "SQL Server"),
            (Engine::MongoDb, "MongoDB"),
            (Engine::Redis, "Redis"),
        ];
        let view = ViewDefinition {
            schema: "s".to_owned(),
            name: "v".to_owned(),
            materialized: false,
            source: "select 1".to_owned(),
            comment: None,
            options: Vec::new(),
            reads: Vec::new(),
        };
        let index = IndexDefinition {
            schema: "s".to_owned(),
            name: "i".to_owned(),
            table: "t".to_owned(),
            unique: false,
            method: "btree".to_owned(),
            elements: "(a)".to_owned(),
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        };
        for (engine, name) in cases {
            let mut session = Scripted::default();
            let change = ViewChange::default();
            let refusals = [
                ScriptConfirmation::modify_view(engine, &view, &change).err(),
                ScriptConfirmation::modify_index(engine, &index, true).err(),
                ScriptConfirmation::edit_routine(engine, "select 1").err(),
                table_ddl(engine, &mut session, "a", "t", "b").await.err(),
                schema_ddl(engine, &mut session, "a").await.err(),
                view_ddl(engine, &mut session, "a", "v").await.err(),
                compare_schemas(engine, &mut session, TxState::Idle, "a", "b")
                    .await
                    .err(),
            ];
            let message = format!("DataForge cannot change the structure of {name} databases yet");
            for refusal in refusals {
                assert_eq!(refusal.expect("refused").to_string(), message);
            }
            assert!(session.sent.is_empty(), "{name}: {:?}", session.sent);
        }
    }
}
