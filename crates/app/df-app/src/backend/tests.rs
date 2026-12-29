//! Which saved source is used, and how the core opens its sessions on it.

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileError, ProfileStore, SavedProfile};
use df_core::{ConnectionProfile, CoreError};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

use super::source::NO_SOURCE;
use super::{ActiveSource, Core, DataSource, profile_store};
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
            },
            password: Some(SecretRef::new(name)),
            application_name: None,
            ssh: None,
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
    ActiveSource { store, saved }
}

fn first_saved(config_dir: Option<&Path>) -> Result<String, String> {
    ActiveSource::first_saved(config_dir, Arc::new(MemoryStore::default()))
        .map(|source| source.saved.profile.config.name)
}

#[test]
fn the_first_saved_source_by_name_is_the_one_used() {
    let folder = Folder::new("first-source");
    let store = profile_store(&folder.0, Arc::new(MemoryStore::default()));
    for name in ["second", "first"] {
        let saved = profile(name, Engine::Postgres, 5432, PasswordStorage::Session);
        store.save(&saved, None).expect("the folder is writable");
    }

    assert_eq!(first_saved(Some(&folder.0)).as_deref(), Ok("first"));
}

#[test]
fn without_a_folder_or_a_saved_source_there_is_none() {
    let folder = Folder::new("no-source");

    assert_eq!(first_saved(None), Err(NO_SOURCE.to_owned()));
    assert_eq!(first_saved(Some(&folder.0)), Err(NO_SOURCE.to_owned()));
}

#[tokio::test]
async fn a_password_that_would_have_to_be_asked_for_fails_the_session() {
    let saved = profile("asked", Engine::Postgres, 5432, PasswordStorage::Session);
    let store = ProfileStore::new(Path::new("unused"), Arc::new(MemoryStore::default()));
    let core = Core::new(ActiveSource { store, saved });

    let error = core.session().await.expect_err("no password is known");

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

    let mut session = core.session().await.expect("it connects");

    session.server_info().await.expect("the server answers");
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
        };
        assert_eq!(source.database_node(), node, "{engine:?} {database:?}");
    }
}
