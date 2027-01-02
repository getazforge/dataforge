//! The main menu: every command under one of its titles.

use super::menu::by_group;
use super::{Command, Group, commands};

/// A menu of the menu bar.
#[derive(Debug)]
pub struct Menu {
    pub title: &'static str,
    /// Top to bottom; a separator goes between two.
    pub sections: Vec<Vec<&'static Command>>,
}

/// A title and its sections, each a list of command ids.
type Layout = (&'static str, &'static [&'static [&'static str]]);

/// The menus of the application's own commands and of those that navigate, left to right.
#[rustfmt::skip]
const APP_MENUS: [Layout; 6] = [
    ("File", &[
        &["new", "new_query_file"],
        &["data_sources", "move_to_folder", "settings", "close_project"],
        &["quit"],
    ]),
    ("Edit", &[
        &["undo", "redo", "cut", "copy", "paste"],
        &["find", "replace"],
        &["toggle_line_comment", "duplicate_line", "join_lines", "toggle_case"],
        &["complete", "reformat_code"],
        &["add_row", "clone_row", "delete_rows"],
        &["revert_selected", "preview_changes", "submit"],
        &["order_by_column", "add_to_order", "clear_order"],
        &["manage_columns"],
    ]),
    ("View", &[
        &["explorer", "files", "output"],
        &["sessions", "record_view", "value_panel"],
        &["split_right", "split_down", "move_to_other_pane"],
        &["save_layout_as", "save_layout_changes", "restore_layout", "layouts"],
    ]),
    ("Navigate", &[
        &["find_action", "find_object", "go_to_definition", "go_to_related", "go_to_row"],
        &["quick_documentation", "find_usages", "diagram", "full_text_search"],
        &["toggle_bookmark"],
    ]),
    ("Run", &[&["execute", "run_script", "explain", "explain_analyzed"]]),
    ("Help", &[&["about"]]),
];

/// The menu before Help: the commands on an object, in the groups of its context menu, but
/// those of the Navigate menu.
const OBJECT_MENU: &str = "Object";

/// The menus of the menu bar, left to right.
pub fn main_menu() -> Vec<Menu> {
    let find = |id: &&str| commands().iter().find(|command| command.id() == *id);
    let of_application = APP_MENUS.iter().map(|(title, sections)| Menu {
        title,
        sections: sections
            .iter()
            .map(|ids| ids.iter().filter_map(find).collect())
            .collect(),
    });
    let of_objects =
        Menu {
            title: OBJECT_MENU,
            sections: by_group(commands().iter().filter(|command| {
                !command.group().is_of_app() && command.group() != Group::Navigate
            })),
        };
    let mut menus: Vec<_> = of_application.collect();
    menus.insert(menus.len() - 1, of_objects);
    menus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{Keymap, fixed};

    #[test]
    fn the_menus_come_in_a_fixed_order() {
        let titles: Vec<_> = main_menu().iter().map(|menu| menu.title).collect();
        assert_eq!(
            titles,
            ["File", "Edit", "View", "Navigate", "Run", "Object", "Help"]
        );
    }

    #[test]
    fn the_tool_windows_are_a_submenu_of_view_on_their_digits() {
        let menus = main_menu();
        let view = menus.iter().find(|menu| menu.title == "View");
        let windows = &view.expect("there is a View menu").sections[0];
        let listed: Vec<_> = windows
            .iter()
            .map(|command| {
                let keys = command.shortcut(&Keymap::base());
                (command.title(), keys.map(|keys| keys.to_string()))
            })
            .collect();
        let held = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Alt"
        };
        let on = |title, digit| (title, Some(format!("{held}+{digit}")));
        assert_eq!(listed, [on("Explorer", 1), on("Files", 2), on("Output", 3)]);
        assert_eq!(windows[0].group().submenu(), Some("Tool windows"));
    }

    #[test]
    fn edit_starts_with_undo_and_the_clipboard_on_their_fixed_keys() {
        let menus = main_menu();
        let edit = menus.iter().find(|menu| menu.title == "Edit");
        let sections = &edit.expect("there is an Edit menu").sections;
        let listed: Vec<_> = sections[0]
            .iter()
            .map(|command| {
                let keys = command.shortcut(&Keymap::base());
                (command.title(), keys.map(|keys| keys.first))
            })
            .collect();
        assert_eq!(
            listed,
            [
                ("Undo", Some(fixed::UNDO)),
                ("Redo", Some(fixed::REDO)),
                ("Cut", Some(fixed::CUT)),
                ("Copy", Some(fixed::COPY)),
                ("Paste", Some(fixed::PASTE)),
            ]
        );
        assert_eq!(sections[1][0].title(), "Find");
    }

    #[test]
    fn every_command_is_in_the_menus_exactly_once() {
        let mut listed: Vec<_> = main_menu()
            .into_iter()
            .flat_map(|menu| menu.sections.into_iter().flatten())
            .map(Command::id)
            .collect();
        let mut registered: Vec<_> = commands().iter().map(Command::id).collect();
        listed.sort_unstable();
        registered.sort_unstable();
        assert_eq!(listed, registered);
    }
}
