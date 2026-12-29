//! An object's context menu: the registry's commands for its kind, in its order and
//! groups. The commands the app cannot run yet are disabled.

use df_core::commands::{self, Command};
use df_core::{Format, ObjectKind};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::ExplorerPanel;
use super::actions::{Run, can_run};
use super::model::Node;
use crate::popup::{self, menu_icon};
use crate::transfer;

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

/// Fills `menu` with the commands of `node`.
pub fn build(
    mut menu: PopupMenu,
    node: &Node,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    // The explorer is gone only while the window closes.
    let Some(engine) = panel.upgrade().map(|panel| panel.read(cx).engine()) else {
        return menu;
    };
    menu = menu.min_w(popup::MENU_WIDTH);
    for entry in entries(&node.kind) {
        menu = match entry {
            Entry::Separator => menu.separator(),
            Entry::Item(command)
                if Run::of(command) == Some(Run::Export) && can_run(command, node, engine) =>
            {
                let (node, panel) = (node.clone(), panel.clone());
                let icon = Some(menu_icon(popup::command_icon(command)));
                menu.submenu_with_icon(icon, command.title(), window, cx, move |submenu, _, cx| {
                    let formats = transfer::formats(engine, cx).into_iter();
                    formats.fold(submenu, |submenu, (name, format)| {
                        submenu.item(export_item(name, format, &node, &panel))
                    })
                })
            }
            Entry::Item(command) => menu.item(item(command, node, engine, panel)),
            Entry::Submenu(title, commands) => {
                let (node, panel) = (node.clone(), panel.clone());
                let icon = Some(menu_icon(Some(IconName::FileCode)));
                menu.submenu_with_icon(icon, title, window, cx, move |submenu, _, _| {
                    commands.iter().fold(submenu, |submenu, command| {
                        submenu.item(item(command, &node, engine, &panel))
                    })
                })
            }
        };
    }
    menu
}

fn export_item(
    name: SharedString,
    format: Format,
    node: &Node,
    panel: &WeakEntity<ExplorerPanel>,
) -> PopupMenuItem {
    let (node, panel) = (node.clone(), panel.clone());
    PopupMenuItem::new(name).on_click(move |_, _, cx| {
        // The explorer is gone only while the window closes.
        let _ = panel.update(cx, |panel, cx| panel.export(&node, format.clone(), cx));
    })
}

fn item(
    command: &'static Command,
    node: &Node,
    engine: Engine,
    panel: &WeakEntity<ExplorerPanel>,
) -> PopupMenuItem {
    let runnable = can_run(command, node, engine);
    let (node, panel) = (node.clone(), panel.clone());
    popup::command_item(command)
        .disabled(!runnable)
        .on_click(move |_, window, cx| {
            // The explorer is gone only while the window closes.
            let _ = panel.update(cx, |panel, cx| {
                panel.run_command(command, &node, window, cx);
            });
        })
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's prelude has a `test` attribute of its own.
    use df_core::ObjectKind;
    use df_core::commands;

    use super::{Entry, entries};
    use crate::explorer::actions::Run;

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
    fn the_app_runs_every_command_of_a_menu() {
        let missing: Vec<&str> = commands::commands()
            .iter()
            .filter(|command| kinds().iter().any(|kind| command.applies_to(kind)))
            .filter(|command| Run::of(command).is_none())
            .map(|command| command.id())
            .collect();
        assert_eq!(missing, [""; 0]);
    }
}
