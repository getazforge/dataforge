//! What a column a script defines anew has once its change is made.

use df_driver_api::TableDefinition;
use df_sql::Dialect;
use df_sql::ddl::mysql::{ColumnAttributes, ColumnValue};
use df_sql::quote::mysql_ident;

use super::TableChange;
use crate::CoreError;
use crate::generate::mysql_attributes;

/// A column as a statement that defines it anew writes it.
#[derive(Clone, Debug)]
pub(super) struct Redefined {
    pub data_type: String,
    pub attributes: ColumnAttributes,
}

/// For each change, one for one, the column it changes as it then is; `None` for a
/// change that is of no column. Columns are followed through the changes before, so a
/// renamed one is found by its new name. Names are compared as [`position`] says.
pub(super) fn redefined_by_change(
    dialect: Dialect,
    definition: &TableDefinition,
    changes: &[TableChange],
) -> Result<Vec<Option<Redefined>>, CoreError> {
    let mut columns: Vec<(String, Redefined)> = definition
        .columns
        .iter()
        .map(|column| {
            let found = Redefined {
                data_type: column.type_name.clone(),
                attributes: mysql_attributes(column),
            };
            (column.name.clone(), found)
        })
        .collect();
    let mut by_change = Vec::with_capacity(changes.len());
    for change in changes {
        let mut of_change = None;
        match change {
            TableChange::RetypeColumn { name, .. }
            | TableChange::SetNotNull { name }
            | TableChange::DropNotNull { name }
            | TableChange::SetDefault { name, .. }
            | TableChange::DropDefault { name }
            | TableChange::AddIdentity { name, .. }
            | TableChange::DropIdentity { name } => {
                let at = position(&columns, name)?;
                let column = &mut columns[at].1;
                alter(column, change);
                of_change = Some(column.clone());
            }
            TableChange::RenameColumn { name, new_name } => {
                let at = position(&columns, name)?;
                rename(&mut columns[at], new_name);
            }
            TableChange::AddColumn(column) => {
                let added = Redefined {
                    data_type: column.data_type.clone(),
                    attributes: ColumnAttributes {
                        not_null: column.not_null,
                        ..ColumnAttributes::default()
                    },
                };
                columns.push((column.name.clone(), added));
            }
            TableChange::DropColumn { name } => {
                columns.remove(position(&columns, name)?);
            }
            // MariaDB names the check of a column after it: dropping it is defining the
            // column without it.
            TableChange::DropCheck { name } if dialect == Dialect::MySql => {
                if let Ok(at) = position(&columns, name)
                    && columns[at].1.attributes.check.take().is_some()
                {
                    of_change = Some(columns[at].1.clone());
                }
            }
            _ => {}
        }
        by_change.push(of_change);
    }
    Ok(by_change)
}

fn alter(column: &mut Redefined, change: &TableChange) {
    match change {
        TableChange::RetypeColumn { data_type, .. } => column.data_type.clone_from(data_type),
        TableChange::SetNotNull { .. } => column.attributes.not_null = true,
        TableChange::DropNotNull { .. } => column.attributes.not_null = false,
        TableChange::SetDefault { expression, .. } => {
            column.attributes.value = ColumnValue::Default(expression.clone());
        }
        TableChange::AddIdentity { .. } => column.attributes.value = ColumnValue::AutoIncrement,
        TableChange::DropDefault { .. } | TableChange::DropIdentity { .. } => {
            column.attributes.value = ColumnValue::Unset;
        }
        _ => {}
    }
}

/// Renames a column in its own check too, as the server does. A check with a string in it
/// is left as it was, since the string may hold the name: the server refuses the retype.
fn rename((name, column): &mut (String, Redefined), new_name: &str) {
    if let Some(check) = &mut column.attributes.check
        && !check.contains('\'')
    {
        *check = check.replace(&mysql_ident(name), &mysql_ident(new_name));
    }
    new_name.clone_into(name);
}

