//! Creating a table from its design: the table, then its indexes.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::{self, TableDesign};

use super::ScriptConfirmation;
use super::dialect;
use crate::CoreError;

impl ScriptConfirmation {
    pub fn create_table(engine: Engine, design: &TableDesign) -> Result<Self, CoreError> {
        let (table, design_index): (fn(&_) -> _, fn(&_, &_, &_) -> _) = match dialect::of(engine)? {
            Dialect::Sqlite => (ddl::sqlite::create_table, ddl::sqlite::create_design_index),
            Dialect::Postgres => (ddl::create_table, ddl::create_design_index),
        };
        let indexes = design
            .indexes
            .iter()
            .map(|index| design_index(&design.schema, &design.table, index));
        Ok(Self::new(std::iter::once(table(design)).chain(indexes)))
    }
}
