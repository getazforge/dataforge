//! The window while a diagram has the focus: on the data source of the diagram.

use gpui_kit::px;

use super::*;
use crate::diagram_view::DiagramPanel;
use crate::editor_area::PaneCommand;
use crate::editor_area::panes_tests::run;
use crate::palette::tests::run_command;
use crate::source_label;
use crate::workspace::event_tests::PRODUCTION;

/// What the window says of the source it is on.
#[derive(Debug, PartialEq)]
struct Shown {
    source: String,
    status: Option<String>,
    connection: Option<String>,
    framed: bool,
}

fn on(source: &str, connection: &str, framed: bool) -> Shown {
    Shown {
        source: source.to_owned(),
        status: Some(source.to_owned()),
        connection: Some(connection.to_owned()),
        framed,
    }
}

fn shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Shown {
    let connection = label("connection", cx);
    // The frame takes its width from what is inside it.
    let framed = cx.update(|window, _| window.find("status-bar").bounds().left() > px(0.));
    workspace.read_with(cx, |workspace, cx| Shown {
        source: workspace.editors().read(cx).source(cx).source_name(),
        status: (workspace.status_line().read(cx).data_source(cx)).map(|source| source.name),
        connection,
        framed,
    })
}

fn has_console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).active_console().is_some()
    })
}

/// Shows the diagram of the schema `s` of `south`, which is connected, and selects `north` in
/// the explorer.
fn show_diagram(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<DiagramPanel> {
    choose(node(SOUTH, &format!("s{SEP}s")), "diagram", cx);
    click(root(NORTH), cx);
    assert!(!has_console(workspace, cx));
    workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).diagrams().remove(0)
    })
}

fn mark_production(source: &str, cx: &mut VisualTestContext) {
    cx.update(|_, cx| source_label::set(source, PRODUCTION, cx));
}

#[gpui_kit::test]
fn the_window_is_on_the_source_of_the_diagram_until_it_closes(cx: &mut TestAppContext) {
    let (workspace, [_north, mut south], cx) = open(cx);
    click(root(SOUTH), cx);
    connect(&mut south, cx);
    let diagram = show_diagram(&workspace, cx);

    for (production, framed) in [("north", false), ("south", true)] {
        mark_production(production, cx);
        assert_eq!(shown(&workspace, cx), on("south", "Connected", framed));
    }

    click(("close-diagram", diagram.entity_id()), cx);
    assert!(has_console(&workspace, cx));
    assert_eq!(shown(&workspace, cx), on("north", "Connecting", false));
    mark_production("north", cx);
    assert_eq!(shown(&workspace, cx), on("north", "Connecting", true));
}

#[gpui_kit::test]
fn a_tab_uncovered_in_the_other_pane_leaves_the_window_on_the_diagram(cx: &mut TestAppContext) {
    let (workspace, [_north, mut south], cx) = open(cx);
    click(root(SOUTH), cx);
    connect(&mut south, cx);
    click(root(NORTH), cx);
    click("new-console", cx);
    run(PaneCommand::SplitRight, &workspace, cx);
    show_diagram(&workspace, cx);

    click(("close-console", 2_u64), cx);
    assert!(!has_console(&workspace, cx));
    assert_eq!(shown(&workspace, cx), on("south", "Connected", false));
}

#[gpui_kit::test]
fn what_is_new_from_a_diagram_is_on_its_source(cx: &mut TestAppContext) {
    let folder = Folder::new("new-from-diagram");
    let (north, _north) = Backend::fake_as(key(NORTH), "north", Engine::Postgres);
    let (south, mut asked_south) = Backend::fake_as(key(SOUTH), "south", Engine::MySql);
    let (workspace, cx) = open_in(vec![north, south], Some(folder.0.clone()), cx);
    click(root(SOUTH), cx);
    connect(&mut asked_south, cx);

    show_diagram(&workspace, cx);
    click("new-console", cx);
    assert_eq!(console_source(&workspace, cx), "south");

    show_diagram(&workspace, cx);
    run_command("New query file", cx);
    assert_eq!(console_source(&workspace, cx), "south");

    // The explorer's own "+" is for what is selected there.
    show_diagram(&workspace, cx);
    click("explorer-add", cx);
    type_in("Query file", cx);
    keys("enter", cx);
    assert_eq!(console_source(&workspace, cx), "north");
}
