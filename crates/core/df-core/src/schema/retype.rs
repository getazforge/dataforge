//! What each column a script retypes has at that point of the script.

use df_driver_api::{ColumnDefault, ColumnDefinition, TableDefinition};
use df_sql::ddl::mysql::{ColumnAttributes, ColumnValue};

use super::TableChange;
use crate::CoreError;

/// The attributes for each change, one for one: empty for a change that is no retype.
/// Columns are followed through the changes before, so a renamed one is found by its new
/// name. MySQL's column names ignore case.
pub(super) fn attributes_by_change(
    definition: &TableDefinition,
    changes: &[TableChange],
) -> Result<Vec<ColumnAttributes>, CoreError> {
    let mut columns: Vec<(String, ColumnAttributes)> = definition
        .columns
        .iter()
        .map(|column| (column.name.to_lowercase(), attributes(column)))
        .collect();
    let mut by_change = Vec::with_capacity(changes.len());
    for change in changes {
        let mut of_change = ColumnAttributes::default();
        match change {
            TableChange::RetypeColumn { name, .. } => {
                of_change = columns[position(&columns, name)?].1.clone();
            }
            TableChange::RenameColumn { name, new_name } => {
                let index = position(&columns, name)?;
                columns[index].0 = new_name.to_lowercase();
            }
            TableChange::AddColumn(column) => {
                let added = ColumnAttributes {
                    not_null: column.not_null,
                    ..ColumnAttributes::default()
                };
                columns.push((column.name.to_lowercase(), added));
            }
            TableChange::DropColumn { name } => {
                columns.remove(position(&columns, name)?);
            }
            TableChange::AddCheck { .. } => {}
        }
        by_change.push(of_change);
    }
    Ok(by_change)
}

fn position(columns: &[(String, ColumnAttributes)], name: &str) -> Result<usize, CoreError> {
    let wanted = name.to_lowercase();
    columns
        .iter()
        .position(|(column, _)| *column == wanted)
        .ok_or_else(|| CoreError::UnknownColumn(name.to_owned()))
}

fn attributes(column: &ColumnDefinition) -> ColumnAttributes {
    ColumnAttributes {
        collation: column.collation.clone(),
        not_null: column.not_null,
        value: match &column.default {
            ColumnDefault::None => ColumnValue::Unset,
            ColumnDefault::Expression(value) => ColumnValue::Default(value.clone()),
            ColumnDefault::Generated { expression, stored } => ColumnValue::Generated {
                expression: expression.clone(),
                stored: *stored,
            },
            ColumnDefault::Identity { .. } => ColumnValue::AutoIncrement,
        },
        comment: column.comment.clone(),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::Engine;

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

    #[test]
    fn refuses_a_mysql_retype_without_the_definition() {
        let refused = ScriptConfirmation::modify_table(Engine::MySql, "s", "t", &[retype("n")]);
        assert!(matches!(refused, Err(CoreError::DefinitionNeeded(_))));
    }
}
