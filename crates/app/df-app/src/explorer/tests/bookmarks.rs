//! The bookmarks above the data sources.

use super::folders::rows;
use super::*;

fn bookmark(position: usize) -> SharedString {
    format!("bookmark{SEP}{position}").into()
}

fn selected(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<SharedString> {
    workspace.read_with(cx, |workspace, cx| {
        let tree = workspace.explorer().read(cx).tree.read(cx);
        Some(tree.selected_item()?.id.clone())
    })
}

#[gpui_kit::test]
fn a_bookmark_opens_the_data_or_shows_the_object(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    choose(table_id(), "toggle_bookmark", cx);
    click(routine_id(0), cx);
    cx.simulate_keystrokes("f11");
    choose(format!("0{SEP}source").into(), "source-bookmark", cx);
    let shown = rows(&workspace, cx);
    assert_eq!(shown[..5], ["Bookmarks", " t", " f", " fixture", "fixture"]);

    click(bookmark(0), cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(schema, table, _) if schema == "s" && table == "t"
    ));
    click(bookmark(1), cx);
    assert_eq!(selected(&workspace, cx), Some(routine_id(0)));
    click(bookmark(2), cx);
    assert_eq!(
        selected(&workspace, cx),
        Some(format!("0{SEP}source").into())
    );

    // The same command removes it.
    choose(bookmark(0), "toggle_bookmark", cx);
    assert_eq!(rows(&workspace, cx)[..3], ["Bookmarks", " f", " fixture"]);
}

#[gpui_kit::test]
fn an_object_of_a_closed_source_is_shown_once_it_is_listed(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    choose(routine_id(1), "toggle_bookmark", cx);
    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    sources.update(cx, |sources, cx| {
        let key = sources.first().key();
        sources.disconnect(key, cx);
    });
    cx.run_until_parked();
    while commands.try_recv().is_ok() {}

    click(bookmark(0), cx);
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["s".into()])).expect("the panel waits");
    list_in_background(&mut commands, cx);

    assert_eq!(selected(&workspace, cx), Some(routine_id(1)));
}
