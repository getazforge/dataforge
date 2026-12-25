//! Actions on an existing object from the database tree.

use df_driver_api::Engine;
use df_sql::{Dialect, ddl};

use super::ConfirmAnswer;
use super::dialect;
use crate::CoreError;
use crate::query::{ParamValues, QueryTab, StatementResult};

/// An object an action is on, named as the catalog stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbObject {
    Schema { name: String },
    Table { schema: String, name: String },
    View { schema: String, name: String },
    MaterializedView { schema: String, name: String },
}

/// What the user asked to do with an object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectAction {
    Drop {
        object: DbObject,
        if_exists: bool,
        cascade: bool,
    },
    Truncate {
        schema: String,
        table: String,
        restart_identity: bool,
    },
    /// The object stays where it is: `new_name` is a bare name.
    Rename { object: DbObject, new_name: String },
}

/// The confirmation of an action: the statement the user is asked about.
#[derive(Debug)]
pub struct Confirmation {
    statement: String,
}

impl ObjectAction {
    /// The statement in `engine`'s syntax. An engine without DDL, or an object or option
    /// its syntax lacks, is refused, so nothing is sent.
    pub fn preview(&self, engine: Engine) -> Result<Confirmation, CoreError> {
        let statement = match dialect::of(engine)? {
            Dialect::Postgres => Ok(self.postgres_statement()),
            Dialect::Sqlite => self.sqlite_statement(),
            Dialect::MySql => self.mysql_statement(),
            Dialect::SqlServer => self.sqlserver_statement(),
        }
        .map_err(|option| CoreError::UnsupportedOption { engine, option })?;
        Ok(Confirmation { statement })
    }

    fn postgres_statement(&self) -> String {
        match self {
            Self::Drop {
                object,
                if_exists,
                cascade,
            } => {
                let (if_exists, cascade) = (*if_exists, *cascade);
                match object {
                    DbObject::Schema { name } => ddl::drop_schema(name, if_exists, cascade),
                    DbObject::Table { schema, name } => {
                        ddl::drop_table(schema, name, if_exists, cascade)
                    }
                    DbObject::View { schema, name } => {
                        ddl::drop_view(schema, name, if_exists, cascade)
                    }
                    DbObject::MaterializedView { schema, name } => {
                        ddl::drop_materialized_view(schema, name, if_exists, cascade)
                    }
                }
            }
            Self::Truncate {
                schema,
                table,
                restart_identity,
            } => ddl::truncate_table(schema, table, *restart_identity),
            Self::Rename { object, new_name } => match object {
                DbObject::Schema { name } => ddl::rename_schema(name, new_name),
                DbObject::Table { schema, name } => ddl::rename_table(schema, name, new_name),
                DbObject::View { schema, name } => ddl::rename_view(schema, name, new_name),
                DbObject::MaterializedView { schema, name } => {
                    ddl::rename_materialized_view(schema, name, new_name)
                }
            },
        }
    }

