//! Creating a table from its design: the table, then its indexes.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::{self, TableDesign};

use super::ScriptConfirmation;
use super::dialect;
use crate::CoreError;

impl ScriptConfirmation {
    pub fn create_table(engine: Engine, design: &TableDesign) -> Result<Self, CoreError> {
        let dialect = dialect::of(engine)?;
        let (table, design_index): (fn(&_) -> _, fn(&_, &_, &_) -> _) = match dialect {
            Dialect::Sqlite => (ddl::sqlite::create_table, ddl::sqlite::create_design_index),
            Dialect::Postgres => (ddl::create_table, ddl::create_design_index),
            Dialect::MySql => (ddl::mysql::create_table, ddl::mysql::create_design_index),
            Dialect::SqlServer => (ddl::mssql::create_table, ddl::mssql::create_design_index),
        };
        let indexes = design
            .indexes
            .iter()
            .map(|index| design_index(&design.schema, &design.table, index));
        Ok(Self::written_in(
            dialect,
            std::iter::once(table(design)).chain(indexes),
        ))
    }
}
