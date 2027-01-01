use df_core::diagram::{Described, Diagram};
use df_core::{CoreError, DiagramCloseOutcome, Position};
use df_driver_api::{ColumnInfo, ForeignKey, KeyInfo, TableDetails};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Entity, Modifiers, Pixels, ScrollDelta, TestAppContext, VisualTestContext, point, px,
    size,
};

use super::DiagramPanel;
use super::camera::Camera;
use super::geometry::{Layout, Shown};
use super::mouse::move_card;
use crate::backend::{BrowseCommand, Command};
use crate::explorer::tests::{
    Commands, choose, dialog_open, label, objects, open_listing, press, schema_id,
};
use crate::workspace::Workspace;

pub(super) type Reply = tokio::sync::oneshot::Sender<Result<Diagram, CoreError>>;

fn column(name: &str) -> ColumnInfo {
    ColumnInfo {
        name: name.to_owned(),
        type_name: "integer".to_owned(),
        nullable: true,
        enum_labels: Vec::new(),
    }
}

/// A table with the key `id` and a column `<table>_id` per table it points to.
pub(super) fn table(name: &str, points_to: &[&str]) -> Described {
    let pointing = |to: &str| format!("{to}_id");
    let mut columns = vec![column("id"), column("note")];
    columns.extend(points_to.iter().map(|to| column(&pointing(to))));
    let keys = points_to.iter().map(|to| ForeignKey {
        name: format!("{name}_{to}"),
        columns: vec![pointing(to)],
        referenced_schema: "s".to_owned(),
        referenced_table: (*to).to_owned(),
        referenced_columns: vec!["id".to_owned()],
    });
    let details = TableDetails {
        columns,
        foreign_keys: keys.collect(),
        keys: vec![KeyInfo {
            name: format!("{name}_pkey"),
            columns: vec!["id".to_owned()],
            primary: true,
        }],
        ..TableDetails::default()
    };
    Described::table(name, details)
}

/// Three tables on a grid of two columns, and a key of each kind: to a table at the left,
/// to one above, and to itself.
pub(super) fn shop() -> Diagram {
    let tables = vec![
        table("customers", &[]),
        table("orders", &["customers"]),
        table("staff", &["customers", "staff"]),
    ];
    Diagram::from_tables("s", tables)
}

pub(super) fn asked(
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> Option<(String, Reply)> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::Diagram(schema, reply)) => Some((schema, reply)),
        _ => None,
    })
}

pub(super) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

/// The window once the menu of the schema `s` has opened its diagram.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "diagram", cx);
    let (schema, reply) = asked(&mut commands, cx).expect("the schema is read");
    assert_eq!(schema, "s");
    reply.send(Ok(shop())).expect("the tab waits");
    draw(cx);
    (workspace, commands, cx)
}

pub(super) fn panels(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<Entity<DiagramPanel>> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| workspace.editors().read(cx).diagrams())
}

pub(super) fn card(index: usize, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    draw(cx);
    cx.update(|window, _| {
        let card = window.try_find(("diagram-card", index))?;
        Some(card.bounds())
    })
}

/// Drags a card by its title this far.
pub(super) fn drag(index: usize, by: (f32, f32), cx: &mut VisualTestContext) {
    let card = card(index, cx).expect("the card is on screen");
    let from = card.origin + point(px(20.), px(10.));
    cx.update(|window, cx| window.drag(from, from + point(px(by.0), px(by.1)), cx));
    draw(cx);
}

pub(super) fn close(panel: &Entity<DiagramPanel>, cx: &mut VisualTestContext) {
    let id = panel.entity_id();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-diagram", id), cx);
    });
    cx.run_until_parked();
}

pub(super) fn cell(column: usize, row: usize) -> Position {
    Position { column, row }
}

fn cells(diagram: &Diagram) -> Vec<Position> {
    diagram.nodes().iter().map(|node| node.position).collect()
}

fn percent(cx: &mut VisualTestContext) -> f32 {
    let panel = cx.update(|window, _| {
        let button = window.find("diagram-real-size");
        button.label().map(str::to_owned)
    });
    let percent = panel.expect("the button says the size");
    percent.trim_end_matches('%').parse().expect("a number")
}

#[gpui_kit::test]
fn the_menu_opens_one_tab_per_schema(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let first = panels(&workspace, cx);
    assert_eq!(first.len(), 1);
    let console = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).active_console().is_some()
    });
    assert!(!console, "the commands of a console act on none");

    press("new-console", cx);
    assert!(card(0, cx).is_none(), "the console covers it");
    choose(schema_id(), "diagram", cx);

    assert_eq!(panels(&workspace, cx), first);
    assert!(asked(&mut commands, cx).is_none(), "it is not read again");
    assert!(card(0, cx).is_some(), "its tab is shown");
}

