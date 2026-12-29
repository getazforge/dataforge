//! Moving between the menus, with the mouse and with the keys.

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Role, SharedString, TestAppContext, VisualTestContext};

use super::tests::{choose, open_menu};
use crate::explorer::tests::{click, dialog_open};
use crate::palette::tests::{keys, open as open_listing, select_orders};
use crate::workspace::Workspace;
use crate::workspace::tests::{open, write};

/// An item of each menu, which no other has.
const FILE: &str = "settings";
const EDIT: &str = "toggle_line_comment";
const OBJECT: &str = "drop";
const HELP: &str = "about";

fn hover_title(title: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.hover(SharedString::from(format!("menu-{title}")), cx);
    });
    cx.run_until_parked();
}

/// How many menus are on screen, submenus included.
fn menus(cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_all_by_role(Role::Menu).len()
    })
}

fn shows(item: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(item).is_some()
    })
}

fn focus_console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    write(workspace, "select 1", cx);
    cx.update(|window, cx| {
        let console = workspace.read(cx).editors().read(cx).active_console();
        let handle = console.expect("a console").focus_handle(cx);
        handle.focus(window, cx);
    });
    assert!(console_focused(workspace, cx));
}

fn console_focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let console = workspace.read(cx).editors().read(cx).active_console();
        let handle = console.expect("a console").focus_handle(cx);
        handle.contains_focused(window, cx)
    })
}

/// Moves down the open menu until its submenu is drawn, and into it.
fn enter_submenu(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        keys("down", cx);
        if menus(cx) == 2 {
            keys("right", cx);
            return;
        }
    }
    panic!("the menu has a submenu");
}

#[gpui_kit::test]
fn the_menu_button_shows_the_titles_and_puts_them_away(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    focus_console(&workspace, cx);
    assert!(!shows("menu-File", cx));

    click("main-menu-button".into(), cx);
    assert!(shows("menu-File", cx));
    assert!(shows(FILE, cx));

    click("main-menu-button".into(), cx);
    assert!(!shows("menu-File", cx));
    assert_eq!(menus(cx), 0);
    assert!(console_focused(&workspace, cx));
}

#[gpui_kit::test]
fn hovering_another_title_opens_its_menu_in_place_of_the_open_one(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    open_menu("File", cx);

    hover_title("Edit", cx);

    assert_eq!(menus(cx), 1);
    assert!(shows(EDIT, cx));
    assert!(!shows(FILE, cx));
}

#[gpui_kit::test]
fn a_press_on_the_open_title_closes_its_menu(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    focus_console(&workspace, cx);
    open_menu("File", cx);

    // The pointer reaching the title opens its menu, and the press then closes it.
    open_menu("Edit", cx);

    assert_eq!(menus(cx), 0);
    assert!(console_focused(&workspace, cx));
}

#[gpui_kit::test]
fn the_arrows_move_between_menus_and_wrap(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    open_menu("File", cx);

    keys("right", cx);
    assert!(shows(EDIT, cx));
    keys("left", cx);
    assert!(shows(FILE, cx));
    keys("left", cx);
    assert!(shows(HELP, cx));
    keys("right", cx);
    assert!(shows(FILE, cx));
    assert_eq!(menus(cx), 1);
}

#[gpui_kit::test]
fn left_in_a_submenu_closes_only_the_submenu(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    open_menu("Object", cx);
    enter_submenu(cx);
    assert_eq!(menus(cx), 2);
    // Inside it, Right has nowhere to go.
    keys("right", cx);
    assert_eq!(menus(cx), 2);

    keys("left", cx);
    assert_eq!(menus(cx), 1);
    assert!(shows(OBJECT, cx));

    keys("left", cx);
    assert!(!shows(OBJECT, cx));
    assert_eq!(menus(cx), 1);
}

#[gpui_kit::test]
fn escape_gives_the_focus_back_to_the_console(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    focus_console(&workspace, cx);

    open_menu("File", cx);
    assert!(!console_focused(&workspace, cx));
    // Switching keeps what the first menu took the focus from.
    keys("right", cx);
    hover_title("View", cx);
    keys("escape", cx);

    assert_eq!(menus(cx), 0);
    assert!(console_focused(&workspace, cx));
}

#[gpui_kit::test]
fn a_press_outside_closes_the_menu(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    open_menu("File", cx);

    click("status-bar".into(), cx);

    assert_eq!(menus(cx), 0);
}

#[gpui_kit::test]
fn an_item_chosen_after_switching_menus_runs(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(cx);
    select_orders(&mut commands, cx);
    open_menu("File", cx);
    hover_title("Object", cx);

    click(OBJECT.into(), cx);
    assert!(dialog_open(cx));
    keys("escape", cx);
    assert!(!dialog_open(cx));

    // The focus is back where it was, so the window's shortcuts still arrive.
    choose("File", FILE, cx);
    assert!(!dialog_open(cx));
}