    /// `Err` is what MySQL lacks.
    fn mysql_statement(&self) -> Result<String, &'static str> {
        Ok(match self {
            Self::Drop {
                object,
                if_exists,
                cascade,
            } => match object {
                DbObject::MaterializedView { .. } => return Err("drop materialized view"),
                // MySQL takes the word and ignores it.
                _ if *cascade => return Err("cascade"),
                DbObject::Schema { name } => ddl::mysql::drop_database(name, *if_exists),
                DbObject::Table { schema, name } => {
                    ddl::mysql::drop_table(schema, name, *if_exists)
                }
                DbObject::View { schema, name } => ddl::mysql::drop_view(schema, name, *if_exists),
            },
            // `truncate` always restarts `auto_increment`, so keeping it cannot be done.
            Self::Truncate {
                restart_identity: false,
                ..
            } => return Err("keep identity"),
            Self::Truncate { schema, table, .. } => ddl::mysql::truncate_table(schema, table),
            Self::Rename { object, new_name } => match object {
                DbObject::Schema { .. } => return Err("rename database"),
                DbObject::MaterializedView { .. } => return Err("rename materialized view"),
                DbObject::Table { schema, name } | DbObject::View { schema, name } => {
                    ddl::mysql::rename_table(schema, name, new_name)
                }
            },
        })
    }

    /// `Err` is what SQL Server lacks.
    fn sqlserver_statement(&self) -> Result<String, &'static str> {
        Ok(match self {
            Self::Drop {
                object,
                if_exists,
                cascade,
            } => match object {
                DbObject::MaterializedView { .. } => return Err("drop materialized view"),
                _ if *cascade => return Err("cascade"),
                DbObject::Schema { name } => ddl::mssql::drop_schema(name, *if_exists),
                DbObject::Table { schema, name } => {
                    ddl::mssql::drop_table(schema, name, *if_exists)
                }
                DbObject::View { schema, name } => ddl::mssql::drop_view(schema, name, *if_exists),
            },
            // `truncate` always reseeds the identity, so keeping it cannot be done.
            Self::Truncate {
                restart_identity: false,
                ..
            } => return Err("keep identity"),
            Self::Truncate { schema, table, .. } => ddl::mssql::truncate_table(schema, table),
            Self::Rename { object, new_name } => match object {
                DbObject::Schema { .. } => return Err("rename schema"),
                DbObject::MaterializedView { .. } => return Err("rename materialized view"),
                DbObject::Table { schema, name } | DbObject::View { schema, name } => {
                    ddl::mssql::rename_object(schema, name, new_name)
                }
            },
        })
    }

    /// `Err` is what SQLite lacks.
    fn sqlite_statement(&self) -> Result<String, &'static str> {
        Ok(match self {
            Self::Drop {
                object,
                if_exists,
                cascade,
            } => match object {
                DbObject::Schema { .. } => return Err("drop schema"),
                DbObject::MaterializedView { .. } => return Err("drop materialized view"),
                DbObject::Table { .. } | DbObject::View { .. } if *cascade => {
                    return Err("cascade");
                }
                DbObject::Table { schema, name } => {
                    ddl::sqlite::drop_table(schema, name, *if_exists)
                }
                DbObject::View { schema, name } => ddl::sqlite::drop_view(schema, name, *if_exists),
            },
            // Restarting it would take a second statement, on `sqlite_sequence`.
            Self::Truncate {
                restart_identity: true,
                ..
            } => return Err("restart identity"),
            Self::Truncate { schema, table, .. } => ddl::sqlite::truncate_table(schema, table),
            Self::Rename { object, new_name } => match object {
                DbObject::Schema { .. } => return Err("rename schema"),
                DbObject::View { .. } => return Err("rename view"),
                DbObject::MaterializedView { .. } => return Err("rename materialized view"),
                DbObject::Table { schema, name } => {
                    ddl::sqlite::rename_table(schema, name, new_name)
                }
            },
        })
    }
}

impl Confirmation {
    pub fn statement(&self) -> &str {
        &self.statement
    }

