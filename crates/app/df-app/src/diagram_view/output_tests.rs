//! The automatic layout, the way of the lines, reading the schema again and the export.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use df_core::diagram::{Described, Diagram};
use df_core::{CoreError, ObjectKind, Position};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px};

use super::geometry::{Layout, Shown, note_lines};
use super::parts_tests::open;
use super::routes::Line;
use super::svg;
use super::tests::{asked, card, cell, close, drag, draw, panels, shop, table};
use crate::explorer::tests::{label, press};
use crate::notifications;

fn laid(diagram: &Diagram) -> (Layout, Vec<Line>) {
    let layout = Layout::of(diagram, Shown::default());
    let lines = layout.lines(diagram);
    (layout, lines)
}

/// The cards a line goes through.
fn crossed(line: &Line, layout: &Layout) -> usize {
    let stretches = line.points.windows(2);
    let stretches = stretches.map(|ends| {
        let (from, to) = (ends[0].min(&ends[1]), ends[0].max(&ends[1]));
        assert!(from.x == to.x || from.y == to.y, "{line:?} is not straight");
        Bounds::from_corners(from, to)
    });
    let inside = |card: &Bounds<Pixels>| {
        let inside = card.inset(px(0.5));
        stretches.clone().any(|it| {
            it.left() < inside.right()
                && it.right() > inside.left()
                && it.top() < inside.bottom()
                && it.bottom() > inside.top()
        })
    };
    layout.cards().iter().filter(|card| inside(card)).count()
}

/// Two hundred tables, most with two keys.
fn large() -> Diagram {
    let names: Vec<String> = (0..200).map(|index| format!("t{index}")).collect();
    let tables = names.iter().enumerate().map(|(index, name)| {
        let to = [&*names[index / 3], &*names[index / 2]];
        table(name, if index % 10 == 0 { &[] } else { &to })
    });
    Diagram::from_tables("s", tables.collect())
}

#[test]
fn a_line_goes_around_the_cards_between_its_ends() {
    // `from` points to `to`, with the others around the straight way.
    let tables = ["a", "b", "c", "d", "e", "f", "g"].map(|name| table(name, &[]));
    let ends = vec![table("from", &["to"]), table("to", &[])];
    let mut diagram = Diagram::from_tables("s", ends.into_iter().chain(tables).collect());
    let others = [(1, 0), (1, 1), (1, 2), (2, 0), (2, 1), (2, 2), (3, 1)];
    for (name, (column, row)) in ["a", "b", "c", "d", "e", "f", "g"].into_iter().zip(others) {
        assert!(diagram.move_node(name, cell(column, row)));
    }
    let places = [
        (0, 0),
        (0, 1),
        (0, 2),
        (3, 0),
        (3, 2),
        (4, 0),
        (4, 1),
        (6, 4),
    ];
    for from in places {
        for to in places.into_iter().filter(|to| *to != from) {
            let at = |(column, row): (usize, usize)| -> Position { cell(column, row) };
            assert!(diagram.move_node("from", at(from)) && diagram.move_node("to", at(to)));
            let (layout, lines) = laid(&diagram);
            assert_eq!(lines.len(), 1);
            assert_eq!(crossed(&lines[0], &layout), 0, "{from:?} → {to:?}");
        }
    }
}

#[test]
fn no_line_of_a_large_diagram_goes_through_a_card() {
    let mut diagram = large();
    for arranged in [false, true] {
        if arranged {
            diagram.arrange();
        }
        let (layout, lines) = laid(&diagram);
        assert_eq!(lines.len(), diagram.edges().len());
        let crossed: usize = lines.iter().map(|line| crossed(line, &layout)).sum();
        assert_eq!(crossed, 0, "arranged: {arranged}");
    }
}

#[test]
fn the_lines_of_a_note_fit_in_it() {
    let long = "x".repeat(70);
    for (text, expected) in [
        ("", 0),
        ("one", 1),
        ("twelve of them and twenty others", 1),
        ("twelve of them and twenty others.", 2),
        (long.as_str(), 3),
    ] {
        let lines = note_lines(text);
        assert_eq!(lines.len(), expected, "{text}");
        assert!(lines.iter().all(|line| line.chars().count() <= 32));
    }
}

#[gpui_kit::test]
fn the_layout_button_moves_the_cards_and_closing_asks(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(shop(), cx);
    press("diagram-layout", cx);
    let [customers, orders] = [0, 1].map(|at| card(at, cx).expect("the whole is on screen"));
    assert!(orders.right() < customers.left(), "what points goes first");
    let panel = panels(&workspace, cx).remove(0);
    close(&panel, cx);
    assert!(label("pending-question", cx).is_some());
}

