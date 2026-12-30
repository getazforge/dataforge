//! The documentation of an object: the card over its row and the dialog.

use std::time::Duration;

use tokio::sync::oneshot::Sender;

use super::*;
use crate::backend::Documentation;

/// The proposal's limit for a card whose content is kept.
const FROM_CACHE: Duration = Duration::from_millis(150);

fn hover(id: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.hover(id, cx);
    });
    cx.run_until_parked();
}

fn wait(time: Duration, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

fn asked(commands: &mut Commands) -> (String, Sender<Result<Documentation, CoreError>>) {
    let BrowseCommand::Document(request, reply) = browse(commands) else {
        panic!("expected the documentation");
    };
    (request.name, reply)
}

fn document() -> Documentation {
    Documentation {
        definition: "create table s.t (id int)".into(),
        rows: Some(1234.4),
    }
}

#[gpui_kit::test]
fn a_card_that_is_kept_shows_within_its_limit(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    hover(table_id(), cx);
    wait(FROM_CACHE, cx);
    assert!(commands.try_recv().is_err(), "passing over asks nothing");
    wait(Duration::from_secs(1), cx);
    let (name, reply) = asked(&mut commands);
    assert_eq!(name, "t");
    reply.send(Ok(document())).expect("the card waits");
    assert_eq!(
        label("document-definition", cx).as_deref(),
        Some("create table s.t (id int)")
    );
    assert_eq!(
        label("document-facts", cx).as_deref(),
        Some("table · fixture · ≈ 1,234 rows")
    );

    hover("explorer-refresh".into(), cx);
    wait(Duration::from_secs(1), cx);
    assert_eq!(label("document-definition", cx), None);
    hover(table_id(), cx);
    wait(FROM_CACHE, cx);
    assert!(label("document-definition", cx).is_some());
    assert!(commands.try_recv().is_err(), "it is kept");
}

#[gpui_kit::test]
fn the_dialog_reads_again_what_failed_or_was_listed_again(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click(routine_id(0), cx);

    cx.simulate_keystrokes("f1");
    let (name, reply) = asked(&mut commands);
    assert_eq!(name, "f");
    let gone = CoreError::UnexpectedResult("gone".into());
    reply.send(Err(gone)).expect("the dialog waits");
    assert_eq!(label("document-definition", cx), None);
    cx.simulate_keystrokes("escape");

    choose(routine_id(0), "quick_documentation", cx);
    let (_, reply) = asked(&mut commands);
    reply.send(Ok(document())).expect("the dialog waits");
    assert!(label("document-definition", cx).is_some());
    cx.simulate_keystrokes("escape");

    choose(routine_id(0), "refresh", cx);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects())).expect("the panel waits");
    choose(routine_id(0), "quick_documentation", cx);
    asked(&mut commands);
}

#[gpui_kit::test]
fn a_bookmarked_routine_is_read_with_its_arguments(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    choose(routine_id(0), "toggle_bookmark", cx);
    choose(format!("bookmark{SEP}0").into(), "quick_documentation", cx);
    let BrowseCommand::Document(request, _reply) = browse(&mut commands) else {
        panic!("expected the documentation");
    };
    assert!(request.routine.is_some());
}
