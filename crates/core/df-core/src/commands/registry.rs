use super::command::{Command, Group, Id, Kinds};
use super::destructive::Destructive;
use crate::keymap::fixed::{COPY, CUT, PASTE, REDO, UNDO};
use crate::keymap::{Action, Chord};

const TABLES: Kinds = Kinds::TABLE.and(Kinds::PARTITION);
/// The kinds that hold rows to read.
const RELATIONS: Kinds = TABLES.and(Kinds::VIEW).and(Kinds::MATERIALIZED_VIEW);
/// The kinds that live inside a schema, and so have a qualified name.
const IN_SCHEMA: Kinds = RELATIONS.and(Kinds::ROUTINE);
const EVERY_KIND: Kinds = IN_SCHEMA.and(Kinds::SCHEMA);
/// The kinds with rows to look through, their own or their tables'.
const SEARCHED: Kinds = RELATIONS.and(Kinds::SCHEMA);

const fn action(action: Action, title: &'static str, group: Group, kinds: Kinds) -> Command {
    Command::new(Id::Action(action), title, group, kinds)
}

const fn own(id: &'static str, title: &'static str, group: Group, kinds: Kinds) -> Command {
    Command::new(Id::Own(id), title, group, kinds)
}

/// A command on what has the focus, whose keys are the text's.
const fn edit(id: &'static str, keys: Chord, title: &'static str) -> Command {
    Command::new(Id::Fixed(id, keys), title, Group::App, Kinds::NONE)
}

/// A command that changes an existing object, confirmed before it runs.
const fn destructive(
    operation: Destructive,
    id: &'static str,
    title: &'static str,
    group: Group,
    kinds: Kinds,
) -> Command {
    let mut command = own(id, title, group, kinds);
    command.destructive = Some(operation);
    command
}

