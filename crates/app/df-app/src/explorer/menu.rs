//! An object's context menu: the registry's commands for its kind, in its order and
//! groups. The commands the app cannot run yet are disabled.

use df_core::ObjectKind;
use df_core::commands::{self, Command};
use df_core::keymap::{Action, Keymap};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;

#[derive(Debug)]
pub enum Entry {
    Separator,
    Item(&'static Command),
    Submenu(&'static str, Vec<&'static Command>),
}

/// The menu of an object of this kind, top to bottom.
pub fn entries(kind: &ObjectKind) -> Vec<Entry> {
    let mut entries = Vec::new();
    for group in commands::menu(kind) {
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        match group.first().and_then(|command| command.group().submenu()) {
            Some(title) => entries.push(Entry::Submenu(title, group)),
            None => entries.extend(group.into_iter().map(Entry::Item)),
        }
    }
    entries
}

/// What choosing a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    OpenData,
    NewQuery,
    CopyName,
    CopyQualifiedName,
    Refresh,
    /// Confirm the command's statement, then run it.
    Confirm,
}

impl Run {
    /// `None` for a command the app cannot run yet.
    pub fn of(command: &Command) -> Option<Self> {
        if command.is_destructive() {
            return Some(Self::Confirm);
        }
        let id = command.id();
        if id == Action::OpenData.id() {
            Some(Self::OpenData)
        } else if id == Action::Refresh.id() {
            Some(Self::Refresh)
        } else {
            match id {
                "new_query" => Some(Self::NewQuery),
                "copy_name" => Some(Self::CopyName),
                "copy_qualified_name" => Some(Self::CopyQualifiedName),
                _ => None,
            }
        }
    }
}

/// Fills `menu` with the commands of `node`.
pub fn build(
    mut menu: PopupMenu,
    node: &Node,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for entry in entries(&node.kind) {
        menu = match entry {
            Entry::Separator => menu.separator(),
            Entry::Item(command) => menu.item(item(command, node, panel)),
            Entry::Submenu(title, commands) => {
                let (node, panel) = (node.clone(), panel.clone());
                menu.submenu(title, window, cx, move |submenu, _, _| {
                    commands.iter().fold(submenu, |submenu, command| {
                        submenu.item(item(command, &node, &panel))
                    })
                })
            }
        };
    }
    menu
}

fn item(
    command: &'static Command,
    node: &Node,
    panel: &WeakEntity<ExplorerPanel>,
) -> PopupMenuItem {
    let chord = command
        .chord(&Keymap::base())
        .map(|chord| SharedString::from(chord.to_string()));
    let run = Run::of(command);
    let (node, panel) = (node.clone(), panel.clone());
    PopupMenuItem::element(move |_, cx| {
        h_flex()
            .id(command.id())
            .test_support()
            .flex_1()
            .gap_6()
            .justify_between()
            .child(command.title())
            .children(
                chord
                    .clone()
                    .map(|chord| div().text_color(cx.theme().muted_foreground).child(chord)),
            )
    })
    .accessibility_label(command.title())
    .disabled(run.is_none())
    .on_click(move |_, window, cx| {
        if let Some(run) = run {
            // The explorer is gone only while the window closes.
            let _ = panel.update(cx, |panel, cx| {
                panel.run(run, command, &node, window, cx);
            });
        }
    })
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's prelude has a `test` attribute of its own.
    use df_core::ObjectKind;
    use df_core::commands;

    use super::{Entry, Run, entries};

    fn kinds() -> [ObjectKind; 6] {
        [
            ObjectKind::Schema,
            ObjectKind::Table,
            ObjectKind::Partition {
                parent: "events".into(),
            },
            ObjectKind::View,
            ObjectKind::MaterializedView,
            ObjectKind::Routine,
        ]
    }

    /// The menu's command ids, with `|` for each separator.
    fn shown(kind: &ObjectKind) -> Vec<&'static str> {
        entries(kind)
            .iter()
            .flat_map(|entry| match entry {
                Entry::Separator => vec!["|"],
                Entry::Item(command) => vec![command.id()],
                Entry::Submenu(_, commands) => commands.iter().map(|c| c.id()).collect(),
            })
            .collect()
    }

    #[test]
    fn each_menu_is_the_registrys_with_a_separator_between_groups() {
        for kind in kinds() {
            let groups: Vec<Vec<&str>> = commands::menu(&kind)
                .iter()
                .map(|group| group.iter().map(|command| command.id()).collect())
                .collect();
            assert_eq!(shown(&kind), groups.join(&"|"), "{kind:?}");
        }
    }

    #[test]
    fn a_table_can_be_truncated_and_a_view_cannot() {
        assert!(shown(&ObjectKind::Table).contains(&"truncate"));
        assert!(!shown(&ObjectKind::View).contains(&"truncate"));
    }

    #[test]
    fn only_the_commands_the_app_lacks_are_disabled() {
        let mut disabled: Vec<&str> = commands::commands()
            .iter()
            .filter(|command| kinds().iter().any(|kind| command.applies_to(kind)))
            .filter(|command| Run::of(command).is_none())
            .map(|command| command.id())
            .collect();
        disabled.sort_unstable();
        assert_eq!(disabled, ["edit_table", "export", "generate_ddl", "import"]);
    }
}
