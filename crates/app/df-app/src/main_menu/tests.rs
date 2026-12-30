use df_core::keymap::{Action, Keymap};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Role, SharedString, TestAppContext, VisualTestContext, px};

use crate::backend::BrowseCommand;
use crate::explorer::tests::{SEP, browse, click, dialog_open};
use crate::palette::tests::{chord, keys, open as open_listing, select_orders};
use crate::workspace::Workspace;
use crate::workspace::tests::{open, write};

const CONSOLE_ITEMS: [&str; 7] = [
    "Execute",
    "Find",
    "Replace",
    "Comment with line comment",
    "Duplicate line or selection",
    "Join lines",
    "Toggle case",
];

/// Opens the menu, from the menu button while the titles are out of sight.
pub(crate) fn open_menu(title: &str, cx: &mut VisualTestContext) {
    let id = SharedString::from(format!("menu-{title}"));
    cx.run_until_parked();
    let titles = cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id.clone()).is_some()
    });
    if titles {
        click(id, cx);
    } else {
        click("main-menu-button".into(), cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.hover(id, cx);
        });
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.render_frame(cx));
}

pub(super) fn choose(menu: &str, command: &'static str, cx: &mut VisualTestContext) {
    open_menu(menu, cx);
    click(command.into(), cx);
}

/// Whether the item of the open menu can be chosen.
fn enabled(title: &str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        let item = items.iter().find(|item| item.label() == Some(title));
        item.unwrap_or_else(|| panic!("{title} is in the menu"))
            .disabled()
            != Some(true)
    })
}

/// The shortcut drawn in the item of the command `id` of the open menu.
fn shown_chord(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let chord = window.within(id).try_find("chord")?;
        chord.label().map(str::to_owned)
    })
}

fn close_menu(cx: &mut VisualTestContext) {
    keys("escape", cx);
}

fn editor_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let editor = console.expect("a console").read(cx).editor();
        editor.read(cx).value().to_string()
    })
}

#[gpui_kit::test]
fn the_bar_lists_the_menus_in_order(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    open_menu("File", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let mut right = px(0.);
        for title in ["File", "Edit", "View", "Navigate", "Run", "Object", "Help"] {
            let button = window.find(gpui_kit::SharedString::from(format!("menu-{title}")));
            assert!(button.visible(), "{title}");
            assert!(button.bounds().left() >= right, "{title}");
            right = button.bounds().right();
        }
    });
}

#[gpui_kit::test]
fn an_item_shows_its_chord(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let settings = Keymap::base()
        .chord(Action::Settings)
        .expect("Settings has a chord")
        .to_string();

    open_menu("File", cx);

    assert_eq!(shown_chord("settings", cx), Some(settings));
}

#[gpui_kit::test]
fn choosing_settings_opens_its_tab_and_focuses_it(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);

    choose("File", "settings", cx);
    cx.run_until_parked();

    let tab = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).settings_tab().cloned()
    });
    let tab = tab.expect("the tab is open");
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(tab.focus_handle(cx).contains_focused(window, cx));
    });
}

#[gpui_kit::test]
fn a_console_item_runs_on_the_active_console(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, "select a\nfrom t", cx);

    choose("Edit", "toggle_line_comment", cx);
    cx.run_until_parked();
    assert_eq!(editor_text(&workspace, cx), "-- select a\nfrom t");

    // The console took the focus, so the next key is its own.
    keys("secondary-z", cx);
    assert_eq!(editor_text(&workspace, cx), "select a\nfrom t");
}

#[gpui_kit::test]
fn the_console_items_are_disabled_without_a_console(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", 1u64), cx);
    });
    cx.run_until_parked();

    for (menu, titles) in [("Run", &CONSOLE_ITEMS[..1]), ("Edit", &CONSOLE_ITEMS[1..])] {
        open_menu(menu, cx);
        for title in titles {
            assert!(!enabled(title, cx), "{title}");
        }
        close_menu(cx);
    }
}

#[gpui_kit::test]
fn an_object_item_follows_the_explorers_selection(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(cx);
    // A folder is not an object.
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    open_menu("Object", cx);
    for title in ["Open data", "Copy name", "Drop"] {
        assert!(!enabled(title, cx), "{title}");
    }
    close_menu(cx);

    // Selecting the table also opens its data.
    click(format!("0{SEP}t{SEP}sales{SEP}orders").into(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));
    choose("Object", "copy_name", cx);
    cx.run_until_parked();

    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("orders"));
    // The window keeps the focus, so its shortcuts still arrive.
    keys(&chord(Action::FindAction), cx);
    assert!(dialog_open(cx));
}

#[gpui_kit::test]
fn a_dialog_an_item_opens_gives_the_focus_back_when_it_closes(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(cx);
    select_orders(&mut commands, cx);

    choose("Object", "drop", cx);
    assert!(dialog_open(cx));
    keys("escape", cx);
    assert!(!dialog_open(cx));

    keys(&chord(Action::FindAction), cx);
    assert!(dialog_open(cx));
}
