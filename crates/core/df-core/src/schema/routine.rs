//! Editing a function or procedure: the user changes the statement the server gives for
//! it ([`Explorer::routine_source`](crate::Explorer::routine_source)) and runs it.

use df_driver_api::Engine;
use df_sql::ddl;

use super::ScriptConfirmation;
use super::dialect::postgres_only;
use crate::CoreError;

impl ScriptConfirmation {
    /// `source` is the whole `create or replace` statement as edited.
    pub fn edit_routine(engine: Engine, source: &str) -> Result<Self, CoreError> {
        postgres_only(engine)?;
        Ok(Self::new([ddl::without_terminator(source).to_owned()]))
    }
}
