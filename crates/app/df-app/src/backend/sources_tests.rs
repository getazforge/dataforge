//! Which core each saved source has, as they are added, renamed, changed and removed.

use std::sync::Arc;
use std::time::Duration;

use df_core::connection::{PasswordStorage, ProfileStore};
use df_driver_api::Engine;
use forge_secrets::MemoryStore;
use gpui_kit::{AppContext, Entity, TestAppContext};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::source::profile_store;
use super::tests::{database_file, profile};
use super::worker::{Core, serve};
use super::{
    ActiveSource, Backend, Command, DataSource, OpenSession, Opener, PageSizes, SourceEvent,
    SourceKey, Sources,
};
use crate::workspace::tests::Folder;

fn save(store: &ProfileStore, name: &str, engine: Engine, port: u16) {
    let saved = profile(name, engine, port, PasswordStorage::Session);
    store.save(&saved, None).expect("the folder is writable");
}

fn store(folder: &Folder) -> ProfileStore {
    profile_store(&folder.0, Arc::new(MemoryStore::default()))
}

fn names(sources: &Entity<Sources>, cx: &TestAppContext) -> Vec<String> {
    sources.read_with(cx, |sources, _| {
        sources.iter().map(Backend::source_name).collect()
    })
}

/// Reloads and answers with what was told of it.
fn reload(
    sources: &Entity<Sources>,
    renamed: &[(&str, &str)],
    cx: &mut TestAppContext,
) -> Vec<SourceEvent> {
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = told.clone();
    let _told = cx.update(|cx| {
        cx.subscribe(sources, move |_, event: &SourceEvent, _| {
            heard.borrow_mut().push(*event);
        })
    });
    let renamed: Vec<_> = renamed
        .iter()
        .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
        .collect();
    sources.update(cx, |sources, cx| sources.reload(&renamed, cx));
    cx.run_until_parked();
    told.take()
}

#[gpui_kit::test]
fn a_tab_gets_the_source_it_was_saved_on_and_never_another(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-named");
    let saved = store(&folder);
    save(&saved, "b", Engine::MySql, 1);
    save(&saved, "a", Engine::Postgres, 1);
    let sources = cx.new(|_| Sources::unserved(Some(saved)));

    sources.read_with(cx, |sources, _| {
        assert_eq!(sources.named("").source_name(), "a", "the first by name");
        assert_eq!(sources.named("b").engine(), Engine::MySql);
        let gone = sources.named("c");
        assert_eq!(gone.source_name(), "c");
        assert!(gone.source().is_err());
    });
}

#[gpui_kit::test]
fn without_a_folder_or_a_saved_source_the_first_refuses(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-none");
    for (saved, nothing_saved) in [(None, false), (Some(store(&folder)), true)] {
        let sources = cx.new(|_| Sources::unserved(saved));
        sources.read_with(cx, |sources, _| {
            assert_eq!(sources.first().source().err().as_deref(), sources.missing());
            assert_eq!(sources.missing(), Some("No data sources"));
            assert_eq!(sources.nothing_saved(), nothing_saved);
        });
    }
}

#[gpui_kit::test]
fn a_rename_keeps_the_sessions_and_another_server_ends_them(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-renamed");
    let saved = store(&folder);
    save(&saved, "a", Engine::Postgres, 1);
    save(&saved, "b", Engine::Postgres, 1);
    let sources = cx.new(|_| Sources::unserved(Some(store(&folder))));
    let [a, b] = ["a", "b"].map(|name| sources.read_with(cx, |sources, _| sources.named(name)));

    // They take each other's names.
    let told = reload(&sources, &[("a", "b"), ("b", "a")], cx);
    assert_eq!(told, [SourceEvent::Listed]);
    assert_eq!((a.source_name(), b.source_name()), ("b".into(), "a".into()));

    // A new source takes the name of a renamed one.
    saved.delete("a").expect("it is saved");
    save(&saved, "c", Engine::Postgres, 1);
    save(&saved, "a", Engine::Postgres, 2);
    let told = reload(&sources, &[("a", "c")], cx);
    assert_eq!(told, [SourceEvent::Listed]);
    assert_eq!(b.source_name(), "c");
    assert_eq!(names(&sources, cx), ["a", "b", "c"]);
    let new = sources.read_with(cx, |sources, _| sources.named("a"));
    assert!(new != a && new != b);

    // Another port may be another server.
    save(&saved, "b", Engine::Postgres, 3);
    let ended = SourceEvent::Ended {
        key: a.key(),
        reopen: true,
    };
    assert_eq!(reload(&sources, &[], cx), [ended, SourceEvent::Listed]);
    assert!(a.source().is_ok());
}

