//! What is done with a table, a console or the window goes to the source it is of, also
//! when that is not the first.

use std::path::PathBuf;
use std::time::Duration;

use df_core::StatementResult;
use df_core::commands::commands;
use df_driver_api::ExecOutcome;

use super::*;
use crate::data_sources::tests::type_text;
use crate::explorer::tests::{describe, sample};
use crate::table_designer::tests::designer_window;

/// A window with two sources that import, the second with `s.t` selected in the explorer.
fn open_on_south(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, [Commands; 2], &mut VisualTestContext) {
    let (north, mut asked_north) = Backend::fake_as(key(NORTH), "north", Engine::Postgres);
    let (south, mut asked_south) = Backend::fake_as(key(SOUTH), "south", Engine::Postgres);
    let (workspace, cx) = open_in(vec![north, south], None, cx);
    connect(&mut asked_north, cx);
    click(root(SOUTH), cx);
    connect(&mut asked_south, cx);
    click(node(SOUTH, &format!("s{SEP}s")), cx);
    click(node(SOUTH, &format!("g{SEP}s{SEP}tables")), cx);
    click(node(SOUTH, &format!("t{SEP}s{SEP}t")), cx);
    asked(&mut asked_south, cx);
    (workspace, [asked_north, asked_south], cx)
}

/// Runs the command `id` on the table selected in the explorer.
fn run_on_table(id: &str, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let command = commands().iter().find(|command| command.id() == id);
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer().clone());
    cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            let table = explorer.selected_node(cx).cloned();
            let table = table.expect("a table is selected");
            explorer.run_command(command.expect("it is registered"), &table, window, cx);
        });
    });
    cx.run_until_parked();
}

/// Answers the statement the active console runs as done.
fn done(sql: &str, reply: oneshot::Sender<Result<RunReport, CoreError>>) {
    let statement = StatementResult {
        sql: sql.to_owned(),
        span: 0..sql.len(),
        line: 1,
        outcome: Ok(ExecOutcome::Command { rows_affected: 0 }),
        started_at: UNIX_EPOCH,
        elapsed: Duration::ZERO,
        notices: Vec::new(),
    };
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: vec![statement],
            not_run: 0,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    let sent = reply.send(Ok(report));
    sent.expect("the console waits");
}

fn run_reply(asked: Vec<Command>) -> oneshot::Sender<Result<RunReport, CoreError>> {
    let run = asked.into_iter().find_map(|command| match command {
        Command::Query(QueryCommand::Run { reply, .. }) => Some(reply),
        _ => None,
    });
    run.expect("it runs there")
}

/// The schemas listed since the last call, answered as they were.
fn listed(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<String> {
    let mut schemas = Vec::new();
    for command in asked(commands, cx) {
        if let Command::Browse(BrowseCommand::Schema(schema, reply)) = command {
            reply.send(Ok(objects())).expect("the explorer waits");
            schemas.push(schema);
        }
    }
    cx.run_until_parked();
    schemas
}

#[gpui_kit::test]
fn a_table_is_exported_from_and_imported_into_its_own_source(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open_on_south(cx);

    run_on_table("export", &workspace, cx);
    let sent = asked(&mut south, cx);
    assert!(matches!(
        sent.as_slice(),
        [Command::Browse(BrowseCommand::SampleTable(..))]
    ));
    click("export-run", cx);
    let sent = asked(&mut south, cx);
    assert!(matches!(
        sent.as_slice(),
        [Command::Browse(BrowseCommand::Export(..))]
    ));

    run_on_table("import", &workspace, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("t.csv")]));
    describe(sample(&["id", "name"]), &mut south, cx);
    click("import-run", cx);
    let sent = asked(&mut south, cx);
    assert!(matches!(
        sent.as_slice(),
        [Command::Browse(BrowseCommand::Import(..))]
    ));
    assert!(asked(&mut north, cx).is_empty());
}

#[gpui_kit::test]
fn an_index_is_created_and_a_table_edited_on_its_own_source(cx: &mut TestAppContext) {
    let (_workspace, [mut north, mut south], cx) = open_on_south(cx);

    // The table has just opened, and the shortcut is still about the one in the tree.
    cx.simulate_keystrokes(&chord(Action::EditTable));
    let definition = asked(&mut south, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::TableDefinition(_, _, reply)) => Some(reply),
            _ => None,
        });
    let column = df_driver_api::ColumnDefinition {
        name: "id".into(),
        type_name: "integer".into(),
        ..Default::default()
    };
    let sent =
        definition
            .expect("the table is read there")
            .send(Ok(df_driver_api::TableDefinition {
                columns: vec![column],
                ..Default::default()
            }));
    sent.expect("the designer waits");

    // The "+" adds to the designer that is open on it.
    click("explorer-add", cx);
    type_text("index", cx);
    cx.simulate_keystrokes("enter");
    let designer = designer_window("t", cx);
    click(("designer-columns", 0_usize), designer);
    click("designer-create", designer);
    let created = asked(&mut south, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::RunScript(_, reply)) => Some(reply),
            _ => None,
        });
    let sent = created.expect("it is created there").send(Ok(()));
    sent.expect("the designer waits");
    assert_eq!(listed(&mut south, cx), ["s"]);
    assert!(asked(&mut north, cx).is_empty());
}

