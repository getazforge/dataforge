//! Going from a cell to the rows a foreign key ties to it.

use df_core::CoreError;
use df_core::grid::Window as RowWindow;
use df_core::grid::related::Relation;
use df_driver_api::{Column, Engine, ForeignKey, ReferencingKey};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::commands::{GridCommand, Takes};
use super::edit_tests::{change, open_on, press, select};
use super::tests::{Commands, click, label, sent, shown, typed};
use crate::backend::{BrowseCommand, Page};

fn key(columns: &[&str], (schema, table): (&str, &str), referenced: &[&str]) -> ForeignKey {
    let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    ForeignKey {
        name: "key".into(),
        columns: owned(columns),
        referenced_schema: schema.into(),
        referenced_table: table.into(),
        referenced_columns: owned(referenced),
    }
}

/// `s.t (id, boss, region, code, note)`: `boss` is another row's `id`, and `region` and
/// `code` point to a row of another schema.
fn page() -> Page {
    let columns = [
        ("id", "int4"),
        ("boss", "int4"),
        ("region", "text"),
        ("code", "int4"),
        ("note", "text"),
    ];
    let columns = columns.map(|(name, type_name)| Column {
        name: name.into(),
        type_name: type_name.into(),
    });
    let row = |values: [Option<&str>; 5]| values.map(|v| v.map(str::to_owned)).to_vec();
    let mut page = Page::from(RowWindow {
        columns: columns.to_vec(),
        rows: vec![
            row([Some("7"), Some("1"), Some("it's"), Some("3"), Some("x")]),
            row([Some("8"), None, Some("north"), None, None]),
        ],
        first_row: 0,
        has_more: false,
    });
    page.related = [
        key(&["boss"], ("s", "t"), &["id"]),
        key(&["region", "code"], ("geo", "Stores"), &["Region", "code"]),
    ]
    .iter()
    .map(Relation::from)
    .collect();
    page
}

/// Two columns of `sales.orders` and the `boss` of `s.t` point to `s.t`.
fn referencing() -> Vec<Relation> {
    let from = |schema: &str, table: &str, column: &str| {
        Relation::from(ReferencingKey {
            schema: schema.into(),
            table: table.into(),
            key: key(&[column], ("s", "t"), &["id"]),
        })
    };
    vec![
        from("s", "t", "boss"),
        from("sales", "orders", "seller"),
        from("sales", "orders", "buyer"),
    ]
}

/// The grid of [`page`], told of what points to it.
fn open(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (panel, mut commands, cx) = open_on(Engine::Postgres, page(), cx);
    assert!(commands.next().is_none());
    let Some(BrowseCommand::Referencing(schema, table, reply)) = commands.referencing.pop() else {
        panic!("expected the tables that point to this one to be read");
    };
    assert_eq!((&*schema, &*table), ("s", "t"));
    reply.send(Ok(referencing())).expect("the grid waits");
    cx.run_until_parked();
    (panel, commands, cx)
}

/// Answers the table the grid opens and the filter it applies then, and returns both.
fn arrived(commands: &mut Commands, cx: &mut VisualTestContext) -> (String, String) {
    cx.run_until_parked();
    let BrowseCommand::OpenTable(schema, table, reply) = sent(commands) else {
        panic!("expected a table to be opened");
    };
    reply.send(Ok(page())).expect("the grid waits");
    (format!("{schema}.{table}"), filtered(commands, cx))
}

fn filtered(commands: &mut Commands, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    let BrowseCommand::ApplyFilter(filter, order, reply) = sent(commands) else {
        panic!("expected the filter to be applied");
    };
    assert_eq!(order, "");
    reply.send(Ok(page())).expect("the grid waits");
    cx.run_until_parked();
    filter
}

/// Whether the command can run on the selected cell.
fn enabled(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        Takes::of(window.focused(cx).as_ref(), window, cx).accept(GridCommand::GoToRelated)
    })
}

