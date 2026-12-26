//! Changing the columns and constraints of an existing table.

use std::fmt;

use df_driver_api::{Engine, Session, TableDefinition};
use df_sql::Dialect;
use df_sql::ddl::mysql::{ColumnAttributes, ColumnValue};
use df_sql::ddl::{self, Column};

use super::ScriptConfirmation;
use super::dialect;
use super::retype::attributes_by_change;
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
    ///
    /// A MySQL or SQL Server retype is refused here: it needs the column as it is. See
    /// [`Self::modify_table_with`] and [`Self::modify_table_on`].
    pub fn modify_table(
        engine: Engine,
        schema: &str,
        table: &str,
        changes: &[TableChange],
    ) -> Result<Self, CoreError> {
        let dialect = accepted(engine, changes)?;
        if needs_definition(dialect, changes) {
            return Err(CoreError::DefinitionNeeded(engine));
        }
        Ok(script(dialect, schema, table, changes, &[]))
    }

    /// [`Self::modify_table`] for a table already read. MySQL and SQL Server define a
    /// column anew to retype it, so what the column has in `definition` is repeated.
    pub fn modify_table_with(
        engine: Engine,
        definition: &TableDefinition,
        schema: &str,
        table: &str,
        changes: &[TableChange],
    ) -> Result<Self, CoreError> {
        let dialect = accepted(engine, changes)?;
        let attributes = if needs_definition(dialect, changes) {
            attributes_by_change(definition, changes)?
        } else {
            Vec::new()
        };
        Ok(script(dialect, schema, table, changes, &attributes))
    }

    /// [`Self::modify_table_with`] for a table on the server of `session`, whose definition
    /// is read once, and only when the script needs it.
    pub async fn modify_table_on(
        engine: Engine,
        session: &mut dyn Session,
        schema: &str,
        table: &str,
        changes: &[TableChange],
    ) -> Result<Self, CoreError> {
        let dialect = accepted(engine, changes)?;
        if !needs_definition(dialect, changes) {
            return Self::modify_table(engine, schema, table, changes);
        }
        let definition = session
            .table_definition(schema, table)
            .await?
            .ok_or_else(|| CoreError::TableNotFound(format!("{schema}.{table}")))?;
        Self::modify_table_with(engine, &definition, schema, table, changes)
    }
}

/// The dialect to write `changes` in, when `engine` can make every one of them.
fn accepted(engine: Engine, changes: &[TableChange]) -> Result<Dialect, CoreError> {
    let dialect = dialect::of(engine)?;
    match changes.iter().find(|change| !change.is_native_to(dialect)) {
        Some(change) => Err(CoreError::UnsupportedChange {
            engine,
            change: change.clone(),
        }),
        None => Ok(dialect),
    }
}

fn needs_definition(dialect: Dialect, changes: &[TableChange]) -> bool {
    matches!(dialect, Dialect::MySql | Dialect::SqlServer)
        && changes
            .iter()
            .any(|change| matches!(change, TableChange::RetypeColumn { .. }))
}

/// `attributes` goes with `changes`, one for one; only a retype reads its own.
fn script(
    dialect: Dialect,
    schema: &str,
    table: &str,
    changes: &[TableChange],
    attributes: &[ColumnAttributes],
) -> ScriptConfirmation {
    let plain = ColumnAttributes::default();
    ScriptConfirmation::written_in(
        dialect,
        changes.iter().enumerate().map(|(index, change)| {
            let column = attributes.get(index).unwrap_or(&plain);
            statement(dialect, schema, table, change, column)
        }),
    )
}

fn statement(
    dialect: Dialect,
    schema: &str,
    table: &str,
    change: &TableChange,
    column_now: &ColumnAttributes,
) -> String {
    match change {
        TableChange::RenameColumn { name, new_name } => match dialect {
            Dialect::Sqlite => ddl::sqlite::rename_column(schema, table, name, new_name),
            Dialect::Postgres => ddl::rename_column(schema, table, name, new_name),
            Dialect::MySql => ddl::mysql::rename_column(schema, table, name, new_name),
            Dialect::SqlServer => ddl::mssql::rename_column(schema, table, name, new_name),
        },
        TableChange::AddColumn(column) => match dialect {
            Dialect::Sqlite => ddl::sqlite::add_column(schema, table, column),
            Dialect::Postgres => ddl::add_column(schema, table, column),
            Dialect::MySql => ddl::mysql::add_column(schema, table, column),
            Dialect::SqlServer => ddl::mssql::add_column(schema, table, column),
        },
        TableChange::RetypeColumn { name, data_type } => match dialect {
            Dialect::MySql => ddl::mysql::retype_column(schema, table, name, data_type, column_now),
            Dialect::SqlServer => {
                let alter = ddl::mssql::retype_column(
                    schema,
                    table,
                    name,
                    data_type,
                    column_now.collation.as_deref(),
                    column_now.not_null,
                );
                match &column_now.value {
                    ColumnValue::Default(expression) => ddl::mssql::retype_column_keeping_default(
                        schema, table, name, expression, &alter,
                    ),
                    _ => alter,
                }
            }
            // SQLite never gets here: `is_native_to` refused the change.
            Dialect::Postgres | Dialect::Sqlite => {
                ddl::retype_column(schema, table, name, data_type)
            }
        },
        TableChange::DropColumn { name } => match dialect {
            Dialect::Sqlite => ddl::sqlite::drop_column(schema, table, name),
            Dialect::Postgres => ddl::drop_column(schema, table, name),
            Dialect::MySql => ddl::mysql::drop_column(schema, table, name),
            Dialect::SqlServer => ddl::mssql::drop_column(schema, table, name),
        },
        TableChange::AddCheck { expression } => match dialect {
            Dialect::MySql => ddl::mysql::add_check(schema, table, expression),
            Dialect::SqlServer => ddl::mssql::add_check(schema, table, expression),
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
