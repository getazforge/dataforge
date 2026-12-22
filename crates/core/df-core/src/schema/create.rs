//! Creating a table from its design: the table, then its indexes.

use df_sql::ddl::{self, TableDesign};

use super::ScriptConfirmation;

impl ScriptConfirmation {
    pub fn create_table(design: &TableDesign) -> Self {
        let indexes = design
            .indexes
            .iter()
            .map(|index| ddl::create_design_index(&design.schema, &design.table, index));
        Self::new(std::iter::once(ddl::create_table(design)).chain(indexes))
    }
}
