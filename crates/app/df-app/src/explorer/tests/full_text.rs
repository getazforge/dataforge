//! The full-text search of a schema's tables.

use df_core::grid::full_text::{TextFound, TextHit};
use tokio::sync::oneshot::Sender;

use super::*;
use crate::grid::tests::page;

type Reply = Sender<Result<Option<TextFound>, CoreError>>;

fn searched(commands: &mut Commands) -> (String, String, bool, Reply) {
    let BrowseCommand::SearchText(query, schema, table, reply) = browse(commands) else {
        panic!("expected a search");
    };
    assert_eq!(schema, "s");
    (table, query.text, query.match_case, reply)
}

fn found() -> TextFound {
    TextFound {
        filter: "strpos(note, 'a') > 0".into(),
        hits: vec![TextHit {
            column: "note".into(),
            value: "a garden\nand more".into(),
        }],
        has_more: false,
    }
}

fn state(table: usize, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let state = window.try_find(("search-state", table))?;
        state.label().map(str::to_owned)
    })
}

fn open_search(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open(cx);
    // On a group, the search is of the schema it is in.
    click(format!("0{SEP}g{SEP}s{SEP}tables").into(), cx);
    cx.simulate_keystrokes("secondary-shift-f");
    cx.run_until_parked();
    cx.update(|window, cx| window.input("a", cx));
    (workspace, commands, cx)
}

#[gpui_kit::test]
fn the_tables_are_searched_in_turn_and_a_hit_opens_its_rows(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open_search(cx);
    press("search-case", cx);
    press("search-start", cx);

    let (table, text, match_case, reply) = searched(&mut commands);
    assert_eq!(
        (table.as_str(), text.as_str(), match_case),
        ("t", "a", true)
    );
    assert!(commands.try_recv().is_err(), "one at a time");
    reply.send(Ok(Some(found()))).expect("the dialog waits");
    cx.run_until_parked();
    // A view only repeats what its tables have.
    let (table, .., reply) = searched(&mut commands);
    assert_eq!(table, "m");
    let refused = CoreError::UnexpectedResult("refused".into());
    reply.send(Err(refused)).expect("the dialog waits");
    assert_eq!(state(0, cx).as_deref(), Some("1"));
    assert!(state(1, cx).is_some_and(|state| state.contains("refused")));

    cx.update(|window, cx| {
        let hit = window.find(("search-hit", 1usize));
        assert_eq!(hit.label(), Some("note: a garden"));
        window.click(("search-hit", 1usize), cx);
    });
    assert!(!dialog_open(cx));
    let BrowseCommand::OpenTable(schema, table, reply) = browse(&mut commands) else {
        panic!("expected the table");
    };
    assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
    let page = page(&["1"], false);
    reply.send(Ok(page)).expect("the grid waits");
    cx.run_until_parked();
    let BrowseCommand::ApplyFilter(filter, order, _) = browse(&mut commands) else {
        panic!("expected the filter");
    };
    assert_eq!((filter, order), (found().filter, String::new()));
    drop(workspace);
}

#[gpui_kit::test]
fn stop_and_closing_end_the_search(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_search(cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (.., reply) = searched(&mut commands);
    press("search-stop", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopSearch));
    assert!(reply.is_closed() || reply.send(Ok(None)).is_ok());
    cx.run_until_parked();
    assert!(commands.try_recv().is_err(), "no other table is searched");

    press("search-start", cx);
    let _answer = searched(&mut commands);
    cx.simulate_keystrokes("escape");
    assert!(!dialog_open(cx));
    assert!(matches!(browse(&mut commands), BrowseCommand::StopSearch));
}