    /// Runs the statement shown, in `tab`, so its transaction mode and read-only option
    /// apply. `None` when the user cancelled: nothing was sent.
    pub async fn answer(
        self,
        answer: ConfirmAnswer,
        tab: &mut QueryTab,
    ) -> Option<StatementResult> {
        match answer {
            ConfirmAnswer::Run => Some(
                tab.run_statement(&self.statement, &ParamValues::new())
                    .await,
            ),
            ConfirmAnswer::Cancel => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> DbObject {
        DbObject::Table {
            schema: "main".to_owned(),
            name: name.to_owned(),
        }
    }

    fn view(name: &str) -> DbObject {
        DbObject::View {
            schema: "main".to_owned(),
            name: name.to_owned(),
        }
    }

    fn materialized_view(name: &str) -> DbObject {
        DbObject::MaterializedView {
            schema: "main".to_owned(),
            name: name.to_owned(),
        }
    }

    fn schema(name: &str) -> DbObject {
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

    fn truncate(table: &str, restart_identity: bool) -> ObjectAction {
        ObjectAction::Truncate {
            schema: "main".to_owned(),
            table: table.to_owned(),
            restart_identity,
        }
    }

    fn rename(object: DbObject, new_name: &str) -> ObjectAction {
        ObjectAction::Rename {
            object,
            new_name: new_name.to_owned(),
        }
    }

    /// Each action with what PostgreSQL, SQLite and SQL Server are asked to run, or why
    /// not.
    #[test]
    fn writes_each_action_in_the_engine_syntax() {
        let cases = [
            (
                drop(table("t"), false, false),
                "drop table main.t",
                Ok(r#"drop table "main"."t""#),
                Ok("drop table [main].[t]"),
            ),
            (
                drop(table("My \"T\""), true, false),
                r#"drop table if exists main."My ""T""""#,
                Ok(r#"drop table if exists "main"."My ""T""""#),
                Ok(r#"drop table if exists [main].[My "T"]"#),
            ),
            (
                drop(table("t"), false, true),
                "drop table main.t cascade",
                Err("`cascade` is not supported on SQLite"),
                Err("`cascade` is not supported on SQL Server"),
            ),
            (
                truncate("t", false),
                "truncate table main.t",
                Ok(r#"delete from "main"."t""#),
                Err("`keep identity` is not supported on SQL Server"),
            ),
            // Reserved by SQLite only.
            (
                truncate("index", false),
                "truncate table main.index",
                Ok(r#"delete from "main"."index""#),
                Err("`keep identity` is not supported on SQL Server"),
            ),
            (
                truncate("t", true),
                "truncate table main.t restart identity",
                Err("`restart identity` is not supported on SQLite"),
                Ok("truncate table [main].[t]"),
            ),
            (
                rename(table("t"), "u"),
                "alter table main.t rename to u",
                Ok(r#"alter table "main"."t" rename to "u""#),
                Ok("exec sp_rename N'[main].[t]', N'u', 'OBJECT'"),
            ),
            (
                rename(table("order"), "New Name"),
                r#"alter table main."order" rename to "New Name""#,
                Ok(r#"alter table "main"."order" rename to "New Name""#),
                Ok("exec sp_rename N'[main].[order]', N'New Name', 'OBJECT'"),
            ),
            (
                drop(view("My View"), true, false),
                r#"drop view if exists main."My View""#,
                Ok(r#"drop view if exists "main"."My View""#),
                Ok("drop view if exists [main].[My View]"),
            ),
            (
                drop(view("v"), false, true),
                "drop view main.v cascade",
                Err("`cascade` is not supported on SQLite"),
                Err("`cascade` is not supported on SQL Server"),
            ),
            (
                rename(view("v"), "w"),
                "alter view main.v rename to w",
                Err("`rename view` is not supported on SQLite"),
                Ok("exec sp_rename N'[main].[v]', N'w', 'OBJECT'"),
            ),
            (
                drop(materialized_view("m"), false, false),
                "drop materialized view main.m",
                Err("`drop materialized view` is not supported on SQLite"),
                Err("`drop materialized view` is not supported on SQL Server"),
            ),
            (
                rename(materialized_view("m"), "n"),
                "alter materialized view main.m rename to n",
                Err("`rename materialized view` is not supported on SQLite"),
                Err("`rename materialized view` is not supported on SQL Server"),
            ),
            (
                drop(schema("Sales"), true, false),
                r#"drop schema if exists "Sales""#,
                Err("`drop schema` is not supported on SQLite"),
                Ok("drop schema if exists [Sales]"),
            ),
            (
                drop(schema("Sales"), false, true),
                r#"drop schema "Sales" cascade"#,
                Err("`drop schema` is not supported on SQLite"),
                Err("`cascade` is not supported on SQL Server"),
            ),
            (
                rename(schema("s"), "New Name"),
                r#"alter schema s rename to "New Name""#,
                Err("`rename schema` is not supported on SQLite"),
                Err("`rename schema` is not supported on SQL Server"),
            ),
        ];
        let preview = |action: &ObjectAction, engine| {
            action
                .preview(engine)
                .map(|confirmation| confirmation.statement)
                .map_err(|error| error.to_string())
        };
        for (action, postgres, sqlite, sql_server) in cases {
            assert_eq!(preview(&action, Engine::Postgres), Ok(postgres.to_owned()));
            assert_eq!(
                preview(&action, Engine::Sqlite),
                sqlite.map(str::to_owned).map_err(str::to_owned)
            );
            assert_eq!(
                preview(&action, Engine::SqlServer),
                sql_server.map(str::to_owned).map_err(str::to_owned)
            );
        }
    }
}
