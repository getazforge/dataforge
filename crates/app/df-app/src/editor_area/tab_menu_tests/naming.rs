//! Renaming and duplicating a console from its tab.

use std::fs;

use df_core::workspace::read_folder;
use gpui_kit::component::input::Position;

use super::*;
use crate::explorer::tests::label;
use crate::files::tests::{double_click, file};

const SOURCE: &str = "fixture";

/// Chooses the entry with this id from the tab's menu.
fn pick(tab: Button, entry: &'static str, cx: &mut VisualTestContext) {
    open_menu(tab, cx);
    press(entry, cx);
    settle(cx);
}

/// Types `name` in the dialog, over what it offers, and submits it.
fn submit(name: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(name);
    answer_dialog("layout-submit", cx);
}

fn rename(tab: Button, name: &str, cx: &mut VisualTestContext) {
    pick(tab, "rename-tab", cx);
    submit(name, cx);
    assert!(!dialog_open(cx), "renamed to {name}");
}

fn active_name(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).name().to_string()
    })
}

/// The text of a console and the name of its data source.
fn content(workspace: &Entity<Workspace>, number: u64, cx: &mut VisualTestContext) -> [String; 2] {
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let saved = editors.consoles[&number].saved(cx).tab;
        [saved.text, saved.data_source]
    })
}

#[gpui_kit::test]
fn a_renamed_console_keeps_its_name_in_both_panes_reopened_and_restarted(cx: &mut TestAppContext) {
    let folder = Folder::new("tab-rename");
    let start = || (Backend::disconnected(), Some(folder.0.clone()));
    let (backend, config) = start();
    let (workspace, visual) = open_in(backend, config, cx);
    press("new-console", visual);
    press("split-right", visual);

    // From the tab of the second view, then from the console's own.
    rename(("close-view", 2), " Report ", visual);
    assert_eq!(
        tabs(&workspace, visual),
        [vec!["Console 1", "Report"], vec!["Report"]]
    );
    rename(own(2), "Monthly report", visual);
    assert_eq!(
        tabs(&workspace, visual),
        [vec!["Console 1", "Monthly report"], vec!["Monthly report"]]
    );

    pick(("close-view", 2), "close-tab", visual);
    choose(2, CLOSE, visual);
    choose(1, REOPEN, visual);
    assert_eq!(tabs(&workspace, visual), [["Console 1", "Monthly report"]]);

    assert!(visual.simulate_close());
    let (backend, config) = start();
    let (workspace, visual) = open_in(backend, config, cx);
    assert_eq!(tabs(&workspace, visual), [["Console 1", "Monthly report"]]);
}

#[gpui_kit::test]
fn a_name_that_cannot_be_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("new-console", cx);
    pick(own(1), "rename-tab", cx);

    for (name, why) in [
        ("  ", "a name is needed"),
        ("a/b", "`a/b` cannot be a name"),
        ("Console 2", "`Console 2` already exists"),
    ] {
        submit(name, cx);
        assert_eq!(label("layout-error", cx).as_deref(), Some(why));
    }
    answer_dialog("layout-cancel", cx);
    assert_eq!(tabs(&workspace, cx), consoles(&[1, 2]));

    // A name the next console would have is free, and then that one takes another.
    rename(own(1), "Console 3", cx);
    press("new-console", cx);
    assert_eq!(
        tabs(&workspace, cx),
        [["Console 3", "Console 2", "Console 4"]]
    );
}

#[gpui_kit::test]
fn a_console_with_a_file_renames_the_file(cx: &mut TestAppContext) {
    let folder = Folder::new("tab-rename-file");
    let path = folder.query(SOURCE, "a.sql", "select 1;");
    folder.query(SOURCE, "b.sql", "");
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    press("stripe-files", cx);
    double_click(file(SOURCE, "a.sql"), cx);

    pick(own(2), "rename-tab", cx);
    submit("b", cx);
    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("`b.sql` already exists")
    );
    submit("c", cx);

    assert_eq!(tabs(&workspace, cx), [["Console 1", "c.sql"]]);
    assert!(!path.exists());
    let renamed = path.with_file_name("c.sql");
    assert_eq!(fs::read_to_string(&renamed).unwrap(), "select 1;");

    // A closed tab follows its file, renamed here in Files.
    choose(2, CLOSE, cx);
    cx.update(|window, cx| window.right_click(file(SOURCE, "c.sql"), cx));
    press("file-rename", cx);
    submit("d", cx);
    choose(1, REOPEN, cx);
    assert_eq!(tabs(&workspace, cx), [["Console 1", "d.sql"]]);
    workspace.read_with(cx, |workspace, cx| {
        let file = workspace.editors().read(cx).active_file();
        assert_eq!(file.map(|file| file.name()), Some("d.sql"));
    });
}

