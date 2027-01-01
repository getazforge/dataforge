//! What the menu of a source in the explorer changes of what is saved.

use df_core::connection::SourceColor;
use df_core::ddl_source::{DdlMapping, DdlSource};
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestQueryExt;
use gpui_kit::{Pixels, Point, Role, Window};

use super::saved::{open_form_of_b, open_saved, port_of_b, retype, roots, store, tab};
use super::*;
use crate::data_sources::tests::{listed, sources_open, sources_window, type_text};
use crate::data_sources::{SourceChange, removal_question};
use crate::explorer::tests::{bundled_engines, open_menu};
use crate::source_label;

/// The item in the tree of the source `name`.
fn source(workspace: &Entity<Workspace>, name: &str, cx: &mut VisualTestContext) -> SharedString {
    let mut roots = roots(workspace, cx).into_iter();
    let (_, key) = roots.find(|(other, _)| other == name).expect("it is saved");
    root(&key)
}

fn names(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let roots = roots(workspace, cx).into_iter();
    roots.map(|(name, _)| name).collect()
}

/// What the open menus offer.
fn offered(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        let labels = items.iter().filter_map(|item| item.label());
        labels.map(str::to_owned).collect()
    })
}

/// Opens the submenu `title` of the source, and answers with what is in it.
fn open_submenu(source: SharedString, title: &str, cx: &mut VisualTestContext) -> Vec<String> {
    open_menu(source, cx);
    let before = offered(cx);
    hover(title, cx);
    let mut items = offered(cx);
    items.retain(|item| !before.contains(item));
    items
}

fn at(title: &str, window: &Window) -> Point<Pixels> {
    let items = window.find_all_by_role(Role::MenuItem);
    let item = items.iter().find(|item| item.label() == Some(title));
    item.expect("the menu has it").bounds().center()
}

fn hover(title: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.simulate_mouse_move(at(title, window), cx));
    cx.run_until_parked();
}

