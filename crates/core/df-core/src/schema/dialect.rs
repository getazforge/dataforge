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
        Engine::SqlServer => Ok(Dialect::SqlServer),
        Engine::MariaDb | Engine::MongoDb | Engine::Redis => Err(CoreError::UnsupportedDdl(engine)),
    }
}

/// For what only PostgreSQL can do: reading its catalog, and the view, index and
/// routine scripts, which no other engine takes as they are written.
pub(crate) fn postgres_only(engine: Engine) -> Result<(), CoreError> {
    match of(engine)? {
        Dialect::Postgres => Ok(()),
        Dialect::Sqlite | Dialect::MySql | Dialect::SqlServer => {
            Err(CoreError::UnsupportedDdl(engine))
        }
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{IndexDefinition, ViewDefinition};

    use super::*;
    use crate::test_session::Scripted;
    use crate::{
        DbObject, ObjectAction, ScriptConfirmation, TableChange, TableDesign, TxState, ViewChange,
        compare_schemas, schema_ddl, table_ddl, view_ddl,
    };

    #[test]
    fn refuses_every_change_on_an_engine_without_ddl_and_names_it() {
        let cases = [
            (Engine::MariaDb, "MariaDB"),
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
    fn sql_server_creates_tables_and_refuses_to_change_them() {
        let engine = Engine::SqlServer;
        assert!(ScriptConfirmation::create_table(engine, &TableDesign::default()).is_ok());
        let add = TableChange::AddCheck {
            expression: "n > 0".to_owned(),
        };
        let refusals = [
            ScriptConfirmation::modify_table(engine, "s", "t", &[add]).err(),
            ScriptConfirmation::modify_table(engine, "s", "t", &[]).err(),
            drop(table("t"), false, false).preview(engine).err(),
            truncate("t", true).preview(engine).err(),
            rename(table("t"), "u").preview(engine).err(),
        ];
        for refusal in refusals {
            assert_eq!(
                refusal.expect("refused").to_string(),
                "DataForge cannot change the structure of SQL Server databases yet"
            );
        }
    }

    fn mysql(action: &ObjectAction) -> Result<String, String> {
        action
            .preview(Engine::MySql)
            .map(|confirmation| confirmation.statement().to_owned())
            .map_err(|error| error.to_string())
    }

    fn table(name: &str) -> DbObject {
        DbObject::Table {
            schema: "shop".to_owned(),
            name: name.to_owned(),
        }
    }

    fn view(name: &str) -> DbObject {
        DbObject::View {
            schema: "shop".to_owned(),
            name: name.to_owned(),
        }
    }

    fn materialized_view() -> DbObject {
        DbObject::MaterializedView {
            schema: "shop".to_owned(),
            name: "m".to_owned(),
        }
    }

    fn database(name: &str) -> DbObject {
        DbObject::Schema {
            name: name.to_owned(),
        }
    }

    fn drop(object: DbObject, if_exists: bool, cascade: bool) -> ObjectAction {
        ObjectAction::Drop {
            object,
            if_exists,
            cascade,
        }
    }

    fn rename(object: DbObject, new_name: &str) -> ObjectAction {
        ObjectAction::Rename {
            object,
            new_name: new_name.to_owned(),
        }
    }

    fn truncate(table: &str, restart_identity: bool) -> ObjectAction {
        ObjectAction::Truncate {
            schema: "shop".to_owned(),
            table: table.to_owned(),
            restart_identity,
        }
    }

    #[test]
    fn mysql_writes_each_action_with_every_name_in_backticks() {
        let cases = [
            (
                drop(table("order"), false, false),
                "drop table `shop`.`order`",
            ),
            (
                drop(table("a`; b"), true, false),
                "drop table if exists `shop`.`a``; b`",
            ),
            (drop(view("v"), false, false), "drop view `shop`.`v`"),
            (
                drop(view("v"), true, false),
                "drop view if exists `shop`.`v`",
            ),
            (
                drop(database("My Db"), false, false),
                "drop database `My Db`",
            ),
            (
                drop(database("d"), true, false),
                "drop database if exists `d`",
            ),
            (
                rename(table("t"), "New `Name"),
                "rename table `shop`.`t` to `shop`.`New ``Name`",
            ),
            (
                rename(view("v"), "w"),
                "rename table `shop`.`v` to `shop`.`w`",
            ),
            (truncate("t", true), "truncate table `shop`.`t`"),
        ];
        for (action, statement) in cases {
            assert_eq!(mysql(&action), Ok(statement.to_owned()));
        }
    }

    #[test]
    fn mysql_refuses_what_its_syntax_lacks_and_names_it() {
        let cases = [
            (drop(table("t"), false, true), "cascade"),
            (drop(view("v"), false, true), "cascade"),
            (drop(database("d"), true, true), "cascade"),
            (
                drop(materialized_view(), false, false),
                "drop materialized view",
            ),
            (rename(materialized_view(), "n"), "rename materialized view"),
            (rename(database("d"), "e"), "rename database"),
            (truncate("t", false), "keep identity"),
        ];
        for (action, option) in cases {
            assert_eq!(
                mysql(&action),
                Err(format!("`{option}` is not supported on MySQL"))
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
                compare_schemas(engine, &mut session, TxState::Idle, "a", "b")
                    .await
                    .err(),
            ];
            let message = format!("DataForge cannot change the structure of {name} databases yet");
            // MySQL's tables, views and databases have scripts of their own.
            let scripts = match engine {
                Engine::MySql => Vec::new(),
                _ => vec![
                    schema_ddl(engine, &mut session, "a").await.err(),
                    table_ddl(engine, &mut session, "a", "t", "b").await.err(),
                    view_ddl(engine, &mut session, "a", "v").await.err(),
                ],
            };
            for refusal in refusals.into_iter().chain(scripts) {
                assert_eq!(refusal.expect("refused").to_string(), message);
            }
            assert!(session.sent.is_empty(), "{name}: {:?}", session.sent);
        }
    }
}