#[gpui_kit::test]
fn a_duplicate_opens_beside_its_console_without_its_session(cx: &mut TestAppContext) {
    let (first, _first_commands) = Backend::fake();
    let key = crate::backend::SourceKey::read("2").expect("a number");
    let (second, mut commands) = Backend::fake_as(key, "source 2", df_driver_api::Engine::Postgres);
    let (workspace, cx) = open_in(vec![first, second.clone()], None, cx);
    write(&workspace, "select 1;\nselect 2;", cx);
    cx.update(|window, cx| {
        let console = workspace.read(cx).editors().read(cx).active_console();
        console
            .expect("a console")
            .clone()
            .update(cx, |console, cx| {
                console.set_backend(second, cx);
                console.editor().update(cx, |editor, cx| {
                    editor.set_cursor_position(Position::new(0, 0), window, cx);
                });
            });
    });
    begin_transaction(&mut commands, cx);
    press("new-console", cx);
    press("new-console", cx);

    // Its tab is not the active one.
    pick(own(1), "duplicate-tab", cx);

    assert_eq!(tabs(&workspace, cx), consoles(&[1, 4, 2, 3]));
    assert_eq!(active_name(&workspace, cx), "Console 4");
    assert_eq!(
        content(&workspace, 4, cx),
        ["select 1;\nselect 2;", "source 2"]
    );
    assert!(sent(&mut commands, cx).is_empty());
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let state = |number| editors.consoles[&number].panel.read(cx).tx_state();
        assert_eq!(
            [state(1), state(4)],
            [TxState::InTransaction, TxState::Idle]
        );
    });

    // What is typed in the copy stays there.
    write(&workspace, "other", cx);
    assert_eq!(content(&workspace, 1, cx)[0], "select 1;\nselect 2;");
}

#[gpui_kit::test]
fn a_duplicate_opens_in_the_pane_of_the_tab_chosen(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("new-console", cx);
    press("split-right", cx);
    select(1, cx);

    // The second view's pane, while the user is in the other one.
    pick(("close-view", 2), "duplicate-tab", cx);
    let mut panes = consoles(&[1, 2]);
    panes.extend(consoles(&[2, 3]));
    assert_eq!(tabs(&workspace, cx), panes);

    pick(own(2), "duplicate-tab", cx);
    let mut panes = consoles(&[1, 2, 4]);
    panes.extend(consoles(&[2, 3]));
    assert_eq!(tabs(&workspace, cx), panes);
}

#[gpui_kit::test]
fn a_duplicate_of_a_file_edits_no_file(cx: &mut TestAppContext) {
    let folder = Folder::new("tab-duplicate-file");
    let path = folder.query(SOURCE, "a.sql", "select 1;");
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    press("stripe-files", cx);
    double_click(file(SOURCE, "a.sql"), cx);

    pick(own(2), "duplicate-tab", cx);
    assert_eq!(tabs(&workspace, cx), [["Console 1", "a.sql", "Console 3"]]);
    assert_eq!(content(&workspace, 3, cx)[0], "select 1;");

    write(&workspace, "other", cx);
    assert!(cx.simulate_close());
    assert_eq!(fs::read_to_string(&path).unwrap(), "select 1;");
}

#[gpui_kit::test]
fn a_file_of_an_attached_folder_is_not_renamed_from_its_tab(cx: &mut TestAppContext) {
    let folder = Folder::new("tab-rename-attached");
    let directory = folder.0.join("scripts");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("a.sql"), "").unwrap();
    let attached = read_folder(&directory).unwrap().files.remove(0);
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    cx.update(|window, cx| {
        let editors = workspace.read(cx).editors().clone();
        editors.update(cx, |editors, cx| editors.open_file(&attached, window, cx));
    });

    for (tab, offers_it) in [(1, true), (2, false)] {
        pick(own(tab), "rename-tab", cx);
        assert_eq!(dialog_open(cx), offers_it);
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}
