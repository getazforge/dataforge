//! Notices, a lost connection, the first data source and the window without tabs.

use std::sync::Arc;

use df_core::CoreError;
use df_core::connection::{Environment, PasswordStorage, SourceColor, SourceLabel};
use df_driver_api::{DriverError, Engine, ErrorKind};
use forge_secrets::MemoryStore;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::Workspace;
use super::tests::{Folder, SCRIPT, open, open_in, open_with, write};
use crate::backend::tests::profile;
use crate::backend::{
    Backend, BrowseCommand, Command, NO_SOURCE, PasswordRequest, QueryCommand, profile_store,
};
use crate::data_sources::tests::{click, label, shows, type_text};
use crate::explorer::Connection;
use crate::notifications;
use crate::source_label;

fn answer_schemas(commands: &mut UnboundedReceiver<Command>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let reply = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::Schemas(reply)) => Some(reply),
        _ => None,
    });
    let reply = reply.expect("the schemas are asked for");
    reply.send(Ok(Vec::new())).expect("the explorer waits");
    cx.run_until_parked();
}

/// Runs the console's statement and answers that the server is gone.
fn lose_connection(commands: &mut UnboundedReceiver<Command>, cx: &mut VisualTestContext) {
    click("run", cx);
    let reply = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Query(QueryCommand::Run { reply, .. }) => Some(reply),
        _ => None,
    });
    let mut error = DriverError::new(ErrorKind::Server, "terminating connection");
    error.code = Some("57P01".to_owned());
    let _ = reply
        .expect("the console sent its run")
        .send(Err(CoreError::Driver(error)));
    cx.run_until_parked();
}

/// Does what the last notice's toast offers. The toast itself is still sliding in, as
/// time stands still in a test.
pub(crate) fn act_on_last(cx: &mut VisualTestContext) {
    assert!(shows("toast-action", cx));
    cx.update(|window, cx| {
        let log = notifications::log(cx);
        let last = log.read(cx).notices().last().cloned();
        let (_, run) = last
            .and_then(|notice| notice.action)
            .expect("the last notice offers something");
        run(window, cx);
    });
    cx.run_until_parked();
}

fn titles(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        notices.map(|notice| notice.title.to_string()).collect()
    })
}

#[gpui_kit::test]
fn a_lost_connection_is_announced_once_and_reconnects(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);
    answer_schemas(&mut commands, cx);
    assert_eq!(label("connection", cx).as_deref(), Some("Connected"));

    lose_connection(&mut commands, cx);
    lose_connection(&mut commands, cx);

    assert_eq!(label("connection", cx).as_deref(), Some("Not connected"));
    assert_eq!(titles(cx), ["Connection lost"]);

    act_on_last(cx);
    assert_eq!(label("connection", cx).as_deref(), Some("Connecting"));
    answer_schemas(&mut commands, cx);
    assert_eq!(label("connection", cx).as_deref(), Some("Connected"));
}

#[gpui_kit::test]
fn the_bell_reopens_a_notice_and_what_it_offers(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);
    answer_schemas(&mut commands, cx);
    lose_connection(&mut commands, cx);

    click("open-notices", cx);

    assert_eq!(
        label(("notice", 0_usize), cx).as_deref(),
        Some("Connection lost")
    );
    click(("notice-action", 0_usize), cx);
    assert_eq!(label("connection", cx).as_deref(), Some("Connecting"));
    click("clear-notices", cx);
    assert!(!shows(("notice", 0_usize), cx));
}

#[gpui_kit::test]
fn a_source_that_never_connected_is_no_lost_connection(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);

    lose_connection(&mut commands, cx);

    assert!(titles(cx).is_empty());
}

#[gpui_kit::test]
fn without_a_tab_the_centre_offers_what_to_do_next(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert!(!shows("welcome", cx));

    click(("close-console", 1_u64), cx);
    assert!(shows("welcome", cx));

    click("welcome-new-console", cx);
    assert!(!shows("welcome", cx));
    let console = workspace.read_with(cx, |workspace, cx| {
        workspace.editors.read(cx).active_console().is_some()
    });
    assert!(console);

    click(("close-console", 2_u64), cx);
    click("welcome-data_sources", cx);
    assert!(!shows("welcome", cx));
}

