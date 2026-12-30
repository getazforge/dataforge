//! The folders the data sources are arranged in, and moving what is in them.

use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileStore};
use df_driver_api::Engine;
use forge_secrets::MemoryStore;

use super::*;
use crate::backend::tests::profile;
use crate::backend::{SourceKey, Sources, profile_store};
use crate::explorer::folders::folder_id;
use crate::workspace::tests::{Folder, open_in};

fn store(folder: &Folder) -> ProfileStore {
    profile_store(&folder.0, Arc::new(MemoryStore::default()))
}

/// A window on the sources saved in the folder, with nothing behind them.
fn open_on<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let sources = Sources::unserved(Some(store(folder)));
    open_in(sources, Some(folder.0.clone()), cx)
}

/// [`open_on`] the sources `a`, `b` and `c`.
fn open_three<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let saved = store(folder);
    for name in ["a", "b", "c"] {
        let profile = profile(name, Engine::Postgres, 1, PasswordStorage::Session);
        saved.save(&profile, None).expect("the folder is writable");
    }
    open_on(folder, cx)
}

/// The rows of the tree, moved in by their depth, without what a source says while it
/// connects.
pub(super) fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let tree = workspace.explorer().read(cx).tree.read(cx);
        let entries = (0..).map_while(|ix| tree.entry(ix));
        entries
            .filter(|entry| entry.item().label != "connecting…")
            .map(|entry| format!("{}{}", " ".repeat(entry.depth()), entry.item().label))
            .collect()
    })
}

fn source(workspace: &Entity<Workspace>, name: &str, cx: &mut VisualTestContext) -> SharedString {
    let key: SourceKey = workspace.read_with(cx, |workspace, cx| {
        workspace.sources().read(cx).named(name).key()
    });
    format!("{key}{SEP}source").into()
}

fn drag(from: SharedString, to: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.drag_to(from, to, cx);
    });
    cx.run_until_parked();
}

/// Opens the submenu Move of the node.
fn open_move(node: SharedString, cx: &mut VisualTestContext) {
    open_menu(node, cx);
    cx.update(|window, cx| {
        let items = window.find_all_by_role(Role::MenuItem);
        let moves = items.iter().find(|item| item.label() == Some("Move"));
        let at = moves.expect("the node can be moved").bounds().center();
        window.simulate_mouse_move(at, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn type_and_enter(text: &str, cx: &mut VisualTestContext) {
    assert!(dialog_open(cx));
    cx.update(|window, cx| window.input(text, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_folder_made_by_moving_a_source_survives_a_rename_and_a_restart(cx: &mut TestAppContext) {
    let folder = Folder::new("folders");
    let (workspace, cx) = open_three(&folder, cx);

    click(source(&workspace, "b", cx), cx);
    cx.simulate_keystrokes("f6");
    type_and_enter("team/reports", cx);
    assert_eq!(
        rows(&workspace, cx),
        ["team", " reports", "  b", "a", "c"],
        "folders go above the sources"
    );

    choose(folder_id("team"), "folder-rename", cx);
    type_and_enter("crew", cx);
    let arranged = ["crew", " reports", "  b", "a", "c"];
    assert_eq!(rows(&workspace, cx), arranged);

    let mut again = cx.cx.clone();
    let (workspace, cx) = open_on(&folder, &mut again);
    assert_eq!(rows(&workspace, cx), arranged);
}

#[gpui_kit::test]
fn a_name_that_is_taken_is_refused_in_the_dialog(cx: &mut TestAppContext) {
    let folder = Folder::new("folders-taken");
    let (workspace, cx) = open_three(&folder, cx);
    click(source(&workspace, "a", cx), cx);
    cx.simulate_keystrokes("f6");
    type_and_enter("x", cx);
    choose(folder_id("x"), "folder-new", cx);
    type_and_enter("y", cx);
    assert_eq!(rows(&workspace, cx), ["x", " y", " a", "b", "c"]);
    click(source(&workspace, "b", cx), cx);
    cx.simulate_keystrokes("f6");
    type_and_enter("z", cx);

    choose(folder_id("z"), "folder-rename", cx);
    type_and_enter("x", cx);

    let error = label("layout-error", cx).expect("it says why");
    assert!(error.contains('x'), "{error}");
    assert!(dialog_open(cx));
}

#[gpui_kit::test]
fn dragging_moves_between_folders_and_changes_the_order(cx: &mut TestAppContext) {
    let folder = Folder::new("folders-drag");
    let (workspace, cx) = open_three(&folder, cx);
    let [a, b, c] = ["a", "b", "c"].map(|name| source(&workspace, name, cx));
    click(a.clone(), cx);
    cx.simulate_keystrokes("f6");
    type_and_enter("team", cx);
    assert_eq!(rows(&workspace, cx), ["team", " a", "b", "c"]);

    drag(c.clone(), folder_id("team"), cx);
    assert_eq!(rows(&workspace, cx), ["team", " a", " c", "b"]);
    // Onto a source: beside it, in its place.
    drag(b.clone(), a, cx);
    assert_eq!(rows(&workspace, cx), ["team", " b", " a", " c"]);
    // Below the rows is the top.
    drag(b, "explorer".into(), cx);
    assert_eq!(rows(&workspace, cx), ["team", " a", " c", "b"]);

    drag(c, "explorer".into(), cx);
    choose(folder_id("team"), "folder-delete", cx);
    assert_eq!(rows(&workspace, cx), ["b", "a", "c"], "in the order saved");
}

#[gpui_kit::test]
fn the_move_menu_changes_the_order_within_the_folder(cx: &mut TestAppContext) {
    let folder = Folder::new("folders-menu");
    let (workspace, cx) = open_three(&folder, cx);

    let node = source(&workspace, "a", cx);
    open_move(node.clone(), cx);
    press("move-down", cx);
    assert_eq!(rows(&workspace, cx), ["b", "a", "c"]);
    open_move(node, cx);
    press("move-up", cx);
    assert_eq!(rows(&workspace, cx), ["a", "b", "c"]);
}

#[gpui_kit::test]
fn a_filter_leaves_out_the_folders_without_a_source(cx: &mut TestAppContext) {
    let folder = Folder::new("folders-filter");
    let (workspace, cx) = open_three(&folder, cx);
    click(source(&workspace, "a", cx), cx);
    cx.simulate_keystrokes("f6");
    type_and_enter("full", cx);
    choose(folder_id("full"), "folder-new", cx);
    type_and_enter("empty", cx);
    // Its chevron and its name close it.
    click(folder_id("full"), cx);
    assert_eq!(rows(&workspace, cx), ["full", "b", "c"]);

    press("explorer-filter", cx);
    cx.update(|window, cx| window.input("t", cx));

    assert_eq!(rows(&workspace, cx)[..2], ["full", " a"]);
}
