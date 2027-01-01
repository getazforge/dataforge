//! Changing the columns, constraints and indexes of an existing table.

use std::fmt;

mod columns;
mod statement;

use df_driver_api::{Engine, Session, TableDefinition};
use df_sql::Dialect;
use df_sql::ddl::{Column, ForeignKey, Identity, Index, TableKey};

use super::ScriptConfirmation;
use super::dialect;
use crate::CoreError;
use columns::{Redefined, redefined_by_change};
use statement::statement;

/// One change the user made to a table. Names are unquoted; types, defaults and check
/// expressions are SQL the user writes. Keys, checks and indexes are dropped by the name
/// the server gave them. A key to rename can be a foreign one, except on MySQL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableChange {
    RenameColumn {
        name: String,
        new_name: String,
    },
    AddColumn(Column),
    RetypeColumn {
        name: String,
        data_type: String,
    },
    DropColumn {
        name: String,
    },
    SetNotNull {
        name: String,
    },
    DropNotNull {
        name: String,
    },
    SetDefault {
        name: String,
        expression: String,
    },
    DropDefault {
        name: String,
    },
    /// On MySQL, `auto_increment`. Only PostgreSQL has options to alter.
    AddIdentity {
        name: String,
        identity: Identity,
    },
    AlterIdentity {
        name: String,
        from: Box<Identity>,
        to: Identity,
    },
    DropIdentity {
        name: String,
    },
    AddPrimaryKey(TableKey),
    DropPrimaryKey {
        name: String,
    },
    AddUnique(TableKey),
    DropUnique {
        name: String,
    },
    AddForeignKey(ForeignKey),
    DropForeignKey {
        name: String,
    },
    RenameKey {
        name: String,
        new_name: String,
    },
    AddIndex(Index),
    DropIndex {
        name: String,
    },
    AddCheck {
        expression: String,
    },
    DropCheck {
        name: String,
    },
}

impl TableChange {
    /// SQLite's `alter table` can rename, add and drop columns, and nothing else; its
    /// indexes are objects of their own. SQL Server sets an identity when it makes the
    /// column.
    fn is_native_to(&self, dialect: Dialect) -> bool {
        match dialect {
            Dialect::Postgres => true,
            Dialect::MySql => !matches!(self, Self::AlterIdentity { .. }),
            Dialect::SqlServer => !matches!(
                self,
                Self::AddIdentity { .. } | Self::AlterIdentity { .. } | Self::DropIdentity { .. }
            ),
            Dialect::Sqlite => matches!(
                self,
                Self::RenameColumn { .. }
                    | Self::AddColumn(_)
                    | Self::DropColumn { .. }
                    | Self::AddIndex(_)
                    | Self::DropIndex { .. }
            ),
        }
    }

    /// Whether it can lose data, or changes what identifies a row, and so is asked about.
    pub fn is_risky(&self) -> bool {
        matches!(
            self,
            Self::RetypeColumn { .. }
                | Self::DropColumn { .. }
                | Self::AddPrimaryKey(_)
                | Self::DropPrimaryKey { .. }
        )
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
            Self::SetNotNull { name } => write!(f, "make column {name} not null"),
            Self::DropNotNull { name } => write!(f, "let column {name} be null"),
            Self::SetDefault { name, .. } => write!(f, "set the default of column {name}"),
            Self::DropDefault { name } => write!(f, "drop the default of column {name}"),
            Self::AddIdentity { name, .. } => write!(f, "make column {name} an identity"),
            Self::AlterIdentity { name, .. } => write!(f, "change the identity of column {name}"),
            Self::DropIdentity { name } => write!(f, "drop the identity of column {name}"),
            Self::AddPrimaryKey(key) => {
                write!(f, "add primary key ({})", key.columns.join(", "))
            }
            Self::DropPrimaryKey { name } => write!(f, "drop primary key {name}"),
            Self::AddUnique(key) => write!(f, "add unique ({})", key.columns.join(", ")),
            Self::DropUnique { name } => write!(f, "drop unique constraint {name}"),
            Self::AddForeignKey(key) => write!(f, "add foreign key to {}", key.ref_table),
            Self::DropForeignKey { name } => write!(f, "drop foreign key {name}"),
            Self::RenameKey { name, new_name } => write!(f, "rename key {name} to {new_name}"),
            Self::AddIndex(index) => write!(f, "add index {}", index.name),
            Self::DropIndex { name } => write!(f, "drop index {name}"),
            Self::AddCheck { expression } => write!(f, "add check ({expression})"),
            Self::DropCheck { name } => write!(f, "drop check {name}"),
        }
    }
}

impl ScriptConfirmation {
    /// One statement per change, in the order given: a change after a rename uses the
    /// new name. A change the engine cannot make to an existing table refuses the whole
    /// script, so nothing of it is sent.
    ///
    /// MySQL and SQL Server define a column anew to retype it or to change what it may
    /// hold, which is refused here: it needs the column as it is. See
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

    /// [`Self::modify_table`] for a table already read: what a column defined anew has
    /// in `definition` is repeated.
    pub fn modify_table_with(
        engine: Engine,
        definition: &TableDefinition,
        schema: &str,
        table: &str,
        changes: &[TableChange],
    ) -> Result<Self, CoreError> {
        let dialect = accepted(engine, changes)?;
        let columns = if needs_definition(dialect, changes) {
            redefined_by_change(dialect, definition, changes)?
        } else {
            Vec::new()
        };
        Ok(script(dialect, schema, table, changes, &columns))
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
            change: Box::new(change.clone()),
        }),
        None => Ok(dialect),
    }
}

/// Whether a change defines a column anew, or, on MySQL, may: MariaDB keeps a check
/// inside its column.
fn needs_definition(dialect: Dialect, changes: &[TableChange]) -> bool {
    matches!(dialect, Dialect::MySql | Dialect::SqlServer)
        && changes.iter().any(|change| {
            matches!(
                change,
                TableChange::RetypeColumn { .. }
                    | TableChange::SetNotNull { .. }
                    | TableChange::DropNotNull { .. }
            ) || dialect == Dialect::MySql
                && matches!(
                    change,
                    TableChange::SetDefault { .. }
                        | TableChange::DropDefault { .. }
                        | TableChange::AddIdentity { .. }
                        | TableChange::DropIdentity { .. }
                        | TableChange::DropCheck { .. }
                )
        })
}

/// `columns` goes with `changes`, one for one, and is empty without a definition.
fn script(
    dialect: Dialect,
    schema: &str,
    table: &str,
    changes: &[TableChange],
    columns: &[Option<Redefined>],
) -> ScriptConfirmation {
    ScriptConfirmation::written_in(
        dialect,
        changes.iter().enumerate().map(|(index, change)| {
            let column = columns.get(index).and_then(Option::as_ref);
            statement(dialect, schema, table, change, column)
        }),
    )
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