/// MySQL's column names ignore case, as SQL Server's do under its usual collations. A
/// database whose collation does not may hold two that differ in case alone, so the name
/// written as asked goes first.
fn position(columns: &[(String, Redefined)], name: &str) -> Result<usize, CoreError> {
    let wanted = name.to_lowercase();
    columns
        .iter()
        .position(|(column, _)| column == name)
        .or_else(|| {
            columns
                .iter()
                .position(|(column, _)| column.to_lowercase() == wanted)
        })
        .ok_or_else(|| CoreError::UnknownColumn(name.to_owned()))
}

#[cfg(test)]
mod tests {
    use df_driver_api::{ColumnDefault, ColumnDefinition, Engine};

    use crate::ScriptConfirmation;
    use crate::test_session::Scripted;
    use crate::{Column, TableChange};

    use super::*;

    fn session() -> Scripted {
        let column = ColumnDefinition {
            name: "N".to_owned(),
            type_name: "int".to_owned(),
            not_null: true,
            ..ColumnDefinition::default()
        };
        let table = TableDefinition {
            columns: vec![column],
            ..TableDefinition::default()
        };
        Scripted {
            tables: vec![("t".to_owned(), table)],
            ..Scripted::default()
        }
    }

    fn retype(name: &str) -> TableChange {
        TableChange::RetypeColumn {
            name: name.to_owned(),
            data_type: "bigint".to_owned(),
        }
    }

    async fn script(table: &str, changes: &[TableChange]) -> Result<String, String> {
        ScriptConfirmation::modify_table_on(Engine::MySql, &mut session(), "s", table, changes)
            .await
            .map(|confirmation| confirmation.script().to_owned())
            .map_err(|error| error.to_string())
    }

    /// MariaDB keeps a check inside its column, and drops one the retype leaves out.
    #[tokio::test]
    async fn a_retype_keeps_the_columns_check_under_its_new_name() {
        let changes = [
            TableChange::RenameColumn {
                name: "n".to_owned(),
                new_name: "m".to_owned(),
            },
            retype("m"),
        ];
        for (check, kept) in [("`N` > 0", "`m` > 0"), ("`N` <> '`N`'", "`N` <> '`N`'")] {
            let mut session = session();
            session.tables[0].1.columns[0].check = Some(check.to_owned());
            let script = ScriptConfirmation::modify_table_on(
                Engine::MariaDb,
                &mut session,
                "s",
                "t",
                &changes,
            )
            .await
            .expect("scripts");
            let retype =
                format!("alter table `s`.`t` modify column `m` bigint not null check ({kept});");
            assert!(script.script().ends_with(&retype), "{}", script.script());
        }
    }

    #[tokio::test]
    async fn finds_a_column_through_the_changes_before_its_retype() {
        let changes = [
            TableChange::RenameColumn {
                name: "n".to_owned(),
                new_name: "m".to_owned(),
            },
            retype("m"),
            TableChange::AddColumn(Column {
                name: "added".to_owned(),
                data_type: "int".to_owned(),
                not_null: true,
            }),
            retype("added"),
        ];
        assert_eq!(
            script("t", &changes).await.as_deref(),
            Ok("alter table `s`.`t` rename column `n` to `m`;\n\
                alter table `s`.`t` modify column `m` bigint not null;\n\
                alter table `s`.`t` add column `added` int not null;\n\
                alter table `s`.`t` modify column `added` bigint not null;")
        );
    }

    #[tokio::test]
    async fn refuses_a_retype_of_what_is_not_there() {
        let missing = "column gone does not exist in this table";
        assert_eq!(
            script("t", &[retype("gone")]).await,
            Err(missing.to_owned())
        );
        let dropped = [
            TableChange::DropColumn {
                name: "n".to_owned(),
            },
            retype("n"),
        ];
        let missing = "column n does not exist in this table";
        assert_eq!(script("t", &dropped).await, Err(missing.to_owned()));
        let no_table = "table s.other was not found";
        assert_eq!(
            script("other", &[retype("n")]).await,
            Err(no_table.to_owned())
        );
    }

