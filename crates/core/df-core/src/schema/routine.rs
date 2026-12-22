//! Editing a function or procedure: the user changes the statement the server gives for
//! it ([`Explorer::routine_source`](crate::Explorer::routine_source)) and runs it.

use df_sql::ddl;

use super::ScriptConfirmation;

impl ScriptConfirmation {
    /// `source` is the whole `create or replace` statement as edited.
    pub fn edit_routine(source: &str) -> Self {
        Self::new([ddl::without_terminator(source).to_owned()])
    }
}
