use df_driver_api::{RoutineEntry, RoutineKind};
use df_sql::ddl;

use super::Command;
use crate::goto::ObjectKind;
use crate::schema::{DbObject, ObjectAction};

/// What a destructive command does to an object.
#[derive(Clone, Copy, Debug)]
pub(super) enum Destructive {
    Drop,
    Truncate,
    Rename,
}

impl Command {
    /// The action of a destructive command on an object, whose
    /// [`preview`](ObjectAction::preview) is the SQL to confirm. `None` for the other
    /// commands and for the kinds whose menu lacks this one. A schema is named by `name`
    /// alone. A routine also takes its catalog entry, whose kind and arguments tell which
    /// one is meant: without it there is no action. Only Rename reads `new_name`. No
    /// option, such as cascade, is set.
    pub fn object_action(
        &self,
        kind: &ObjectKind,
        schema: &str,
        name: &str,
        routine: Option<&RoutineEntry>,
        new_name: &str,
    ) -> Option<ObjectAction> {
        let operation = self.destructive.filter(|_| self.applies_to(kind))?;
        let (schema, name) = (schema.to_owned(), name.to_owned());
        let object = match kind {
            ObjectKind::Schema => DbObject::Schema { name },
            ObjectKind::Table | ObjectKind::Partition { .. } => DbObject::Table { schema, name },
            ObjectKind::View => DbObject::View { schema, name },
            ObjectKind::MaterializedView => DbObject::MaterializedView { schema, name },
            ObjectKind::Routine => {
                let routine = routine?;
                DbObject::Routine {
                    schema,
                    name,
                    kind: ddl_kind(routine.kind),
                    arguments: routine.arguments.clone(),
                }
            }
        };
        Some(match operation {
            Destructive::Drop => ObjectAction::Drop {
                object,
                if_exists: false,
                cascade: false,
            },
            Destructive::Truncate => match object {
                DbObject::Table {
                    schema,
                    name: table,
                } => ObjectAction::Truncate {
                    schema,
                    table,
                    restart_identity: false,
                },
                _ => return None,
            },
            Destructive::Rename => ObjectAction::Rename {
                object,
                new_name: new_name.to_owned(),
            },
        })
    }
}

fn ddl_kind(kind: RoutineKind) -> ddl::RoutineKind {
    match kind {
        RoutineKind::Function => ddl::RoutineKind::Function,
        RoutineKind::Procedure => ddl::RoutineKind::Procedure,
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{Engine, RoutineEntry, RoutineKind};

    use crate::commands::{commands, menu};
    use crate::goto::ObjectKind;

    fn kinds() -> [ObjectKind; 6] {
        [
            ObjectKind::Schema,
            ObjectKind::Table,
            ObjectKind::Partition {
                parent: "events".to_owned(),
            },
            ObjectKind::View,
            ObjectKind::MaterializedView,
            ObjectKind::Routine,
        ]
    }

    fn routine(kind: RoutineKind, arguments: &str) -> RoutineEntry {
        RoutineEntry {
            name: "orders".to_owned(),
            kind,
            arguments: arguments.to_owned(),
        }
    }

    /// The destructive commands of the kind's menu, each with the statement it confirms.
    fn confirmed(kind: &ObjectKind, entry: Option<&RoutineEntry>) -> Vec<String> {
        menu(kind)
            .concat()
            .into_iter()
            .filter(|command| command.is_destructive())
            .map(|command| {
                let action = command.object_action(kind, "sales", "orders", entry, "old_orders");
                let confirmation = action.map(|action| action.preview(Engine::Postgres));
                match confirmation {
                    Some(Ok(confirmation)) => {
                        format!("{}: {}", command.id(), confirmation.statement())
                    }
                    other => panic!("{} on {kind:?}: {other:?}", command.id()),
                }
            })
            .collect()
    }

    #[test]
    fn every_destructive_command_of_a_menu_is_confirmed_with_its_statement() {
        let table = [
            "rename: alter table sales.orders rename to old_orders",
            "truncate: truncate table sales.orders",
            "drop: drop table sales.orders",
        ];
        for kind in kinds() {
            let expected: &[&str] = match kind {
                ObjectKind::Table | ObjectKind::Partition { .. } => &table,
                ObjectKind::View => &[
                    "rename: alter view sales.orders rename to old_orders",
                    "drop: drop view sales.orders",
                ],
                ObjectKind::MaterializedView => &[
                    "rename: alter materialized view sales.orders rename to old_orders",
                    "drop: drop materialized view sales.orders",
                ],
                ObjectKind::Schema => &[
                    "rename: alter schema orders rename to old_orders",
                    "drop: drop schema orders",
                ],
                // Each signature has its own statements, checked below.
                ObjectKind::Routine => continue,
            };
            assert_eq!(confirmed(&kind, None), expected, "{kind:?}");
        }
        let routines = [
            (RoutineKind::Function, "integer", "function"),
            (RoutineKind::Function, "integer, text", "function"),
            (RoutineKind::Procedure, "IN n integer", "procedure"),
        ];
        for (kind, arguments, word) in routines {
            assert_eq!(
                confirmed(&ObjectKind::Routine, Some(&routine(kind, arguments))),
                [
                    format!("rename: alter {word} sales.orders({arguments}) rename to old_orders"),
                    format!("drop: drop {word} sales.orders({arguments})"),
                ]
            );
        }
    }

    #[test]
    fn a_routine_without_its_signature_has_no_action() {
        for command in commands() {
            let action = command.object_action(&ObjectKind::Routine, "s", "f", None, "g");
            assert!(action.is_none(), "{}", command.id());
        }
    }

    #[test]
    fn only_the_destructive_commands_of_a_kind_have_an_action() {
        let entry = routine(RoutineKind::Function, "");
        for kind in kinds() {
            for command in commands() {
                let action = command.object_action(&kind, "s", "t", Some(&entry), "u");
                assert_eq!(
                    action.is_some(),
                    command.is_destructive() && command.applies_to(&kind),
                    "{} on {kind:?}",
                    command.id()
                );
            }
        }
    }
}