fn pick(title: &str, cx: &mut VisualTestContext) {
    let at = cx.update(|window, _| at(title, window));
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

fn color_of(folder: &Folder, name: &str) -> Option<SourceColor> {
    store(folder).label(name).expect("it is saved").color
}

fn asks(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn the_menu_of_a_source_has_its_items_in_order(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu");
    let (workspace, _, cx) = open_saved(&folder, &[tab("b", "")], cx);
    let a = source(&workspace, "a", cx);

    assert_eq!(open_submenu(a, "New", cx), bundled_engines());

    let shown = offered(cx);
    let shown: Vec<_> = shown
        .iter()
        .filter(|item| !bundled_engines().contains(item))
        .collect();
    assert_eq!(
        shown,
        [
            "New",
            "Connect",
            "Disconnect",
            "Refresh",
            "New console",
            "Edit",
            "Rename…",
            "Duplicate",
            "Color",
            "Bookmark",
            "Move",
            "Remove…"
        ]
    );
    pick("SQLite", cx);
    assert_eq!(listed(sources_window(cx)), ["a", "b", "c", "SQLite"]);
}

#[gpui_kit::test]
fn a_new_name_is_saved_at_once_and_one_that_is_taken_is_refused(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu-rename");
    let (workspace, _, cx) = open_saved(&folder, &[tab("b", "")], cx);
    let b = source(&workspace, "b", cx);

    choose(b.clone(), "source-rename", cx);
    for (typed, why) in [
        ("a", "there is already a connection called `a`"),
        (" ", "Name required"),
    ] {
        cx.simulate_keystrokes("secondary-a");
        type_text(typed, cx);
        cx.simulate_keystrokes("enter");
        assert_eq!(label("layout-error", cx).as_deref(), Some(why));
    }
    cx.simulate_keystrokes("secondary-a");
    type_text("z", cx);
    cx.simulate_keystrokes("enter");

    assert!(!asks(cx));
    assert!(store(&folder).load("b").is_err());
    assert!(store(&folder).load("z").is_ok());
    assert_eq!(names(&workspace, cx), ["a", "c", "z"]);
    assert_eq!(source(&workspace, "z", cx), b, "it is still the same one");
    assert_eq!(console_source(&workspace, cx), "z");
    assert!(!sources_open(cx));
}

#[gpui_kit::test]
fn a_color_is_ticked_and_goes_with_the_copy(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu-color");
    let (workspace, _, cx) = open_saved(&folder, &[tab("b", "")], cx);
    let a = source(&workspace, "a", cx);

    let colors = [
        "None", "Red", "Yellow", "Green", "Cyan", "Blue", "Purple", "Gray",
    ];
    assert_eq!(open_submenu(a.clone(), "Color", cx), colors);
    pick("Green", cx);
    assert_eq!(color_of(&folder, "a"), Some(SourceColor::Green));
    let shown = cx.update(|_, cx| source_label::of("a", cx).color);
    assert_eq!(shown, Some(SourceColor::Green));

    choose(a.clone(), "source-duplicate", cx);
    assert_eq!(names(&workspace, cx), ["a", "a [2]", "b", "c"]);
    assert_eq!(color_of(&folder, "a [2]"), Some(SourceColor::Green));

    open_submenu(a, "Color", cx);
    pick("None", cx);
    assert_eq!(color_of(&folder, "a"), None);
    assert_eq!(color_of(&folder, "a [2]"), Some(SourceColor::Green));
}

#[gpui_kit::test]
fn removing_asks_first_and_then_about_what_is_open(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu-remove");
    let (workspace, mut b, form, cx) = open_form_of_b(&folder, cx);
    form.simulate_keystrokes("escape");
    assert!(!sources_open(cx));
    begin(&mut b, cx);
    let node = source(&workspace, "b", cx);

    choose(node.clone(), "source-remove", cx);
    click("layout-cancel", cx);
    assert!(store(&folder).load("b").is_ok());

    choose(node.clone(), "source-remove", cx);
    click("layout-submit", cx);
    let question = label("pending-question", cx).expect("it asks");
    assert!(question.contains("has an open transaction"), "{question}");
    assert!(question.contains("s.t has pending changes"), "{question}");
    click("pending-cancel", cx);
    assert!(store(&folder).load("b").is_ok());

    choose(node, "source-remove", cx);
    click("layout-submit", cx);
    click("pending-discard", cx);
    assert!(store(&folder).load("b").is_err());
    assert_eq!(names(&workspace, cx), ["a", "c"]);
    assert_eq!(
        console_source(&workspace, cx),
        "b",
        "as the window leaves it"
    );
}

#[gpui_kit::test]
fn a_mapped_ddl_source_says_what_it_is_mapped_to(_: &mut TestAppContext) {
    let folder = Folder::new("source-menu-mapped");
    let saved = store(&folder);
    let mut ddl = profile("ddl", Engine::Postgres, 1, PasswordStorage::Never);
    ddl.profile.password = None;
    ddl.profile.ddl = Some(DdlSource {
        mappings: vec![DdlMapping {
            data_source: "a".into(),
            schema: "public".into(),
        }],
        ..DdlSource::default()
    });
    saved.save(&ddl, None).expect("the folder is writable");
    let sources = Sources::unserved(Some(saved));

    let asked = |name| removal_question(name, &sources).expect("they are read");
    assert_eq!(asked("ddl"), "Delete ddl? It is mapped to a (public).");
    assert_eq!(asked("a"), "Delete a?");
}

#[gpui_kit::test]
fn the_open_window_follows_and_is_asked_about_what_it_has_unsaved(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu-window");
    let (workspace, _b, form, cx) = open_form_of_b(&folder, cx);
    let a = source(&workspace, "a", cx);

    choose(a.clone(), "source-duplicate", cx);
    assert_eq!(listed(form), ["a", "b", "c", "a [2]"]);
    assert!(store(&folder).load("a [2]").is_ok());

    retype("source-port", "2", form);
    choose(a.clone(), "source-remove", cx);
    click("layout-submit", cx);
    assert!(store(&folder).load("a").is_ok(), "it waits for an answer");
    click("close-sources-cancel", form);
    assert!(store(&folder).load("a").is_ok());
    assert_eq!(port_of_b(&folder), 1);

    choose(a, "source-remove", cx);
    click("layout-submit", cx);
    click("close-sources-discard", form);
    assert!(store(&folder).load("a").is_err());
    assert_eq!(port_of_b(&folder), 1, "nothing else is written");
    assert_eq!(listed(form), ["b", "c", "a [2]"]);
    assert_eq!(names(&workspace, cx), ["a [2]", "b", "c"]);
}

#[gpui_kit::test]
fn changes_follow_one_another_and_the_windows_wait_for_them(cx: &mut TestAppContext) {
    let folder = Folder::new("source-menu-queue");
    let (workspace, _, cx) = open_saved(&folder, &[tab("b", "")], cx);
    let key = workspace.read_with(cx, |workspace, cx| {
        workspace.sources().read(cx).named("a").key()
    });
    let windows = workspace.read_with(cx, |workspace, _| workspace.windows().clone());

    cx.update(|window, cx| {
        windows.update(cx, |windows, cx| {
            let rename = SourceChange::Rename("z".into());
            let color = SourceChange::Color(Some(SourceColor::Red));
            for change in [rename, color] {
                windows.change_source(key, &change, window, cx);
            }
            windows.open_data_sources(cx);
        });
    });
    assert!(!cx.simulate_close(), "a change is being written");

    cx.run_until_parked();
    assert_eq!(color_of(&folder, "z"), Some(SourceColor::Red));
    assert!(cx.windows().is_empty(), "then it closes");
}
