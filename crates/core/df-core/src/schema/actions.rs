//! Actions on an existing table from the database tree.

use df_driver_api::Engine;
use df_sql::{Dialect, ddl};

use super::ConfirmAnswer;
use super::dialect;
use crate::CoreError;
use crate::query::{ParamValues, QueryTab, StatementResult};

/// What the user asked to do with a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableAction {
    Drop {
        schema: String,
        table: String,
        if_exists: bool,
        cascade: bool,
    },
    Truncate {
        schema: String,
        table: String,
        restart_identity: bool,
    },
    Rename {
        schema: String,
        table: String,
        new_name: String,
    },
}

/// The confirmation of an action: the statement the user is asked about.
#[derive(Debug)]
pub struct Confirmation {
    statement: String,
}

impl TableAction {
    /// The statement in `engine`'s syntax. An engine without DDL, or an option its syntax
    /// lacks, is refused, so nothing is sent.
    pub fn preview(&self, engine: Engine) -> Result<Confirmation, CoreError> {
        let dialect = dialect::of(engine)?;
        let unsupported = |option| Err(CoreError::UnsupportedOption { engine, option });
        let statement = match self {
            Self::Drop {
                schema,
                table,
                if_exists,
                cascade,
            } => match dialect {
                Dialect::Postgres => ddl::drop_table(schema, table, *if_exists, *cascade),
                Dialect::Sqlite if *cascade => return unsupported("cascade"),
                Dialect::Sqlite => ddl::sqlite::drop_table(schema, table, *if_exists),
            },
            Self::Truncate {
                schema,
                table,
                restart_identity,
            } => match dialect {
                Dialect::Postgres => ddl::truncate_table(schema, table, *restart_identity),
                // Restarting it would take a second statement, on `sqlite_sequence`.
                Dialect::Sqlite if *restart_identity => return unsupported("restart identity"),
                Dialect::Sqlite => ddl::sqlite::truncate_table(schema, table),
            },
            Self::Rename {
                schema,
                table,
                new_name,
            } => match dialect {
                Dialect::Postgres => ddl::rename_table(schema, table, new_name),
                Dialect::Sqlite => ddl::sqlite::rename_table(schema, table, new_name),
            },
        };
        Ok(Confirmation { statement })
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

    fn drop(table: &str, if_exists: bool, cascade: bool) -> TableAction {
        TableAction::Drop {
            schema: "main".to_owned(),
            table: table.to_owned(),
            if_exists,
            cascade,
        }
    }

    fn truncate(table: &str, restart_identity: bool) -> TableAction {
        TableAction::Truncate {
            schema: "main".to_owned(),
            table: table.to_owned(),
            restart_identity,
        }
    }

    fn rename(table: &str, new_name: &str) -> TableAction {
        TableAction::Rename {
            schema: "main".to_owned(),
            table: table.to_owned(),
            new_name: new_name.to_owned(),
        }
    }

    /// Each action with what PostgreSQL and SQLite are asked to run, or why not.
    #[test]
    fn writes_each_action_in_the_engine_syntax() {
        let cases = [
            (
                drop("t", false, false),
                "drop table main.t",
                Ok(r#"drop table "main"."t""#),
            ),
            (
                drop("My \"T\"", true, false),
                r#"drop table if exists main."My ""T""""#,
                Ok(r#"drop table if exists "main"."My ""T""""#),
            ),
            (
                drop("t", false, true),
                "drop table main.t cascade",
                Err("`cascade` is not supported on SQLite"),
            ),
            (
                truncate("t", false),
                "truncate table main.t",
                Ok(r#"delete from "main"."t""#),
            ),
            // Reserved by SQLite only.
            (
                truncate("index", false),
                "truncate table main.index",
                Ok(r#"delete from "main"."index""#),
            ),
            (
                truncate("t", true),
                "truncate table main.t restart identity",
                Err("`restart identity` is not supported on SQLite"),
            ),
            (
                rename("t", "u"),
                "alter table main.t rename to u",
                Ok(r#"alter table "main"."t" rename to "u""#),
            ),
            (
                rename("order", "New Name"),
                r#"alter table main."order" rename to "New Name""#,
                Ok(r#"alter table "main"."order" rename to "New Name""#),
            ),
        ];
        let preview = |action: &TableAction, engine| {
            action
                .preview(engine)
                .map(|confirmation| confirmation.statement)
                .map_err(|error| error.to_string())
        };
        for (action, postgres, sqlite) in cases {
            assert_eq!(preview(&action, Engine::Postgres), Ok(postgres.to_owned()));
            assert_eq!(
                preview(&action, Engine::Sqlite),
                sqlite.map(str::to_owned).map_err(str::to_owned)
            );
        }
    }
}