#[gpui_kit::test]
fn a_card_per_table_and_a_named_line_per_key(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    let labels = |id: &'static str, cx: &mut VisualTestContext| -> Vec<String> {
        cx.update(|window, _| {
            let found = (0..10).filter_map(|index| window.try_find((id, index as usize)));
            found
                .filter_map(|one| one.label().map(str::to_owned))
                .collect()
        })
    };
    assert_eq!(labels("diagram-card", cx), ["customers", "orders", "staff"]);
    assert_eq!(
        labels("diagram-line", cx),
        ["customers_id → id", "customers_id → id", "staff_id → id"]
    );
}

#[gpui_kit::test]
fn a_failed_read_says_why_and_can_be_repeated(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "diagram", cx);
    assert_eq!(label("diagram-loading", cx).as_deref(), Some("Loading…"));
    let (_, reply) = asked(&mut commands, cx).expect("the schema is read");
    let error = CoreError::ObjectNotFound("schema s".into());
    let why = error.to_string();
    reply.send(Err(error)).expect("the tab waits");
    assert_eq!(label("diagram-error", cx), Some(why));

    press("diagram-retry", cx);
    let (_, reply) = asked(&mut commands, cx).expect("it is read again");
    reply.send(Ok(shop())).expect("the tab waits");
    assert!(card(0, cx).is_some());
}

#[gpui_kit::test]
fn closing_the_tab_ends_the_read(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    choose(schema_id(), "diagram", cx);
    let (_, reply) = asked(&mut commands, cx).expect("the schema is read");
    let panel = panels(&workspace, cx).remove(0);
    close(&panel, cx);
    assert!(panels(&workspace, cx).is_empty());
    assert!(reply.is_closed());
}

