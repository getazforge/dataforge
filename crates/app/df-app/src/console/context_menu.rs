//! The editor's context menu: what can be done with the selection, or with the statement
//! and the name under the caret, which a right-click moves first.

use df_core::commands;
use df_core::keymap::{Chord, Key};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::ConsolePanel;
use super::commands::{Available, ConsoleCommand};
use crate::popup::{self, after_menu, command_icon, menu_item};
use crate::preferences;
use crate::query_history::ShowQueryHistory;

/// What a selection changes in a command's title.
const ON_SELECTION: [(ConsoleCommand, &str); 2] = [
    (ConsoleCommand::Execute, "Execute selection"),
    (ConsoleCommand::Reformat, "Reformat selection"),
];

struct Builder {
    console: WeakEntity<ConsolePanel>,
    available: Available,
    selected: bool,
}

/// Fills `menu` for the console's editor as it is now.
pub(super) fn build(menu: PopupMenu, console: &WeakEntity<ConsolePanel>, cx: &App) -> PopupMenu {
    // The console is gone only while its tab closes.
    let Some(panel) = console.upgrade() else {
        return menu;
    };
    let panel = panel.read(cx);
    let builder = Builder {
        console: console.clone(),
        available: panel.available(cx),
        selected: !panel.editor.read(cx).selected_range().is_empty(),
    };
    builder.fill(menu.min_w(popup::MENU_WIDTH), cx)
}

impl Builder {
    fn fill(&self, menu: PopupMenu, cx: &App) -> PopupMenu {
        let selected = self.selected;
        let menu = self
            .commands(menu, &["execute", "run_script", "explain"], cx)
            .separator()
            .item(
                self.edit(
                    "cut",
                    "Cut",
                    IconName::Scissors,
                    Chord::ctrl(Key::Char('X')),
                    Cut,
                )
                .disabled(!selected),
            )
            .item(
                self.edit(
                    "copy",
                    "Copy",
                    IconName::Copy,
                    Chord::ctrl(Key::Char('C')),
                    Copy,
                )
                .disabled(!selected),
            )
            .item(self.edit(
                "paste",
                "Paste",
                IconName::Clipboard,
                Chord::ctrl(Key::Char('V')),
                Paste,
            ))
            .item(self.edit(
                "select-all",
                "Select all",
                None,
                Chord::ctrl(Key::Char('A')),
                SelectAll,
            ))
            .separator();
        let menu = self
            .commands(
                menu,
                &["go_to_definition", "quick_documentation", "find_usages"],
                cx,
            )
            .separator();
        let menu = self.commands(
            menu,
            &[
                "reformat_code",
                "toggle_line_comment",
                "duplicate_line",
                "join_lines",
            ],
            cx,
        );
        // A caret has no case to toggle.
        let menu = if selected {
            self.commands(menu, &["toggle_case"], cx)
        } else {
            menu
        };
        menu.separator().item(self.edit(
            "query-history",
            "Query history",
            None,
            Chord::ctrl_alt(Key::Char('E')),
            ShowQueryHistory,
        ))
    }

    /// An item for each of these commands of the registry.
    fn commands(&self, menu: PopupMenu, ids: &[&str], cx: &App) -> PopupMenu {
        let listed = commands::commands().iter();
        listed
            .filter(|command| ids.contains(&command.id()))
            .filter_map(|command| Some((command, ConsoleCommand::of(command)?)))
            .fold(menu, |menu, (command, runs)| {
                let mut on_selection = ON_SELECTION.iter();
                let title = on_selection
                    .find(|(on, _)| self.selected && *on == runs)
                    .map_or(command.title(), |(_, title)| title);
                let keys = command.shortcut(preferences::keymap(cx));
                let console = self.console.clone();
                let item = menu_item(command.id(), title, command_icon(command), keys)
                    .disabled(!self.available.accepts(runs))
                    .on_click(move |_, window, cx| {
                        let console = console.clone();
                        after_menu(window, cx, move |window, cx| {
                            // The console is gone only while its tab closes.
                            let _ = console
                                .update(cx, |console, cx| console.run_command(runs, window, cx));
                        });
                    });
                menu.item(item)
            })
    }

    /// An item that sends `action` to the editor.
    fn edit(
        &self,
        id: &'static str,
        title: &'static str,
        icon: impl Into<Option<IconName>>,
        chord: Chord,
        action: impl gpui_kit::Action + Clone,
    ) -> PopupMenuItem {
        let console = self.console.clone();
        menu_item(id, title, icon.into(), Some(chord.into())).on_click(move |_, window, cx| {
            let (console, action) = (console.clone(), action.clone());
            after_menu(window, cx, move |window, cx| {
                // The console is gone only while its tab closes.
                let _ = console.update(cx, |console, cx| {
                    console.editor.focus_handle(cx).focus(window, cx);
                });
                window.dispatch_action(Box::new(action), cx);
            });
        })
    }
}