/// In menu order, with the commands of a group next to each other.
#[rustfmt::skip]
static COMMANDS: [Command; 76] = [
    action(Action::OpenData, "Open data", Group::Open, RELATIONS),
    own("new_query", "New query", Group::Open, EVERY_KIND),
    own("new_table", "New table", Group::Open, Kinds::SCHEMA),
    // A partition's columns are its parent's.
    action(Action::EditTable, "Edit table", Group::Open, Kinds::TABLE),
    own("copy_name", "Copy name", Group::Copy, EVERY_KIND),
    // A schema's name is already qualified.
    own("copy_qualified_name", "Copy qualified name", Group::Copy, IN_SCHEMA),
    action(Action::QuickDocumentation, "Quick documentation", Group::Navigate, IN_SCHEMA),
    action(Action::FindUsages, "Find usages", Group::Navigate, IN_SCHEMA),
    own("diagram", "Diagram", Group::Navigate, Kinds::SCHEMA),
    action(Action::FullTextSearch, "Full-text search", Group::Navigate, SEARCHED),
    action(Action::ToggleBookmark, "Bookmark", Group::Navigate, EVERY_KIND),
    own("generate_ddl", "Generate DDL", Group::GenerateSql, EVERY_KIND),
    own("export", "Export", Group::Transfer, RELATIONS),
    // Into a table, or a new one of a schema.
    own("import", "Import", Group::Transfer, TABLES.and(Kinds::SCHEMA)),
    own("copy_table", "Copy to…", Group::Transfer, TABLES),
    own("compare_data", "Compare data…", Group::Transfer, TABLES),
    own("dump", "Dump…", Group::Transfer, Kinds::SCHEMA),
    own("restore", "Restore…", Group::Transfer, Kinds::SCHEMA),
    own("compare_structure", "Compare structure…", Group::Transfer, Kinds::SCHEMA),
    action(Action::Refresh, "Refresh", Group::Change, EVERY_KIND),
    destructive(Destructive::Rename, "rename", "Rename", Group::Change, EVERY_KIND),
    destructive(Destructive::Truncate, "truncate", "Truncate", Group::Change, TABLES),
    destructive(Destructive::Drop, "drop", "Drop", Group::Drop, EVERY_KIND),
    action(Action::Execute, "Execute", Group::App, Kinds::NONE),
    own("run_script", "Run script", Group::App, Kinds::NONE),
    own("explain", "Explain", Group::App, Kinds::NONE),
    own("explain_analyzed", "Explain Analyzed", Group::App, Kinds::NONE),
    edit("undo", UNDO, "Undo"),
    edit("redo", REDO, "Redo"),
    edit("cut", CUT, "Cut"),
    edit("copy", COPY, "Copy"),
    edit("paste", PASTE, "Paste"),
    action(Action::Find, "Find", Group::App, Kinds::NONE),
    action(Action::Replace, "Replace", Group::App, Kinds::NONE),
    action(Action::Complete, "Complete code", Group::App, Kinds::NONE),
    action(Action::ReformatCode, "Reformat code", Group::App, Kinds::NONE),
    action(Action::New, "New", Group::App, Kinds::NONE),
    own("new_query_file", "New query file", Group::App, Kinds::NONE),
    own("sessions", "Sessions", Group::App, Kinds::NONE),
    action(Action::FindObject, "Find object", Group::App, Kinds::NONE),
    action(Action::GoToDefinition, "Go to definition", Group::App, Kinds::NONE),
    action(Action::FindAction, "Find action", Group::App, Kinds::NONE),
    action(Action::ToggleLineComment, "Comment with line comment", Group::App, Kinds::NONE),
    action(Action::DuplicateLine, "Duplicate line or selection", Group::App, Kinds::NONE),
    action(Action::JoinLines, "Join lines", Group::App, Kinds::NONE),
    action(Action::ToggleCase, "Toggle case", Group::App, Kinds::NONE),
    own("save_layout_as", "Save layout as…", Group::App, Kinds::NONE),
    own("save_layout_changes", "Save layout changes", Group::App, Kinds::NONE),
    own("restore_layout", "Restore current layout", Group::App, Kinds::NONE),
    own("layouts", "Layouts…", Group::App, Kinds::NONE),
    own("split_right", "Split right", Group::App, Kinds::NONE),
    own("split_down", "Split down", Group::App, Kinds::NONE),
    own("move_to_other_pane", "Move to the other pane", Group::App, Kinds::NONE),
    own("data_sources", "Data sources", Group::App, Kinds::NONE),
    action(Action::MoveToFolder, "Move to folder", Group::App, Kinds::NONE),
    action(Action::Settings, "Settings", Group::App, Kinds::NONE),
    own("close_project", "Close project", Group::App, Kinds::NONE),
    action(Action::Quit, "Quit", Group::App, Kinds::NONE),
    action(Action::AddRow, "Add row", Group::App, Kinds::NONE),
    action(Action::CloneRow, "Clone row", Group::App, Kinds::NONE),
    action(Action::DeleteRows, "Delete rows", Group::App, Kinds::NONE),
    action(Action::RevertSelected, "Revert selected", Group::App, Kinds::NONE),
    own("preview_changes", "Preview pending changes", Group::App, Kinds::NONE),
    action(Action::Submit, "Submit", Group::App, Kinds::NONE),
    action(Action::ManageColumns, "Manage columns", Group::App, Kinds::NONE),
    own("order_by_column", "Order by column", Group::App, Kinds::NONE),
    own("add_to_order", "Add column to order", Group::App, Kinds::NONE),
    own("clear_order", "Clear order", Group::App, Kinds::NONE),
    action(Action::RecordView, "Record view", Group::App, Kinds::NONE),
    action(Action::ValuePanel, "Value panel", Group::App, Kinds::NONE),
    action(Action::GoToRelated, "Go to related rows", Group::App, Kinds::NONE),
    action(Action::GoToRow, "Go to row…", Group::App, Kinds::NONE),
    own("about", "About DataForge", Group::App, Kinds::NONE),
    action(Action::Explorer, "Explorer", Group::ToolWindows, Kinds::NONE),
    action(Action::Files, "Files", Group::ToolWindows, Kinds::NONE),
    action(Action::Output, "Output", Group::ToolWindows, Kinds::NONE),
];

/// Every registered command.
pub fn commands() -> &'static [Command] {
    &COMMANDS
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_and_titles_are_unique() {
        let ids: HashSet<_> = commands().iter().map(Command::id).collect();
        let titles: HashSet<_> = commands().iter().map(Command::title).collect();
        assert_eq!(ids.len(), commands().len());
        assert_eq!(titles.len(), commands().len());
    }

    #[test]
    fn every_action_of_the_keymap_is_a_command() {
        for action in Action::ALL {
            assert!(
                commands().iter().any(|command| command.id() == action.id()),
                "{}",
                action.id()
            );
        }
    }
}