#[gpui_kit::test]
fn a_moved_diagram_asks_before_it_closes(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    let panel = panels(&workspace, cx).remove(0);
    let before = card(1, cx).expect("the card is drawn");

    // Released where it was: the card goes back to its cell.
    drag(1, (30., 20.), cx);
    assert_eq!(card(1, cx), Some(before));
    // One cell down, where there is no card.
    drag(1, (0., 150.), cx);
    let moved = card(1, cx).expect("the card is drawn");
    assert_eq!(moved.left(), before.left());
    assert!(moved.top() > before.bottom());

    close(&panel, cx);
    assert_eq!(
        label("pending-question", cx).as_deref(),
        Some("Discard unsaved layout changes?")
    );
    press("pending-cancel", cx);
    assert_eq!(card(1, cx), Some(moved), "it stays as it was");

    close(&panel, cx);
    press("pending-discard", cx);
    assert!(panels(&workspace, cx).is_empty());
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn closing_the_window_asks_about_a_moved_diagram(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    drag(1, (0., 150.), cx);
    press("new-console", cx);

    assert!(!cx.simulate_close(), "the window waits for the answer");
    assert!(card(1, cx).is_some(), "what is asked about is on screen");
    press("pending-discard", cx);
    assert!(panels(&workspace, cx).is_empty());
}

#[gpui_kit::test]
fn the_size_follows_the_buttons_the_keys_and_the_wheel(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    draw(cx);
    let full = card(0, cx).expect("the card is drawn").size.width;
    press("diagram-zoom-in", cx);
    assert_eq!(percent(cx), 125.);
    assert_eq!(card(0, cx).map(|card| card.size.width), Some(full * 1.25));
    press("diagram-zoom-out", cx);
    press("diagram-zoom-out", cx);
    assert_eq!(percent(cx), 80.);
    press("diagram-real-size", cx);
    assert_eq!(percent(cx), 100.);

    for (keys, size) in [
        ("secondary-+", 125.),
        ("secondary-=", 156.),
        ("secondary--", 125.),
        ("secondary-0", 100.),
    ] {
        cx.update(|window, cx| window.press(keys, cx));
        draw(cx);
        assert_eq!(percent(cx), size, "{keys}");
    }

    let before = card(0, cx).expect("the card is drawn");
    let wheel = ScrollDelta::Pixels(point(px(0.), px(-30.)));
    cx.update(|window, cx| window.scroll("diagram-canvas", wheel, cx));
    let after = card(0, cx).expect("the card is drawn");
    assert_eq!(after.top(), before.top() - px(30.));
    assert_eq!(after.size, before.size);

    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.simulate_modifiers_change(secondary);
    cx.update(|window, cx| window.scroll("diagram-canvas", wheel, cx));
    draw(cx);
    assert_eq!(percent(cx), 90.);
}

#[test]
fn a_card_goes_to_a_free_cell_or_changes_places() {
    let cases = [
        // `customers`, `orders` and `staff` open at (0, 0), (1, 0) and (0, 1).
        (cell(1, 1), [cell(1, 1), cell(1, 0), cell(0, 1)]),
        (cell(0, 1), [cell(0, 1), cell(1, 0), cell(0, 0)]),
        (cell(0, 0), [cell(0, 0), cell(1, 0), cell(0, 1)]),
    ];
    for (to, expected) in cases {
        let mut diagram = shop();
        move_card(&mut diagram, 0, to);
        assert_eq!(cells(&diagram), expected, "{to:?}");
        let moved = cells(&shop()) != expected;
        let closes = diagram.close(None) == DiagramCloseOutcome::Closed;
        assert_eq!(closes, !moved, "{to:?}");
    }
}

#[test]
fn a_cell_is_the_one_nearest_to_where_a_card_is() {
    let mut diagram = shop();
    // An empty row between two with cards.
    move_card(&mut diagram, 2, cell(3, 2));
    let layout = Layout::of(&diagram, Shown::default());
    for row in 0..6 {
        for column in 0..4 {
            let origin = layout.origin_of(cell(column, row));
            for near in [point(px(40.), px(30.)), point(px(-40.), px(-30.))] {
                assert_eq!(layout.cell_at(origin + near), cell(column, row));
            }
        }
    }
    let outside = point(px(-900.), px(-900.));
    assert_eq!(layout.cell_at(outside), cell(0, 0));
}

#[test]
fn the_cards_do_not_overlap_and_the_lines_touch_their_sides() {
    let diagram = shop();
    let layout = Layout::of(&diagram, Shown::default());
    let [customers, orders, staff] = layout.cards() else {
        panic!("three cards");
    };
    assert!(!customers.intersects(orders) && !customers.intersects(staff));
    let lines: Vec<_> = diagram
        .edges()
        .iter()
        .filter_map(|edge| layout.line(&diagram, edge))
        .collect();
    let sides: Vec<_> = lines.iter().map(|line| (line.from.x, line.to.x)).collect();
    assert_eq!(
        sides,
        [
            (orders.left(), customers.right()),
            (staff.right(), customers.right()),
            (staff.right(), staff.right()),
        ]
    );
    // Two keys of a table start at rows of their own, and so do their names.
    let [first, second] = [lines[1], lines[2]].map(|line| line.label.expect("it is named"));
    assert!(!first.intersects(&second));
}

#[test]
fn the_camera_keeps_the_point_it_zooms_around_and_fits_the_whole() {
    let mut camera = Camera::default();
    let pointer = point(px(200.), px(120.));
    let under = camera.in_diagram(pointer);
    camera.zoom_to(0.5, pointer);
    assert_eq!(camera.on_canvas(under), pointer);

    let canvas = size(px(800.), px(600.));
    let content = Bounds::new(point(px(50.), px(0.)), size(px(4000.), px(1000.)));
    camera.fit(content, canvas);
    let shown = camera.bounds_on_canvas(content);
    assert!(shown.left() > px(0.) && shown.right() < canvas.width);
    assert_eq!(shown.center(), point(px(400.), px(300.)));

    camera.fit(Bounds::new(content.origin, size(px(100.), px(80.))), canvas);
    assert_eq!(camera.zoom(), 1., "a small one is not enlarged");
}

#[test]
fn the_diagram_cannot_be_moved_out_of_sight() {
    let canvas = size(px(800.), px(600.));
    let content = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(200.)));
    let screen = Bounds::new(Default::default(), canvas);
    for by in [(-5000., 0.), (5000., 0.), (0., -5000.), (0., 5000.)] {
        let mut camera = Camera::default();
        camera.pan(point(px(by.0), px(by.1)), content, canvas);
        let shown = camera.bounds_on_canvas(content);
        assert!(shown.intersects(&screen), "{by:?}: {shown:?}");
    }
    let mut camera = Camera::default();
    let before = camera.on_canvas(content.origin);
    camera.pan(point(px(-30.), px(40.)), content, canvas);
    let moved = camera.on_canvas(content.origin) - before;
    assert_eq!(moved, point(px(-30.), px(40.)));
}
