//! Changing the columns and constraints of an existing table.

use std::fmt;

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::{self, Column};

use super::ScriptConfirmation;
use super::dialect;
use crate::CoreError;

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

impl TableChange {
    /// SQLite's `alter table` can rename, add and drop columns, and nothing else.
    fn is_native_to(&self, dialect: Dialect) -> bool {
        dialect != Dialect::Sqlite
            || !matches!(self, Self::RetypeColumn { .. } | Self::AddCheck { .. })
    }
}

/// The change as an error names it.
impl fmt::Display for TableChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RenameColumn { name, new_name } => {
                write!(f, "rename column {name} to {new_name}")
            }
            Self::AddColumn(column) => write!(f, "add column {}", column.name),
            Self::RetypeColumn { name, data_type } => {
                write!(f, "change the type of column {name} to {data_type}")
            }
            Self::DropColumn { name } => write!(f, "drop column {name}"),
            Self::AddCheck { expression } => write!(f, "add check ({expression})"),
        }
    }
}

impl ScriptConfirmation {
    /// One statement per change, in the order given: a change after a rename uses the
    /// new name. A change the engine cannot make to an existing table refuses the whole
    /// script, so nothing of it is sent.
    pub fn modify_table(
        engine: Engine,
        schema: &str,
        table: &str,
        changes: &[TableChange],
    ) -> Result<Self, CoreError> {
        let dialect = dialect::of(engine)?;
        if let Some(change) = changes.iter().find(|change| !change.is_native_to(dialect)) {
            return Err(CoreError::UnsupportedChange {
                engine,
                change: change.clone(),
            });
        }
        Ok(Self::written_in(
            dialect,
            changes
                .iter()
                .map(|change| statement(dialect, schema, table, change)),
        ))
    }
}

fn statement(dialect: Dialect, schema: &str, table: &str, change: &TableChange) -> String {
    match change {
        TableChange::RenameColumn { name, new_name } => match dialect {
            Dialect::Sqlite => ddl::sqlite::rename_column(schema, table, name, new_name),
            Dialect::Postgres => ddl::rename_column(schema, table, name, new_name),
            Dialect::MySql => ddl::mysql::rename_column(schema, table, name, new_name),
        },
        TableChange::AddColumn(column) => match dialect {
            Dialect::Sqlite => ddl::sqlite::add_column(schema, table, column),
            Dialect::Postgres => ddl::add_column(schema, table, column),
            Dialect::MySql => ddl::mysql::add_column(schema, table, column),
        },
        TableChange::RetypeColumn { name, data_type } => match dialect {
            Dialect::MySql => ddl::mysql::retype_column(schema, table, name, data_type),
            // SQLite never gets here: `is_native_to` refused the change.
            Dialect::Postgres | Dialect::Sqlite => {
                ddl::retype_column(schema, table, name, data_type)
            }
        },
        TableChange::DropColumn { name } => match dialect {
            Dialect::Sqlite => ddl::sqlite::drop_column(schema, table, name),
            Dialect::Postgres => ddl::drop_column(schema, table, name),
            Dialect::MySql => ddl::mysql::drop_column(schema, table, name),
        },
        TableChange::AddCheck { expression } => match dialect {
            Dialect::MySql => ddl::mysql::add_check(schema, table, expression),
            // As above, SQLite never gets here.
            Dialect::Postgres | Dialect::Sqlite => ddl::add_check(schema, table, expression),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_sqlite_cannot_alter_and_names_it() {
        let rename = TableChange::RenameColumn {
            name: "a".to_owned(),
            new_name: "b".to_owned(),
        };
        let cases = [
            (
                TableChange::RetypeColumn {
                    name: "n".to_owned(),
                    data_type: "bigint".to_owned(),
                },
                "SQLite cannot change the type of column n to bigint on an existing table",
            ),
            (
                TableChange::AddCheck {
                    expression: "n >= 0".to_owned(),
                },
                "SQLite cannot add check (n >= 0) on an existing table",
            ),
        ];
        for (change, message) in cases {
            let changes = [rename.clone(), change];
            let refused = ScriptConfirmation::modify_table(Engine::Sqlite, "main", "t", &changes);
            assert_eq!(refused.expect_err("refused").to_string(), message);
            assert!(ScriptConfirmation::modify_table(Engine::Postgres, "s", "t", &changes).is_ok());
        }
    }
}
