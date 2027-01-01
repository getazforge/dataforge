//! How a core opens its sessions on a saved source.

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileError, ProfileStore, SavedProfile};
use df_core::{ConnectionProfile, CoreError};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};
use tokio::sync::oneshot;

use super::{ActiveSource, Backend, Core, DataSource, Opener};
use crate::workspace::tests::Folder;

/// A profile of the `shop` database on this machine, as the test containers serve it.
pub(crate) fn profile(
    name: &str,
    engine: Engine,
    port: u16,
    storage: PasswordStorage,
) -> SavedProfile {
    SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: name.to_owned(),
                engine,
                host: "127.0.0.1".to_owned(),
                host_addr: None,
                port,
                database: "shop".to_owned(),
                user: Some("audit".to_owned()),
                read_only: false,
                ssl_mode: SslMode::Disable,
                properties: Vec::new(),
                trusted_certificate: None,
            },
            password: Some(SecretRef::new(name)),
            application_name: None,
            ssh: None,
            ddl: None,
        },
        storage,
        ai_access: Default::default(),
    }
}

/// A source whose password is the containers' throwaway one, held in memory. Nothing
/// is read from or written to disk.
pub(super) fn container(engine: Engine, port: u16) -> ActiveSource {
    let saved = profile("container", engine, port, PasswordStorage::Keychain);
    let secrets = MemoryStore::default();
    secrets
        .set(
            &SecretRef::new("container"),
            Secret::new("Audit_pass1!".to_owned()),
        )
        .expect("a memory store takes any secret");
    let store = ProfileStore::new(Path::new("unused"), Arc::new(secrets));
    ActiveSource {
        store: Arc::new(store),
        saved,
    }
}

/// The path of a new SQLite database: an empty file is one.
pub(super) fn database_file(folder: &Folder) -> String {
    std::fs::create_dir_all(&folder.0).expect("the folder is made");
    let path = folder.0.join("shop.db");
    std::fs::write(&path, "").expect("the folder is writable");
    path.into_os_string().into_string().expect("a plain path")
}

/// A real session, listed by `backend` as one of its own until it is dropped.
pub(crate) fn listed_session(backend: &Backend, opener: Opener) -> Box<dyn Session> {
    let folder = Folder::new("listed-session");
    let mut saved = profile("listed", Engine::Sqlite, 0, PasswordStorage::Session);
    saved.profile.config.database = database_file(&folder);
    saved.profile.password = None;
    let secrets = MemoryStore::default();
    let opening = backend.sessions.open(&saved.profile, &secrets, opener);
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    let session = runtime.expect("a runtime").block_on(opening);
    session.expect("the file opens")
}

#[tokio::test]
async fn a_password_that_would_have_to_be_asked_for_fails_the_session() {
    let saved = profile("asked", Engine::Postgres, 5432, PasswordStorage::Session);
    let store = ProfileStore::new(Path::new("unused"), Arc::new(MemoryStore::default()));
    let core = Core::new(ActiveSource {
        store: Arc::new(store),
        saved,
    });

    let error = core
        .session(Opener::Explorer)
        .await
        .expect_err("no password is known");

    assert!(
        matches!(
            error,
            CoreError::Profile(ProfileError::MissingPassword(ref name)) if name == "asked"
        ),
        "{error}"
    );
}

#[tokio::test]
#[ignore = "needs the dfaudit-pg-a container"]
async fn a_live_session_opens_through_a_saved_source() {
    let core = Core::new(container(Engine::Postgres, 55432));

    let mut session = core.session(Opener::Explorer).await.expect("it connects");

    session.server_info().await.expect("the server answers");
}

/// Run it with `cargo test -p df-app -- --ignored`.
#[tokio::test]
#[ignore = "needs the dfaudit-pg-a container"]
async fn a_live_diagram_has_the_keys_of_a_schema() {
    let core = Core::new(container(Engine::Postgres, 55432));
    let (reply, answer) = oneshot::channel();

    core.diagram("sales", reply).await;

    let read = answer.await.expect("answered");
    let diagram = read.expect("the schema is read");
    let keys = |table: &str| {
        let node = diagram.nodes().iter().find(|node| node.table == table);
        node.expect("it has a card").primary_key.clone()
    };
    assert_eq!(keys("customers"), ["id"]);
    let mut edges = diagram.edges().iter();
    let edge = edges.find(|edge| edge.table == "orders");
    let edge = edge.expect("it points to its customer");
    assert_eq!(edge.columns, ["customer_id"]);
    assert_eq!(edge.referenced_table, "customers");
    assert_eq!(edge.referenced_columns, ["id"]);
}

#[test]
fn only_an_engine_with_schemas_in_a_database_has_a_node_for_it() {
    let cases = [
        (Engine::Postgres, "shop", Some("shop")),
        (Engine::Postgres, "", None),
        (Engine::SqlServer, "master", Some("master")),
        (Engine::Sqlite, "data/shop.db", Some("shop.db")),
        // Its schemas are the databases.
        (Engine::MySql, "shop", None),
        (Engine::MariaDb, "shop", None),
    ];
    for (engine, database, node) in cases {
        let source = DataSource {
            name: "source".into(),
            engine,
            database: database.into(),
            exposure: None,
        };
        assert_eq!(source.database_node(), node, "{engine:?} {database:?}");
    }
}
