//! Actions on an existing object from the database tree.

mod mysql;
mod postgres;
mod sqlite;
mod sqlserver;
#[cfg(test)]
mod tests;

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::RoutineKind;

use super::ConfirmAnswer;
use super::dialect;
use crate::CoreError;
use crate::query::{ParamValues, QueryTab, StatementResult};

/// An object an action is on, named as the catalog stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbObject {
    Schema {
        name: String,
    },
    Table {
        schema: String,
        name: String,
    },
    View {
        schema: String,
        name: String,
    },
    MaterializedView {
        schema: String,
        name: String,
    },
    /// A function or a procedure.
    Routine {
        schema: String,
        name: String,
        kind: RoutineKind,
        /// The identity arguments as `pg_get_function_identity_arguments` prints them
        /// (`integer, text`), which name one overload. They are written as given, so
        /// they must come from the server's catalog. Only PostgreSQL writes them: MySQL
        /// and SQL Server have no overloads.
        arguments: String,
    },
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
            Dialect::Postgres => Ok(postgres::statement(self)),
            Dialect::Sqlite => sqlite::statement(self),
            Dialect::MySql => mysql::statement(self),
            Dialect::SqlServer => sqlserver::statement(self),
        }
        .map_err(|option| CoreError::UnsupportedOption { engine, option })?;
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