fn right_click(id: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn one_target_opens_filtered_in_its_schema(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    // Either column of a composite key.
    select(&panel, 0, 3, cx);
    press("secondary-shift-b", cx);
    let filter = "\"Region\" = 'it''s' and code = 3";
    let expected = ("geo.Stores".to_owned(), filter.to_owned());
    assert_eq!(arrived(&mut commands, cx), expected);
    assert_eq!(typed(&panel, cx).0, filter);
}

#[gpui_kit::test]
fn the_menu_goes_there_too(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    right_click("cell-0-1", cx);
    click("go-to-related", cx);
    let expected = ("s.t".to_owned(), "id = 1".to_owned());
    assert_eq!(arrived(&mut commands, cx), expected);
}

#[gpui_kit::test]
fn several_targets_are_chosen_from_with_the_keyboard(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    press("secondary-shift-b", cx);
    assert!(commands.next().is_none());
    let listed = ["related-0", "related-1", "related-2"].map(|id| label(id, cx).unwrap());
    assert_eq!(
        listed,
        [
            "s.t (boss)",
            "sales.orders (seller)",
            "sales.orders (buyer)"
        ]
    );

    // Leaving the list gives the cells the focus back.
    press("escape", cx);
    assert!(!shown("related-0", cx));
    press("secondary-shift-b", cx);
    press("down down enter", cx);
    let expected = ("sales.orders".to_owned(), "seller = 7".to_owned());
    assert_eq!(arrived(&mut commands, cx), expected);
}

#[gpui_kit::test]
fn the_menu_lists_several_targets_beside_it(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    right_click("cell-0-0", cx);
    // Over "Filter by", the last one.
    press("up up right", cx);
    click("related-2", cx);
    let expected = ("sales.orders".to_owned(), "buyer = 7".to_owned());
    assert_eq!(arrived(&mut commands, cx), expected);
}

#[gpui_kit::test]
fn a_cell_that_leads_nowhere_has_the_command_disabled(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    for (row, column, expected) in [
        (0, 0, true),
        (0, 1, true),
        (0, 2, true),
        (0, 4, false),
        (1, 1, false),
        // The other column of its key is NULL.
        (1, 2, false),
    ] {
        select(&panel, row, column, cx);
        assert_eq!(enabled(cx), expected, "{row} {column}");
    }
    press("secondary-shift-b", cx);
    right_click("cell-1-1", cx);
    click("go-to-related", cx);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn what_a_cell_points_to_does_not_wait_for_what_points_to_it(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open_on(Engine::Postgres, page(), cx);
    select(&panel, 0, 0, cx);
    assert!(!enabled(cx));
    assert!(commands.next().is_none());
    let Some(BrowseCommand::Referencing(.., reply)) = commands.referencing.pop() else {
        panic!("expected the tables that point to this one to be read");
    };
    let refused = CoreError::UnexpectedResult("permission denied".into());
    reply.send(Err(refused)).expect("the grid waits");
    assert!(!enabled(cx));
    select(&panel, 0, 1, cx);
    assert!(enabled(cx));
}

#[gpui_kit::test]
fn changes_are_asked_about_before_another_table_takes_the_grid(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 3, cx);
    change("4", 1, &mut commands, cx);
    select(&panel, 0, 3, cx);
    press("secondary-shift-b", cx);
    assert!(commands.next().is_none());
    click("switch-discard", cx);
    // By the value the cell shows.
    let filter = "\"Region\" = 'it''s' and code = 4";
    assert_eq!(arrived(&mut commands, cx).1, filter);
}

#[gpui_kit::test]
fn the_same_table_is_filtered_and_keeps_its_changes(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 4, cx);
    change("y", 1, &mut commands, cx);
    select(&panel, 0, 1, cx);
    press("secondary-shift-b", cx);
    assert!(!shown("switch-question", cx));
    assert_eq!(filtered(&mut commands, cx), "id = 1");
    assert_eq!(typed(&panel, cx).0, "id = 1");
}

#[gpui_kit::test]
fn a_collection_has_no_foreign_keys_to_read(cx: &mut TestAppContext) {
    let (_, mut commands, _) = open_on(Engine::MongoDb, page(), cx);
    assert!(commands.next().is_none());
    assert!(commands.referencing.is_empty());
}
