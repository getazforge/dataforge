//! Creating a table from its design: the table, then its indexes.

use df_driver_api::Engine;
use df_sql::ddl::{self, TableDesign};

use super::ScriptConfirmation;

impl ScriptConfirmation {
    /// SQLite has its own syntax; every other engine gets PostgreSQL's.
    pub fn create_table(engine: Engine, design: &TableDesign) -> Self {
        let (table, design_index): (fn(&_) -> _, fn(&_, &_, &_) -> _) = match engine {
            Engine::Sqlite => (ddl::sqlite::create_table, ddl::sqlite::create_design_index),
            _ => (ddl::create_table, ddl::create_design_index),
        };
        let indexes = design
            .indexes
            .iter()
            .map(|index| design_index(&design.schema, &design.table, index));
        Self::new(std::iter::once(table(design)).chain(indexes))
    }
}
