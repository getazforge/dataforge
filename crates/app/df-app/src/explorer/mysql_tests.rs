//! What the confirm dialog offers on MySQL, against PostgreSQL where the two differ.

use df_driver_api::Engine;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext, VisualTestContext};

use super::ExplorerPanel;
use super::tests::{
    Commands, SEP, browse, choose, click, dialog_open, label, objects, press, routine_id,
    schema_id, table_id,
};
use crate::backend::{Backend, BrowseCommand, Command, SourceKey, Sources, ToolJob};
use crate::output::OutputPanel;

/// A window with only an explorer of `engine`, which lists the schema `s` and its table.
/// The app has no MySQL data source, so the workspace cannot make one.
pub(crate) fn open(engine: Engine, cx: &mut TestAppContext) -> (Commands, &mut VisualTestContext) {
    open_group(engine, "tables", cx)
}

/// [`open`] where the explorer calls the tables `group`.
pub(super) fn open_group<'a>(
    engine: Engine,
    group: &str,
    cx: &'a mut TestAppContext,
) -> (Commands, &'a mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(engine);
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let sources = cx.new(|_| Sources::from(backend));
        let output = cx.new(|cx| OutputPanel::new(&sources, window, cx));
        let explorer = cx.new(|cx| ExplorerPanel::new(sources, output, window, cx));
        explorer.update(cx, |explorer, cx| explorer.touch(SourceKey::default(), cx));
        Root::new(explorer, window, cx)
    });
    cx.run_until_parked();
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["s".into()])).expect("the panel waits");
    click(schema_id(), cx);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects())).expect("the panel waits");
    click(format!("0{SEP}g{SEP}s{SEP}{group}").into(), cx);
    (commands, cx)
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

#[gpui_kit::test]
fn a_mysql_truncate_opens_runnable_without_a_box(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(Engine::MySql, cx);

    choose(table_id(), "truncate", cx);

    assert!(dialog_open(cx));
    assert!(!drawn("restart-identity", cx));
    assert!(!drawn("confirm-refusal", cx));
    assert!(!drawn("confirm-warning", cx));
    let shown = label("confirm-statement", cx).expect("the statement shows");
    assert_eq!(shown, "truncate table `s`.`t`");
    press("confirm-run", cx);
    let BrowseCommand::RunAction(confirmation, _) = browse(&mut commands) else {
        panic!("expected a statement to run");
    };
    assert_eq!(confirmation.statement(), shown);
}

#[gpui_kit::test]
fn a_mysql_table_drop_offers_no_cascade(cx: &mut TestAppContext) {
    let (_commands, cx) = open(Engine::MySql, cx);

    choose(table_id(), "drop", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table `s`.`t`")
    );
    assert!(!drawn("cascade", cx));
    assert!(!drawn("confirm-warning", cx));
}

#[gpui_kit::test]
fn a_mysql_database_drop_warns_of_what_goes_with_it(cx: &mut TestAppContext) {
    assert_database_drop_warns(Engine::MySql, cx);
}

#[gpui_kit::test]
fn a_mariadb_database_drop_warns_as_mysqls_does(cx: &mut TestAppContext) {
    assert_database_drop_warns(Engine::MariaDb, cx);
}

fn assert_database_drop_warns(engine: Engine, cx: &mut TestAppContext) {
    let (_commands, cx) = open(engine, cx);

    choose(schema_id(), "drop", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop database `s`")
    );
    assert_eq!(
        label("confirm-warning", cx).as_deref(),
        Some("Drops all its tables, views and data.")
    );
    assert!(!drawn("cascade", cx));
}

#[gpui_kit::test]
fn a_postgres_schema_drop_offers_cascade_and_warns_of_nothing(cx: &mut TestAppContext) {
    let (_commands, cx) = open(Engine::Postgres, cx);

    choose(schema_id(), "drop", cx);

    assert!(drawn("cascade", cx));
    assert!(!drawn("confirm-warning", cx));
}

#[gpui_kit::test]
fn a_mysql_routine_is_dropped_without_cascade_and_not_renamed(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(Engine::MySql, cx);
    click(format!("0{SEP}g{SEP}s{SEP}routines").into(), cx);

    choose(routine_id(0), "rename", cx);
    assert!(!dialog_open(cx));
    cx.simulate_keystrokes("escape");

    choose(routine_id(0), "drop", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop function `s`.`f`")
    );
    assert!(!drawn("cascade", cx));
    press("confirm-cancel", cx);

    choose(routine_id(1), "drop", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop procedure `s`.`p`")
    );
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn a_mysql_script_is_restored_into_the_database_of_the_menu(cx: &mut TestAppContext) {
    assert_restores_into_its_database(Engine::MySql, cx);
}

#[gpui_kit::test]
fn a_mariadb_script_is_restored_as_mysqls_is(cx: &mut TestAppContext) {
    assert_restores_into_its_database(Engine::MariaDb, cx);
}

fn assert_restores_into_its_database(engine: Engine, cx: &mut TestAppContext) {
    let (mut commands, cx) = open(engine, cx);
    choose(schema_id(), "restore", cx);
    assert!(!drawn("restore-format", cx) && !drawn("restore-single-transaction", cx));
    let mut asked = None;
    while let Ok(command) = commands.try_recv() {
        if let Command::Browse(BrowseCommand::ToolCommand(ToolJob::Restore(options), _)) = command {
            asked = Some(options);
        }
    }
    assert_eq!(asked.expect("the command line is asked for").database, "s");
}