    #[tokio::test]
    async fn keeps_on_sql_server_the_default_of_a_retyped_column() {
        let column = ColumnDefinition {
            name: "n".to_owned(),
            type_name: "int".to_owned(),
            default: ColumnDefault::Expression("((7))".to_owned()),
            ..ColumnDefinition::default()
        };
        let table = TableDefinition {
            columns: vec![column],
            ..TableDefinition::default()
        };
        let mut session = Scripted {
            tables: vec![("t".to_owned(), table)],
            ..Scripted::default()
        };

        let confirmation = ScriptConfirmation::modify_table_on(
            Engine::SqlServer,
            &mut session,
            "dbo",
            "t",
            &[retype("n")],
        )
        .await
        .expect("retypes");

        let script = confirmation.script();
        assert!(script.contains("alter table [dbo].[t] alter column [n] bigint null\n"));
        assert!(script.contains("N' default ((7)) for [n]'"));
    }

    #[test]
    fn repeats_the_attributes_of_a_definition_already_read_after_a_rename() {
        let column = ColumnDefinition {
            name: "n".to_owned(),
            type_name: "int".to_owned(),
            not_null: true,
            default: ColumnDefault::Expression("7".to_owned()),
            ..ColumnDefinition::default()
        };
        let definition = TableDefinition {
            columns: vec![column],
            ..TableDefinition::default()
        };
        let changes = [
            TableChange::RenameColumn {
                name: "n".to_owned(),
                new_name: "m".to_owned(),
            },
            retype("m"),
        ];
        let script = |engine| {
            ScriptConfirmation::modify_table_with(engine, &definition, "s", "t", &changes)
                .expect("retypes")
                .script()
                .to_owned()
        };

        assert_eq!(
            script(Engine::MySql),
            "alter table `s`.`t` rename column `n` to `m`;\n\
             alter table `s`.`t` modify column `m` bigint not null default 7;"
        );
        let mssql = script(Engine::SqlServer);
        assert!(mssql.contains("alter table [s].[t] alter column [m] bigint not null\n"));
        assert!(mssql.contains("N' default 7 for [m]'"));
    }

    #[test]
    fn refuses_a_retype_without_the_definition() {
        for engine in [Engine::MySql, Engine::SqlServer] {
            let refused = ScriptConfirmation::modify_table(engine, "s", "t", &[retype("n")]);
            assert!(matches!(refused, Err(CoreError::DefinitionNeeded(_))));
        }
    }

    #[tokio::test]
    async fn repeats_on_sql_server_the_nullability_and_collation_of_each_retyped_column() {
        let column = |name: &str, collation: Option<&str>, not_null| ColumnDefinition {
            name: name.to_owned(),
            type_name: "varchar(9)".to_owned(),
            collation: collation.map(str::to_owned),
            not_null,
            ..ColumnDefinition::default()
        };
        let table = TableDefinition {
            columns: vec![
                column("a", Some("Latin1_General_BIN2"), false),
                // Only a case-sensitive database holds both.
                column("A", None, true),
            ],
            ..TableDefinition::default()
        };
        let mut session = Scripted {
            tables: vec![("t".to_owned(), table)],
            ..Scripted::default()
        };
        let retype = |name: &str| TableChange::RetypeColumn {
            name: name.to_owned(),
            data_type: "varchar(20)".to_owned(),
        };
        let changes = [retype("A"), retype("a")];

        let confirmation = ScriptConfirmation::modify_table_on(
            Engine::SqlServer,
            &mut session,
            "dbo",
            "t",
            &changes,
        )
        .await
        .expect("retypes");

        assert_eq!(
            confirmation.script(),
            "alter table [dbo].[t] alter column [A] varchar(20) not null;\n\
             alter table [dbo].[t] alter column [a] varchar(20) collate Latin1_General_BIN2 null;"
        );
    }
}
