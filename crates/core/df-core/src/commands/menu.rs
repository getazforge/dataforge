use super::{Command, commands};
use crate::goto::ObjectKind;

/// The commands of an object's context menu in menu order, one list per group.
pub fn menu(kind: &ObjectKind) -> Vec<Vec<&'static Command>> {
    by_group(commands().iter().filter(|command| command.applies_to(kind)))
}

/// One list for each run of commands of the same group.
pub(super) fn by_group(
    commands: impl Iterator<Item = &'static Command>,
) -> Vec<Vec<&'static Command>> {
    let commands: Vec<_> = commands.collect();
    commands
        .chunk_by(|a, b| a.group() == b.group())
        .map(<[_]>::to_vec)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each group as its ids, with groups split by `|`.
    fn ids(kind: &ObjectKind) -> String {
        let groups: Vec<String> = menu(kind)
            .iter()
            .map(|group| {
                let ids: Vec<_> = group.iter().map(|command| command.id()).collect();
                ids.join(" ")
            })
            .collect();
        groups.join(" | ")
    }

    #[test]
    fn each_kind_shows_only_its_commands() {
        let partition = ObjectKind::Partition {
            parent: "events".to_owned(),
        };
        let cases = [
            (
                ObjectKind::Table,
                "open_data new_query edit_table | copy_name copy_qualified_name \
                 | quick_documentation find_usages full_text_search toggle_bookmark | generate_ddl \
                 | export import copy_table compare_data | refresh rename truncate | drop",
            ),
            (
                partition,
                "open_data new_query | copy_name copy_qualified_name \
                 | quick_documentation find_usages full_text_search toggle_bookmark | generate_ddl \
                 | export import copy_table compare_data | refresh rename truncate | drop",
            ),
            (
                ObjectKind::View,
                "open_data new_query | copy_name copy_qualified_name \
                 | quick_documentation find_usages full_text_search toggle_bookmark | generate_ddl \
                 | export | refresh rename | drop",
            ),
            (
                ObjectKind::MaterializedView,
                "open_data new_query | copy_name copy_qualified_name \
                 | quick_documentation find_usages full_text_search toggle_bookmark | generate_ddl \
                 | export | refresh rename | drop",
            ),
            (
                ObjectKind::Routine,
                "new_query | copy_name copy_qualified_name \
                 | quick_documentation find_usages toggle_bookmark | generate_ddl | refresh rename | drop",
            ),
            (
                ObjectKind::Schema,
                "new_query new_table | copy_name | diagram full_text_search toggle_bookmark | generate_ddl | import dump restore compare_structure | refresh rename | drop",
            ),
        ];
        for (kind, expected) in cases {
            assert_eq!(ids(&kind), expected, "{kind:?}");
        }
    }
}