#[gpui_kit::test]
fn a_refresh_keeps_the_cards_where_they_are(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(shop(), cx);
    drag(1, (0., 150.), cx);
    let moved = card(1, cx);
    let panel = panels(&workspace, cx).remove(0);
    let cells = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, _| panel.diagram().expect("it was read").cells())
    };
    let before = cells(cx);
    press("diagram-refresh", cx);
    let (schema, reply) = asked(&mut commands, cx).expect("the schema is read again");
    assert_eq!(schema, "s");
    assert_eq!(card(1, cx), moved, "it is on screen meanwhile");
    let error = CoreError::ObjectNotFound("schema s".into());
    let why = error.to_string();
    reply.send(Err(error)).expect("the tab waits");
    assert_eq!(told(cx), ("s could not be read again".to_owned(), why));
    assert_eq!(card(1, cx), moved);

    press("diagram-refresh", cx);
    let (_, reply) = asked(&mut commands, cx).expect("it is read once more");
    let read = vec![
        table("customers", &[]),
        table("orders", &["customers"]),
        table("returns", &["orders"]),
    ];
    let read = Diagram::from_tables("s", read);
    reply.send(Ok(read)).expect("the tab waits");
    draw(cx);
    assert_eq!(cells(cx)[..2], before[..2]);
    let third = cx.update(|window, _| {
        let card = window.try_find(("diagram-card", 2_usize));
        card.and_then(|card| card.label().map(str::to_owned))
    });
    assert_eq!(third.as_deref(), Some("returns"));
}

/// The last notice, and its detail.
fn told(cx: &mut VisualTestContext) -> (String, String) {
    draw(cx);
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notice = log.read(cx).notices().last().expect("something is told");
        let detail = notice.detail.clone().unwrap_or_default();
        (notice.title.to_string(), detail.to_string())
    })
}

/// Exports to `chosen` and answers with what is told.
fn export(chosen: &std::path::Path, cx: &mut VisualTestContext) -> (String, String) {
    press("diagram-export", cx);
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(chosen.to_owned()));
    told(cx)
}

#[gpui_kit::test]
fn the_export_writes_every_card_line_and_note(cx: &mut TestAppContext) {
    let folder: PathBuf =
        std::env::temp_dir().join(format!("df-app-diagram-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let chosen = folder.join("shop.svg");
    std::fs::write(&chosen, "older").expect("the folder takes files");

    let view = Described {
        kind: ObjectKind::View,
        ..table("a<b> & \"c\"", &[])
    };
    let tables = vec![
        table("customers", &[]),
        table("orders", &["customers"]),
        view,
    ];
    let mut diagram = Diagram::from_tables("s", tables);
    diagram.add_note("Ask </svg> first", cell(3, 3));
    let (_, _commands, cx) = open(diagram, cx);

    let done = ("Exported shop.svg".to_owned(), String::new());
    assert_eq!(export(&chosen, cx), done);
    let read = || std::fs::read_to_string(&chosen).expect("it was written");
    let written = read();
    let count = |what: &str| written.matches(what).count();
    assert!(written.starts_with("<svg ") && written.ends_with("</svg>\n"));
    assert_eq!(count("<svg class=\"card"), 3);
    assert_eq!(count("<svg class=\"card view\""), 1);
    assert_eq!(count("<polyline class=\"line\""), 1);
    assert_eq!(count("<svg class=\"note\""), 1);
    assert_eq!(count(">customers_id → id<"), 1);
    assert_eq!(count(">a&lt;b&gt; &amp; \"c\"<"), 1);
    assert_eq!(count(">Ask &lt;/svg&gt; first<"), 1);
    // `id` of each table, and `note`, which is no key.
    assert_eq!((count(">id<"), count(">note<")), (3, 3));

    press("diagram-others", cx);
    assert_eq!(export(&chosen, cx), done);
    assert!(!read().contains(">note<") && read().contains(">id<"));
    let left = std::fs::read_dir(&folder).expect("the folder is there");
    assert_eq!(left.count(), 1, "nothing else is left");

    let (title, _) = export(&folder.join("missing").join("shop.svg"), cx);
    assert_eq!(title, "Export failed");
    std::fs::remove_dir_all(&folder).expect("the folder goes");
}

#[gpui_kit::test]
#[cfg_attr(debug_assertions, ignore = "timing needs a release build")]
fn two_hundred_tables_are_routed_and_exported_in_a_few_frames(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut diagram = large();
    diagram.arrange();
    let started = Instant::now();
    let (layout, lines) = laid(&diagram);
    let routed = started.elapsed();
    let text = cx.update(|cx| svg::drawing(&diagram, &layout, &lines, cx));
    let exported = started.elapsed();
    println!("{} lines in {routed:?}", lines.len());
    println!("with {} bytes of SVG in {exported:?}", text.len());
    assert!(routed < Duration::from_millis(16), "{routed:?}");
    assert!(exported < Duration::from_millis(50), "{exported:?}");
}