#[gpui_kit::test]
fn only_the_source_a_statement_changed_is_listed_again(cx: &mut TestAppContext) {
    const DDL: &str = "create table s.added (id int)";
    let (workspace, [mut north, mut south], cx) = open_on_south(cx);
    write(&workspace, DDL, cx);
    choose_source(1, cx);
    asked(&mut north, cx);

    click("run", cx);
    done(DDL, run_reply(asked(&mut south, cx)));
    assert_eq!(listed(&mut south, cx), ["s"]);
    assert!(asked(&mut north, cx).is_empty());

    // Also when the console has gone on with another source meanwhile.
    click("run", cx);
    let reply = run_reply(asked(&mut south, cx));
    choose_source(0, cx);
    asked(&mut north, cx);
    done(DDL, reply);
    assert_eq!(listed(&mut south, cx), ["s"]);
    assert!(listed(&mut north, cx).is_empty());
}

#[gpui_kit::test]
fn a_disconnected_source_is_not_connected_to_be_listed_again(cx: &mut TestAppContext) {
    const DDL: &str = "create table added (id int)";
    let (workspace, [_north, mut south], cx) = open_on_south(cx);
    write(&workspace, DDL, cx);
    choose_source(1, cx);
    click("run", cx);
    let reply = run_reply(asked(&mut south, cx));

    choose(root(SOUTH), "source-disconnect", cx);
    asked(&mut south, cx);
    done(DDL, reply);

    assert!(asked(&mut south, cx).is_empty());
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Closed));
}

#[gpui_kit::test]
fn stop_is_offered_by_the_console_that_runs_and_reaches_its_source(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open_on_south(cx);
    let stops = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("stop").disabled() != Some(true)
        })
    };
    write(&workspace, CHANGE, cx);
    choose_source(1, cx);
    asked(&mut north, cx);
    assert!(!stops(cx));

    click("run", cx);
    let _reply = run_reply(asked(&mut south, cx));
    assert!(stops(cx));
    click("stop", cx);
    let sent = asked(&mut south, cx);
    assert!(matches!(
        sent.as_slice(),
        [Command::Query(QueryCommand::Stop(1))]
    ));
    assert!(asked(&mut north, cx).is_empty());

    click(root(NORTH), cx);
    click("new-console", cx);
    assert!(!stops(cx));
}

#[gpui_kit::test]
fn quitting_asks_about_what_is_open_on_every_source(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    connect(&mut north, cx);
    write(&workspace, CHANGE, cx);
    begin(&mut north, cx);
    open_table(SOUTH, &mut south, cx);
    choose(root(SOUTH), "source-new-console", cx);
    write(&workspace, CHANGE, cx);
    begin(&mut south, cx);

    cx.simulate_keystrokes(&chord(Action::Quit));
    for (source, commands) in [("north", &mut north), ("south", &mut south)] {
        assert_eq!(
            label("close-question", cx),
            Some(format!("Open transaction on {source}"))
        );
        click("close-rollback", cx);
        let reply = asked(commands, cx)
            .into_iter()
            .find_map(|command| match command {
                Command::Query(QueryCommand::Transaction { reply, .. }) => Some(reply),
                _ => None,
            });
        let report = TxReport {
            state: TxState::Idle,
            error: None,
        };
        let sent = reply.expect("it is rolled back there").send(Ok(report));
        sent.expect("the console waits");
        cx.run_until_parked();
    }
    assert_eq!(
        label("pending-question", cx).as_deref(),
        Some("s.t has pending changes")
    );
    click("pending-discard", cx);
    cx.run_until_parked();
    assert!(cx.cx.windows().is_empty());
}

#[gpui_kit::test]
fn the_log_names_the_source_each_statement_was_sent_to(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    click("run", cx);
    let sent_north = run_reply(asked(&mut north, cx));
    choose_source(1, cx);
    click("run", cx);
    let sent_south = run_reply(asked(&mut south, cx));

    for reply in [sent_north, sent_south] {
        let refused = CoreError::UnexpectedResult("refused".into());
        reply.send(Err(refused)).expect("the console waits");
        cx.run_until_parked();
    }

    let sources = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.output().read(cx).console();
        let entries = console.expect("a console shows").read(cx).log().entries();
        let sources = entries.iter().map(|entry| entry.source.clone());
        sources.collect::<Vec<_>>()
    });
    assert_eq!(sources, ["north", "south"]);
}
