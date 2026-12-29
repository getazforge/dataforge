//! The engine picker behind Data source in what the "+" opens.

use df_driver_api::Engine;
use gpui_kit::{TestAppContext, VisualTestContext};

use crate::backend::Backend;
use crate::data_sources::tests::{
    click, label, listed, name_is_focused, offered, shows, type_text,
};
use crate::workspace::tests::{Folder, open_in};

/// Opens the engine picker from the "+".
fn open_picker(cx: &mut VisualTestContext) {
    click("explorer-add", cx);
    type_text("data source", cx);
    cx.simulate_keystrokes("enter");
}

#[gpui_kit::test]
fn the_plus_searches_the_engines_and_enter_opens_the_form_of_the_first(cx: &mut TestAppContext) {
    let folder = Folder::new("plus-picks");
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);

    open_picker(cx);
    assert_eq!(
        offered(cx),
        [
            "PostgreSQL",
            "MySQL",
            "MariaDB",
            "SQLite",
            "SQL Server",
            "Redis"
        ]
    );
    type_text("lite", cx);
    assert_eq!(offered(cx), ["SQLite"]);
    cx.simulate_keystrokes("enter");

    assert_eq!(label("source-engine", cx), Some(Engine::Sqlite.to_string()));
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(listed(cx).len(), 1);
    assert!(name_is_focused(&workspace, cx));
}

#[gpui_kit::test]
fn arrows_move_and_escape_closes_the_picker_of_the_plus(cx: &mut TestAppContext) {
    let folder = Folder::new("plus-keys");
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    let before = cx.update(|window, cx| window.focused(cx));

    open_picker(cx);
    type_text("sql", cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(offered(cx), [""; 0]);
    assert!(before == cx.update(|window, cx| window.focused(cx)));
    assert!(!shows("data-sources", cx));

    // It starts over, without the last query.
    open_picker(cx);
    assert_eq!(offered(cx).len(), 6);
    cx.simulate_keystrokes("down enter");
    assert_eq!(label("source-engine", cx), Some(Engine::MySql.to_string()));
}
