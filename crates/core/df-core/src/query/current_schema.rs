//! The schema a tab's unqualified names resolve against (DG-EDT-010). On MySQL a schema
//! is a database.

use df_driver_api::{Engine, ExecOutcome};
use df_sql::quote;

use super::tab::QueryTab;
use crate::CoreError;

impl QueryTab {
    /// The schema the tab is known to be in; `None` while the server's default applies
    /// and the tab cannot name it.
    pub fn current_schema(&self) -> Option<&str> {
        self.current_schema.as_deref()
    }

    /// Makes `schema` the session's search path, or on MySQL its database. Refused inside
    /// a transaction: PostgreSQL's `set` is undone by a rollback, which would leave the
    /// tab naming a schema the server no longer searches.
    pub async fn switch_schema(&mut self, schema: &str) -> Result<(), CoreError> {
        if self.tx_state().is_open() {
            return Err(CoreError::SchemaSwitchInTransaction);
        }
        let known = self.session.list_schemas().await?;
        if !known.iter().any(|name| name == schema) {
            return Err(CoreError::UnknownSchema(schema.to_owned()));
        }
        // Sent directly: in manual mode, running it as a statement would open a
        // transaction first.
        let sql = match self.engine {
            Engine::MySql | Engine::MariaDb => format!("use {}", quote::mysql_ident(schema)),
            _ => format!("set search_path to {}", quote::ident(schema)),
        };
        self.session.execute(&sql, 0).await?;
        self.current_schema = Some(schema.to_owned());
        Ok(())
    }

    /// Asks a MySQL server which database the session is in, after the user's own `use`.
    pub(super) async fn read_database(&mut self) {
        // The `use` succeeded either way: without an answer the database is unknown.
        self.current_schema = match self.session.execute("select database()", 1).await {
            Ok(ExecOutcome::Rows(set)) => set.rows.into_iter().flatten().next().flatten(),
            _ => None,
        };
    }
}

#[cfg(test)]
mod tests;
