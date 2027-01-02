//! The console of a Redis data source.

use df_core::CoreError;
use df_driver_api::{Column, DriverError, Engine, ErrorKind, ExecOutcome, RowSet};
use gpui_kit::TestAppContext;
use gpui_kit::component::input::EditorState;
use gpui_kit::test::TestWindowExt;

use super::ToggleLineComment;
use super::reformat::Reformat;
use super::tests::sent;
use crate::backend::{Backend, KeyAt, QueryCommand};
use crate::output::View;
use crate::output::tests::{answer, on_screen, statement};
use crate::workspace::tests::{click, open_with, write};

#[gpui_kit::test]
fn run_sends_the_line_under_the_caret_as_it_is(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(Engine::Redis);
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, "EVAL \"return 1;\" 0;\nPING\n", cx);

    click("run", cx);

    let Some(QueryCommand::Run { sql, reply, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };
    assert_eq!(sql, "EVAL \"return 1;\" 0;");
    let set = RowSet {
        columns: vec![Column {
            name: "reply".into(),
            type_name: "integer".into(),
        }],
        rows: vec![vec![Some("0".into())]],
        has_more: false,
    };
    answer(reply, vec![statement(&sql, Ok(ExecOutcome::Rows(set)))], 0);
    let output = on_screen(&workspace, cx);
    output.read_with(cx, |output, _| {
        assert_eq!(output.view(), View::Result(0));
        assert_eq!(output.results().tabs()[0].rows.rows, [[Some("0".into())]]);
    });

    click("run", cx);
    let Some(QueryCommand::Run { sql, reply, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };
    let error = DriverError::new(ErrorKind::Server, "wrong number of arguments");
    let failed = statement(&sql, Err(CoreError::from(error)));
    answer(reply, vec![failed], 0);
    let output = on_screen(&workspace, cx);
    output.read_with(cx, |output, _| {
        assert_eq!(output.view(), View::Messages);
        let last = format!("{:?}", output.log().entries());
        assert!(last.contains("wrong number of arguments"), "{last}");
    });
}

#[gpui_kit::test]
fn there_is_no_plan_no_transaction_and_no_sql_editing(cx: &mut TestAppContext) {
    let (backend, _commands) = Backend::fake_on(Engine::Redis);
    let (workspace, cx) = open_with(backend, cx);
    write(&workspace, "select 1", cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("run").is_some());
        for id in [
            "explain",
            "explain-analyzed",
            "tx-mode",
            "commit",
            "rollback",
        ] {
            assert!(window.try_find(id).is_none(), "{id}");
        }
    });
    let console = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console is open").clone()
    });
    cx.update(|window, cx| {
        console.update(cx, |console, cx| {
            console.toggle_line_comment(&ToggleLineComment, window, cx);
            console.reformat(&Reformat, window, cx);
        });
    });
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    editor.read_with(cx, |editor: &EditorState, _| {
        assert_eq!(editor.value(), "select 1");
    });
}

#[gpui_kit::test]
fn an_opened_key_shows_until_a_run(cx: &mut TestAppContext) {
    let (backend, _commands) = Backend::fake_on(Engine::Redis);
    let (workspace, cx) = open_with(backend, cx);
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    let at = KeyAt {
        database: "0".into(),
        key: b"k".to_vec(),
    };
    output.update(cx, |output, cx| {
        output.open_key(Backend::disconnected(), at, cx)
    });
    assert!(output.read_with(cx, |output, _| output.key().is_some()));
    cx.run_until_parked();
    click("run", cx);
    cx.run_until_parked();
    assert!(output.read_with(cx, |output, _| output.key().is_none()));
}
