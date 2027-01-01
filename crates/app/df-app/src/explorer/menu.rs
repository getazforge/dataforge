//! A node's context menu. An object has the registry's commands for its kind, in its order
//! and groups; those the app cannot run yet are disabled. A data source has its own.

use df_core::ObjectKind;
use df_core::commands::{self, Command};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::actions::Run;
use super::bookmarks::Target;
use super::dump::runs_on_database;
use super::folders::{self, Arranged, folder_path};
use super::model::{Kind, Node};
use super::source_changes;
use super::{
    Connection, DataSourcesRequested, DisconnectRequested, ExplorerPanel, NewQueryRequested,
};
use crate::backend::SourceKey;
use crate::popup::{self, menu_icon};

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

/// Fills `menu` with what the node `id` of the tree offers.
pub fn build(
    menu: PopupMenu,
    id: &str,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    // The explorer is gone only while the window closes.
    let Some(explorer) = panel.upgrade() else {
        return menu;
    };
    let explorer = explorer.read(cx);
    if let Some(node) = explorer.node(id).cloned() {
        return object_menu(menu, &node, panel, window, cx);
    }
    let tables = explorer.located(id);
    let tables = tables.and_then(|(root, id)| root.model.schema_of_tables(&id).cloned());
    if let Some(schema) = tables {
        let import = commands::commands()
            .iter()
            .filter(|command| Run::of(command) == Some(Run::Import));
        return import.fold(menu.min_w(popup::MENU_WIDTH), |menu, command| {
            menu.item(item(command, &schema, panel, cx))
        });
    }
    if let Some(source) = explorer.database(id) {
        let commands = commands::commands()
            .iter()
            .filter(|command| runs_on_database(command));
        return commands.fold(menu.min_w(popup::MENU_WIDTH), |menu, command| {
            let panel = panel.clone();
            menu.item(
                popup::command_item(command, cx).on_click(move |_, window, cx| {
                    // The explorer is gone only while the window closes.
                    let _ = panel.update(cx, |panel, cx| {
                        panel.run_on_database(command, source, window, cx);
                    });
                }),
            )
        });
    }
    if let Some(path) = folder_path(id) {
        return folders::folder_menu(menu, path, panel, window, cx);
    }
    let source = match explorer.bookmarked(id) {
        Some(target) => Some(target.source()),
        None => explorer.located(id).and_then(|(root, id)| {
            (root.model.kind(&id) == Kind::Source).then(|| root.backend.key())
        }),
    };
    match source.and_then(|key| explorer.root(key)) {
        Some(root) => {
            let (key, connection) = (root.backend.key(), root.connection);
            let target = Target::Source(key);
            let bookmarked = explorer.is_bookmarked(&target);
            let menu = source_changes::new_submenu(menu, panel, window, cx).separator();
            let menu = source_menu(menu, key, connection, panel).separator();
            let menu = source_changes::change_items(menu, key, panel, window, cx).separator();
            let bookmark = folders::item(
                "source-bookmark",
                "Bookmark",
                IconName::Bookmark,
                panel,
                move |this, _, cx| this.toggle_bookmark(&target, cx),
            );
            let what = Arranged::Source(key);
            let menu = folders::move_submenu(
                menu.item(bookmark.checked(bookmarked)),
                what,
                panel,
                window,
                cx,
            );
            source_changes::remove_item(menu.separator(), key, panel)
        }
        None => menu,
    }
}

/// What is done with a source from its menu.
#[derive(Clone, Copy)]
enum SourceAction {
    Connect,
    Disconnect,
    Refresh,
    NewConsole,
    Edit,
}

