//! The buttons above the tree.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, px};

use super::{
    browse, click as press_node, objects, open, press, routine_id, schema_id, table_id, view_id,
};
use crate::backend::BrowseCommand;
use crate::data_sources::tests::sources_open;

fn shows(id: gpui_kit::SharedString, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

#[gpui_kit::test]
fn the_filter_narrows_the_tree_until_it_is_closed(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    assert!(shows(table_id(), cx) && shows(view_id(), cx));

    press("explorer-filter", cx);
    cx.update(|window, cx| window.input("view", cx));
    assert!(!shows(table_id(), cx));
    assert!(shows(view_id(), cx));

    press("explorer-filter", cx);
    assert!(!shows("explorer-filter-field".into(), cx));
    assert!(shows(table_id(), cx) && shows(view_id(), cx));
}

#[gpui_kit::test]
fn collapse_all_leaves_only_the_schemas(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    press("explorer-collapse", cx);

    assert!(shows(schema_id(), cx));
    assert!(!shows(table_id(), cx));
}

#[gpui_kit::test]
fn refresh_lists_the_selections_schema_and_everything_for_the_source(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    // The table's folder was opened last, so it is selected.
    press("explorer-refresh", cx);
    let BrowseCommand::Schema(schema, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    assert_eq!(schema, "s");
    reply.send(Ok(objects())).expect("the panel waits");
    cx.run_until_parked();
    assert!(commands.try_recv().is_err());

    for node in ["0\u{1f}source", "0\u{1f}database"] {
        press(node, cx);
        cx.simulate_keystrokes("secondary-f5");
        cx.run_until_parked();
        let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
            panic!("expected the schema list");
        };
        reply.send(Ok(vec!["s".into()])).expect("the panel waits");
        let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
            panic!("expected the schema's objects");
        };
        reply.send(Ok(objects())).expect("the panel waits");
        // The click closed it.
        press(node, cx);
        assert!(shows(table_id(), cx));
    }
}

fn enabled(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).disabled() != Some(true)
    })
}

#[gpui_kit::test]
fn the_buttons_follow_the_selection(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    assert!(!enabled("explorer-open-data", cx) && !enabled("explorer-ddl", cx));
    assert!(!enabled("explorer-locate", cx));

    press_node(schema_id(), cx);
    assert!(!enabled("explorer-open-data", cx) && enabled("explorer-ddl", cx));
    press("explorer-ddl", cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::GenerateDdl(..)
    ));
    press_node(schema_id(), cx);

    press_node(routine_id(0), cx);
    assert!(!enabled("explorer-open-data", cx) && !enabled("explorer-ddl", cx));

    press_node(view_id(), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(..)
    ));
    for open_data in ["button", "key"] {
        match open_data {
            "button" => press("explorer-open-data", cx),
            _ => cx.simulate_keystrokes("f4"),
        }
        cx.run_until_parked();
        assert!(matches!(
            browse(&mut commands),
            BrowseCommand::OpenTable(_, view, _) if view == "My View"
        ));
    }
}

#[gpui_kit::test]
fn locate_selects_the_open_table_again(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press_node(table_id(), cx);
    press("explorer-collapse", cx);
    press_node(schema_id(), cx);
    press_node(schema_id(), cx);
    assert!(!shows(table_id(), cx));

    press("explorer-locate", cx);

    assert!(shows(table_id(), cx));
    let selected = workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        explorer.selected_node(cx).map(|node| node.name.clone())
    });
    assert_eq!(selected.as_deref(), Some("t"));
}

#[gpui_kit::test]
fn expand_all_opens_what_is_listed_and_asks_for_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    press("explorer-collapse", cx);

    press("explorer-expand", cx);

    assert!(shows(table_id(), cx) && shows(view_id(), cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn new_query_and_data_source_properties_open(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);

    press("explorer-new-query", cx);
    let name = workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        editors.active_console().map(|c| c.read(cx).name())
    });
    assert_eq!(name.as_deref(), Some("Console 2"));

    press("explorer-data-source", cx);
    assert!(sources_open(cx));
}

const REFRESH: &str = if cfg!(target_os = "macos") {
    "Refresh (Cmd+F5)"
} else {
    "Refresh (Ctrl+F5)"
};

const BUTTONS: [(&str, &str); 10] = [
    ("explorer-add", "New (Alt+Insert)"),
    ("explorer-data-source", "Data source properties"),
    ("explorer-refresh", REFRESH),
    ("explorer-new-query", "New query"),
    ("explorer-open-data", "Open data (F4)"),
    ("explorer-ddl", "Generate DDL"),
    ("explorer-locate", "Locate open table"),
    ("explorer-expand", "Expand all"),
    ("explorer-collapse", "Collapse all"),
    ("explorer-filter", "Filter"),
];

#[gpui_kit::test]
fn every_button_has_a_tooltip_with_its_shortcut_and_fits_the_dock(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let dock = window.find("explorer").bounds();
        assert_eq!(dock.size.width.ceil(), px(320.));
        let top = window.find("explorer-add").bounds().top();
        for (id, tooltip) in BUTTONS {
            let button = window.find(id);
            assert_eq!(button.description(), Some(tooltip), "{id}");
            assert!(button.bounds().right() <= dock.right(), "{id}");
            assert_eq!(button.bounds().top(), top, "{id} is on the first row");
        }
    });
}
