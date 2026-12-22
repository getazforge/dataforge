//! The schema a tab's unqualified names resolve against (DG-EDT-010).

use df_sql::quote;

use super::tab::QueryTab;
use crate::CoreError;

impl QueryTab {
    /// The schema the tab last switched to; `None` while the server's default applies.
    pub fn current_schema(&self) -> Option<&str> {
        self.current_schema.as_deref()
    }

    /// Makes `schema` the session's search path. Refused inside a transaction: `set` is
    /// undone by a rollback, which would leave the tab naming a schema the server no
    /// longer searches.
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
        let sql = format!("set search_path to {}", quote::ident(schema));
        self.session.execute(&sql, 0).await?;
        self.current_schema = Some(schema.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