#[gpui_kit::test]
fn a_removed_source_refuses_what_is_asked_of_it(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-removed");
    let saved = store(&folder);
    save(&saved, "a", Engine::Postgres, 1);
    save(&saved, "b", Engine::Postgres, 1);
    let sources = cx.new(|_| Sources::unserved(Some(store(&folder))));
    let removed = sources.read_with(cx, |sources, _| sources.named("a"));
    let mut commands = sources.update(cx, |sources, _| sources.take_requests("a"));

    saved.delete("a").expect("it is saved");
    reload(&sources, &[], cx);
    drop(removed.run(1, "select 1", Default::default()));

    assert_eq!(removed.source_name(), "a");
    assert_eq!(
        removed.source().err().as_deref(),
        Some("Data source a was removed")
    );
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(matches!(sent.as_slice(), [Command::EndSessions]));
}

/// A core of its own on a source of `port`, as [`Sources`] starts it.
fn served(engine: Engine, database: &str, port: u16) -> Backend {
    let mut saved = profile("served", engine, port, PasswordStorage::Session);
    saved.profile.config.database = database.to_owned();
    saved.profile.password = None;
    let store = Arc::new(ProfileStore::new(
        "unused",
        Arc::new(MemoryStore::default()),
    ));
    let (commands, received) = mpsc::unbounded_channel();
    let shown = DataSource::from(&saved);
    let backend = Backend::new(SourceKey::next(), shown, commands, PageSizes::default());
    let mut core = Core::new(ActiveSource { store, saved });
    core.sessions = backend.sessions.clone();
    tokio::spawn(serve(core, received));
    backend
}

const SOON: Duration = Duration::from_secs(5);

#[tokio::test]
async fn a_server_that_never_answers_holds_up_no_other_source_nor_its_own_disconnect() {
    let folder = Folder::new("sources-slow");
    // It takes the connection and says nothing.
    let silent = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let port = silent.local_addr().expect("it is bound").port();
    let slow = served(Engine::Postgres, "shop", port);
    let quick = served(Engine::Sqlite, &database_file(&folder), 0);

    let waiting = tokio::spawn(slow.schemas());
    let (_connection, _) = silent.accept().await.expect("the slow one connects");

    let listed = timeout(SOON, quick.schemas()).await.expect("it is soon");
    assert_eq!(listed.expect("it opens"), ["main"]);

    slow.end_sessions();
    let ended = timeout(SOON, waiting).await.expect("it is not waited for");
    assert_eq!(
        ended.expect("the task ends").err().as_deref(),
        Some("Disconnected")
    );
    // The next request connects again.
    let again = tokio::spawn(slow.schemas());
    timeout(SOON, silent.accept())
        .await
        .expect("it is soon")
        .expect("it connects again");
    again.abort();
}

#[tokio::test]
async fn ending_the_sessions_ends_the_consoles_and_the_next_run_opens_another() {
    let folder = Folder::new("sources-end");
    let source = served(Engine::Sqlite, &database_file(&folder), 0);
    let ran = source
        .run(1, "create temp table t (a int)", Default::default())
        .await;
    assert!(ran.expect("it runs").run.first_error().is_none());

    source.end_sessions();

    // A temporary table goes with its session.
    let ran = source.run(1, "select * from t", Default::default()).await;
    assert!(ran.expect("it runs").run.first_error().is_some());
}

/// Waits until the open sessions are those of `openers`.
async fn lists(source: &Backend, openers: &[Opener]) -> Vec<OpenSession> {
    let listed = timeout(SOON, async {
        loop {
            let open = source.open_sessions();
            if open
                .iter()
                .map(|session| session.owner)
                .eq(openers.iter().copied())
            {
                return open;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    listed.await.unwrap_or_else(|_| {
        panic!("{openers:?} are not {:?}", source.open_sessions());
    })
}

#[tokio::test]
async fn the_sessions_are_listed_while_open_and_opened_again_once_closed() {
    let folder = Folder::new("sources-listed");
    let source = served(Engine::Sqlite, &database_file(&folder), 0);
    let run = |sql: &str| source.run(1, sql, Default::default());
    run("create temp table t (a int)").await.expect("it runs");
    source.schemas().await.expect("it opens");
    let (console, explorer) = (Opener::Console(1), Opener::Explorer);
    let open = lists(&source, &[console, explorer]).await;

    source.close_session(&open[1]);
    lists(&source, &[console]).await;
    source.schemas().await.expect("it opens another");
    lists(&source, &[console, explorer]).await;
    // The console's went on meanwhile.
    let ran = run("select * from t").await.expect("it runs");
    assert!(ran.run.first_error().is_none());

    source.close(1);
    lists(&source, &[explorer]).await;
    run("select 1").await.expect("it opens another");
    lists(&source, &[explorer, console]).await;

    source.end_sessions();
    lists(&source, &[]).await;
}
