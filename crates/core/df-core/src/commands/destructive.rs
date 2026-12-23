use super::Command;
use crate::schema::TableAction;

/// What a destructive command does to a table.
#[derive(Clone, Copy, Debug)]
pub(super) enum Destructive {
    Drop,
    Truncate,
    Rename,
}

impl Command {
    /// The action of a destructive command on a table, whose
    /// [`preview`](TableAction::preview) is the SQL to confirm. `None` for the other
    /// commands. Only Rename reads `new_name`. No option, such as cascade, is set.
    pub fn table_action(&self, schema: &str, table: &str, new_name: &str) -> Option<TableAction> {
        let operation = self.destructive?;
        let (schema, table) = (schema.to_owned(), table.to_owned());
        Some(match operation {
            Destructive::Drop => TableAction::Drop {
                schema,
                table,
                if_exists: false,
                cascade: false,
            },
            Destructive::Truncate => TableAction::Truncate {
                schema,
                table,
                restart_identity: false,
            },
            Destructive::Rename => TableAction::Rename {
                schema,
                table,
                new_name: new_name.to_owned(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::Engine;

    use crate::commands::{commands, menu};
    use crate::goto::ObjectKind;

    #[test]
    fn every_destructive_table_command_is_confirmed_with_its_statement() {
        let confirmed: Vec<_> = menu(&ObjectKind::Table)
            .concat()
            .into_iter()
            .filter(|command| command.is_destructive())
            .map(|command| {
                let action = command.table_action("sales", "orders", "old_orders");
                let confirmation = action.map(|action| action.preview(Engine::Postgres));
                let statement = match confirmation {
                    Some(Ok(confirmation)) => confirmation.statement().to_owned(),
                    other => panic!("{}: {other:?}", command.id()),
                };
                (command.id(), statement)
            })
            .collect();
        let expected = [
            ("rename", "alter table sales.orders rename to old_orders"),
            ("truncate", "truncate table sales.orders"),
            ("drop", "drop table sales.orders"),
        ];
        assert_eq!(
            confirmed,
            expected.map(|(id, statement)| (id, statement.to_owned()))
        );
    }

    #[test]
    fn only_destructive_commands_have_a_table_action() {
        for command in commands() {
            let action = command.table_action("s", "t", "u");
            assert_eq!(
                action.is_some(),
                command.is_destructive(),
                "{}",
                command.id()
            );
        }
    }
}