fn source_menu(
    menu: PopupMenu,
    key: SourceKey,
    connection: Connection,
    panel: &WeakEntity<ExplorerPanel>,
) -> PopupMenu {
    use SourceAction::{Connect, Disconnect, Edit, NewConsole, Refresh};
    let connected = matches!(connection, Connection::Opening | Connection::Open);
    let item = |id, title, icon, action| {
        let panel = panel.clone();
        popup::menu_item(id, title, Some(icon), None).on_click(move |_, _, cx| {
            // The explorer is gone only while the window closes.
            let _ = panel.update(cx, |panel, cx| panel.run_on_source(action, key, cx));
        })
    };
    menu.min_w(popup::MENU_WIDTH)
        .item(item("source-connect", "Connect", IconName::Plug, Connect).disabled(connected))
        .item(
            item(
                "source-disconnect",
                "Disconnect",
                IconName::Unplug,
                Disconnect,
            )
            .disabled(connection == Connection::Closed),
        )
        .item(item(
            "source-refresh",
            "Refresh",
            IconName::RefreshCw,
            Refresh,
        ))
        .separator()
        .item(item(
            "source-new-console",
            "New console",
            IconName::SquareTerminal,
            NewConsole,
        ))
        .item(item("source-edit", "Edit", IconName::Pencil, Edit))
}

impl ExplorerPanel {
    fn run_on_source(&mut self, action: SourceAction, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root(key) else {
            return;
        };
        let backend = root.backend.clone();
        match action {
            SourceAction::Connect | SourceAction::Refresh => self.refresh(key, cx),
            SourceAction::Disconnect => cx.emit(DisconnectRequested(key)),
            SourceAction::NewConsole => cx.emit(NewQueryRequested(backend)),
            SourceAction::Edit => cx.emit(DataSourcesRequested(backend.source_name())),
        }
    }
}

/// Fills `menu` with the commands of `node`.
fn object_menu(
    mut menu: PopupMenu,
    node: &Node,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu = menu.min_w(popup::MENU_WIDTH);
    for entry in entries(&node.kind) {
        menu = match entry {
            Entry::Separator => menu.separator(),
            Entry::Item(command) => menu.item(item(command, node, panel, cx)),
            Entry::Submenu(title, commands) => {
                let (node, panel) = (node.clone(), panel.clone());
                let icon = Some(menu_icon(Some(IconName::FileCode)));
                menu.submenu_with_icon(icon, title, window, cx, move |submenu, _, cx| {
                    commands.iter().fold(submenu, |submenu, command| {
                        submenu.item(item(command, &node, &panel, cx))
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
    cx: &App,
) -> PopupMenuItem {
    let explorer = panel.upgrade();
    let explorer = explorer.as_ref().map(|panel| panel.read(cx));
    let runnable = explorer.is_some_and(|explorer| explorer.accepts(command, node));
    let bookmarked = Run::of(command) == Some(Run::ToggleBookmark)
        && explorer.is_some_and(|explorer| explorer.is_bookmarked(&Target::Object(node.clone())));
    let (node, panel) = (node.clone(), panel.clone());
    popup::command_item(command, cx)
        .disabled(!runnable)
        .checked(bookmarked)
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
    use df_driver_api::Engine;

    use super::{Entry, entries};
    use crate::backend::SourceKey;
    use crate::explorer::Node;
    use crate::explorer::actions::{Run, can_run};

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

    #[test]
    fn only_a_schema_with_foreign_keys_has_a_diagram() {
        use Engine::{MariaDb, MongoDb, MySql, Postgres, Redis, SqlServer, Sqlite};
        let mut commands = commands::commands().iter();
        let diagram = commands.find(|command| command.id() == "diagram");
        let diagram = diagram.expect("the command is registered");
        let schema = Node {
            source: SourceKey::default(),
            schema: "s".into(),
            name: "s".into(),
            kind: ObjectKind::Schema,
            routine: None,
        };
        for engine in [Postgres, MySql, MariaDb, SqlServer, Sqlite] {
            assert!(can_run(diagram, &schema, engine), "{engine:?}");
        }
        for engine in [MongoDb, Redis] {
            assert!(!can_run(diagram, &schema, engine), "{engine:?}");
        }
    }
}
