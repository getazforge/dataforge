use std::fs;

use df_core::workspace::{LayoutStore, SavedLayout};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Role, TestAppContext, VisualTestContext};

use crate::backend::Backend;
use crate::explorer::tests::{click, dialog_open, label, press};
use crate::palette::tests::{command_enabled, run_command};
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open, open_in, shown};

const SAVE_AS: &str = "Save layout as…";
const SAVE_CHANGES: &str = "Save layout changes";
const RESTORE: &str = "Restore current layout";
const LAYOUTS: &str = "Layouts…";

impl Folder {
    fn window<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        open_in(Backend::disconnected(), Some(self.0.clone()), cx)
    }

    /// Every saved layout, the current one starred.
    fn layouts(&self) -> Vec<String> {
        let listed = LayoutStore::new(&self.0).list().unwrap();
        listed
            .into_iter()
            .map(|layout| format!("{}{}", layout.name, if layout.current { "*" } else { "" }))
            .collect()
    }
}

/// Types in the focused name field, replacing what is selected.
fn type_name(name: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.input(name, cx);
    });
    cx.run_until_parked();
}

fn save_as(name: &str, cx: &mut VisualTestContext) {
    run_command(SAVE_AS, cx);
    type_name(name, cx);
    press("layout-submit", cx);
}

/// Presses a button of a layout's row in the open list.
fn row(action: &str, name: &str, cx: &mut VisualTestContext) {
    click(format!("layout-{action}-{name}").into(), cx);
}

/// The rows of the open list, the current one starred.
fn listed(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::ListItem)
            .iter()
            .filter_map(|row| {
                let mark = if row.selected() == Some(true) {
                    "*"
                } else {
                    ""
                };
                row.label().map(|name| format!("{name}{mark}"))
            })
            .collect()
    })
}

#[gpui_kit::test]
fn a_saved_layout_brings_a_hidden_explorer_back(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-apply");
    let (_, cx) = folder.window(cx);
    assert!(!command_enabled(RESTORE, cx));

    save_as("wide", cx);
    assert!(!dialog_open(cx));
    assert_eq!(folder.layouts(), ["wide*"]);

    press("toggle-explorer", cx);
    press("toggle-output", cx);
    run_command(RESTORE, cx);
    assert_eq!(shown(cx), [true, true, true]);

    press("toggle-explorer", cx);
    run_command(LAYOUTS, cx);
    row("apply", "wide", cx);
    assert!(!dialog_open(cx));
    assert_eq!(shown(cx), [true, true, true]);
}

#[gpui_kit::test]
fn a_layout_brings_the_files_dock_back_and_one_from_before_it_leaves_it(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-files");
    let (_, cx) = folder.window(cx);
    let files_shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("files").is_some()
        })
    };
    press("stripe-files", cx);
    save_as("with files", cx);
    press("stripe-files", cx);
    assert!(!files_shown(cx));

    run_command(RESTORE, cx);
    assert!(files_shown(cx));

    let store = LayoutStore::new(&folder.0);
    let old = SavedLayout {
        right: None,
        ..store.restore("with files").unwrap()
    };
    store.save_changes("with files", old).unwrap();
    press("toggle-explorer", cx);
    run_command(RESTORE, cx);
    assert_eq!(shown(cx), [true, true, true]);
    assert!(files_shown(cx));
}

#[gpui_kit::test]
fn applying_a_layout_leaves_the_current_one_as_it_was(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-current");
    let (_, cx) = folder.window(cx);
    save_as("full", cx);
    press("toggle-explorer", cx);
    save_as("bare", cx);

    run_command(LAYOUTS, cx);
    assert_eq!(listed(cx), ["full", "bare*"]);
    row("apply", "full", cx);

    assert_eq!(shown(cx), [true, true, true]);
    assert_eq!(folder.layouts(), ["full", "bare*"]);
    run_command(RESTORE, cx);
    assert_eq!(shown(cx), [false, true, true]);
}

#[gpui_kit::test]
fn saving_changes_asks_for_a_name_only_when_none_is_current(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-changes");
    let (_, cx) = folder.window(cx);

    run_command(SAVE_CHANGES, cx);
    assert!(dialog_open(cx));
    type_name("mine", cx);
    // Enter submits the name.
    cx.simulate_keystrokes("enter");
    assert!(!dialog_open(cx));
    assert_eq!(folder.layouts(), ["mine*"]);

    press("toggle-output", cx);
    run_command(SAVE_CHANGES, cx);
    assert!(!dialog_open(cx));
    let saved = LayoutStore::new(&folder.0).restore("mine").unwrap();
    assert!(!saved.bottom.open);
}

#[gpui_kit::test]
fn a_taken_or_empty_name_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-duplicate");
    let (_, cx) = folder.window(cx);
    save_as("mine", cx);

    run_command(SAVE_AS, cx);
    press("layout-submit", cx);
    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("a layout needs a name")
    );
    type_name("mine", cx);
    // Typing clears the refusal of the name before.
    assert_eq!(label("layout-error", cx), None);
    press("layout-submit", cx);

    assert!(dialog_open(cx));
    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("there is already a layout named `mine`")
    );
    press("layout-cancel", cx);
    assert!(!dialog_open(cx));
    assert_eq!(folder.layouts(), ["mine*"]);
}

#[gpui_kit::test]
fn a_layout_is_renamed_and_deleted_from_the_list(cx: &mut TestAppContext) {
    let folder = Folder::new("layouts-manage");
    let (_, cx) = folder.window(cx);
    save_as("a", cx);
    save_as("b", cx);
    run_command(LAYOUTS, cx);

    row("rename", "a", cx);
    // The old name is selected, so typing replaces it.
    type_name("b", cx);
    press("layout-submit", cx);
    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("there is already a layout named `b`")
    );
    press("layout-cancel", cx);
    row("rename", "a", cx);
    type_name("c", cx);
    press("layout-submit", cx);
    assert_eq!(listed(cx), ["c", "b*"]);

    row("delete", "b", cx);
    press("layout-cancel", cx);
    assert_eq!(listed(cx), ["c", "b*"]);
    row("delete", "b", cx);
    press("layout-submit", cx);

    assert_eq!(listed(cx), ["c"]);
    assert_eq!(folder.layouts(), ["c"]);
    press("layout-close", cx);
    assert!(!dialog_open(cx));
    assert!(!command_enabled(RESTORE, cx));
}

#[gpui_kit::test]
fn a_damaged_file_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    const DAMAGED: &str = "{\"layouts\": [";
    let folder = Folder::new("layouts-app-damaged");
    fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("layouts.json");
    fs::write(&path, DAMAGED).unwrap();
    let (workspace, cx) = folder.window(cx);

    run_command(LAYOUTS, cx);
    assert!(label("layout-list-error", cx).is_some());
    press("layout-close", cx);

    save_as("mine", cx);
    assert!(label("layout-error", cx).is_some());
    press("layout-cancel", cx);

    press("toggle-output", cx);
    for command in [SAVE_CHANGES, RESTORE] {
        run_command(command, cx);
        assert!(!dialog_open(cx));
    }

    // Without a dialog, the Output panel says why, and opens to show it.
    assert_eq!(shown(cx), [true, true, true]);
    let logged = workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx).console().expect("a console");
        output.read(cx).log().entries().len()
    });
    assert_eq!(logged, 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), DAMAGED);
}

#[gpui_kit::test]
fn without_a_config_folder_the_layout_commands_are_disabled(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);

    for command in [SAVE_AS, SAVE_CHANGES, RESTORE, LAYOUTS] {
        assert!(!command_enabled(command, cx), "{command}");
    }
}
