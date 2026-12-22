//! Changing the columns and constraints of an existing table.

use df_sql::ddl::{self, Column};

use super::ScriptConfirmation;

/// One change the user made to a table. Names are unquoted; types and check expressions
/// are SQL the user writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableChange {
    RenameColumn { name: String, new_name: String },
    AddColumn(Column),
    RetypeColumn { name: String, data_type: String },
    DropColumn { name: String },
    AddCheck { expression: String },
}

impl ScriptConfirmation {
    /// One statement per change, in the order given: a change after a rename uses the
    /// new name.
    pub fn modify_table(schema: &str, table: &str, changes: &[TableChange]) -> Self {
        Self::new(
            changes
                .iter()
                .map(|change| statement(schema, table, change)),
        )
    }
}

fn statement(schema: &str, table: &str, change: &TableChange) -> String {
    match change {
        TableChange::RenameColumn { name, new_name } => {
            ddl::rename_column(schema, table, name, new_name)
        }
        TableChange::AddColumn(column) => ddl::add_column(schema, table, column),
        TableChange::RetypeColumn { name, data_type } => {
            ddl::retype_column(schema, table, name, data_type)
        }
        TableChange::DropColumn { name } => ddl::drop_column(schema, table, name),
        TableChange::AddCheck { expression } => ddl::add_check(schema, table, expression),
    }
}