#[gpui_kit::test]
fn the_search_button_opens_the_commands(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);

    click("search", cx);

    assert!(cx.update(|window, cx| {
        use gpui_kit::component::WindowExt;
        window.has_active_dialog(cx)
    }));
}

#[gpui_kit::test]
fn the_first_data_source_connects_without_a_restart(cx: &mut TestAppContext) {
    let folder = Folder::new("first-source-connects");
    let backend = Backend::start(Err(NO_SOURCE.to_owned())).expect("it needs no core");
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);
    write(&workspace, SCRIPT, cx);
    click("open-data-sources", cx);

    let store = profile_store(&folder.0, Arc::new(MemoryStore::default()));
    // Nothing listens there, so the source is taken and fails to connect.
    let saved = profile("first", Engine::Postgres, 1, PasswordStorage::Session);
    store.save(&saved, None).expect("the folder is writable");
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.connect_first_source(window, cx)
        });
    });
    cx.run_until_parked();

    let opened = shown_workspace(cx);
    assert_ne!(opened.entity_id(), workspace.entity_id());
    opened.read_with(cx, |workspace, cx| {
        assert_eq!(workspace.setup.backend.source_name(), "first");
        assert_ne!(workspace.explorer.read(cx).connection(), Connection::None);
        let editors = workspace.editors.read(cx);
        assert!(editors.shows_data_sources());
        // The console kept its text.
        assert_eq!(editors.saved_tabs(cx)[0].text, SCRIPT);
    });
}

#[gpui_kit::test]
fn passwords_are_asked_for_one_at_a_time(cx: &mut TestAppContext) {
    let (backend, requests) = Backend::disconnected().asked_by_test();
    let (_, cx) = open_with(backend, cx);
    let [mut first, mut second] = ["a", "b"].map(|source| {
        let (reply, answer) = oneshot::channel();
        let source = source.to_owned();
        assert!(requests.send(PasswordRequest { source, reply }).is_ok());
        answer
    });

    assert_eq!(label("password-submit", cx).as_deref(), Some("Connect"));
    type_text("hunter2", cx);
    click("password-submit", cx);

    let typed = first.try_recv().expect("the first is answered");
    assert_eq!(typed.as_deref().map(String::as_str), Some("hunter2"));
    assert!(second.try_recv().is_err());

    click("password-cancel", cx);
    assert!(second.try_recv().expect("the second is too").is_none());
}

fn shown_workspace(cx: &mut VisualTestContext) -> Entity<Workspace> {
    cx.update(|window, cx| {
        let root = window
            .root::<Root>()
            .flatten()
            .expect("the window has a root");
        let view = root.read(cx).view().clone();
        view.downcast().expect("it shows a workspace")
    })
}

/// Labels the fake backend's source.
pub(crate) fn label_source(label: SourceLabel, cx: &mut VisualTestContext) {
    cx.update(|_, cx| source_label::set("fixture", label, cx));
    cx.run_until_parked();
}

pub(crate) const PRODUCTION: SourceLabel = SourceLabel {
    color: Some(SourceColor::Red),
    environment: Some(Environment::Production),
};

#[gpui_kit::test]
fn the_status_bar_names_the_environment(cx: &mut TestAppContext) {
    let (backend, _commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);
    assert!(!shows("environment", cx));

    label_source(PRODUCTION, cx);

    let names = cx.update(|window, cx| {
        window.render_frame(cx);
        let tags = window.find_all("environment");
        tags.iter()
            .filter_map(|tag| tag.label().map(str::to_owned))
            .collect::<Vec<_>>()
    });
    // The explorer's root and the status bar.
    assert_eq!(names, ["Prod", "Prod"]);
}
