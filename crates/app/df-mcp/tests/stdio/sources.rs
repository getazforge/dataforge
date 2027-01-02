//! The data sources of a test run, in a configuration folder of its own, and a session
//! outside the server to set up the data and to see that it did not change.

use std::path::PathBuf;
use std::sync::Arc;

use df_core::ConnectionProfile;
use df_core::connection::{AiAccess, PasswordStorage, ProfileStore, SavedProfile, open_session};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

/// An empty folder on disk for one engine's run; `dataforge` is inside it.
pub fn config_home(name: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}"));
    // Left by an earlier run, or not there.
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("dataforge")).unwrap();
    home
}

pub fn profile(name: &str, engine: Engine, port: u16, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: name.to_owned(),
            engine,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port,
            database: database.to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Default::default(),
            trusted_certificate: None,
        },
        password: None,
        application_name: None,
        ssh: None,
        ddl: None,
    }
}

pub fn save(
    home: &std::path::Path,
    mut profile: ConnectionProfile,
    storage: PasswordStorage,
    ai_access: AiAccess,
) {
    let keychain = Arc::new(MemoryStore::default());
    let store = ProfileStore::in_config_dir(&home.join("dataforge"), keychain);
    if profile.config.user.is_some() {
        profile.password = Some(SecretRef::new(format!("mcp-{}", profile.config.name)));
    }
    let saved = SavedProfile {
        profile,
        storage,
        ai_access,
    };
    store.save(&saved, None).unwrap();
}

/// The profile as the server left it.
#[cfg(target_os = "linux")]
pub fn saved(home: &std::path::Path, name: &str) -> SavedProfile {
    let keychain = Arc::new(MemoryStore::default());
    ProfileStore::in_config_dir(&home.join("dataforge"), keychain)
        .load(name)
        .unwrap()
}

/// A session that may write, outside the code under test.
pub struct Direct(Box<dyn Session>);

impl Direct {
    pub async fn open(profile: &ConnectionProfile, password: &str) -> Self {
        let secrets = MemoryStore::default();
        let mut profile = profile.clone();
        if profile.config.user.is_some() {
            let reference = SecretRef::new("direct");
            secrets
                .set(&reference, Secret::new(password.to_owned()))
                .unwrap();
            profile.password = Some(reference);
        }
        Self(open_session(&profile, &secrets).await.unwrap())
    }

    pub async fn run(&mut self, sql: &str) {
        if let Err(error) = self.0.execute(sql, 1).await {
            panic!("{sql}: {error}");
        }
    }

    /// The first value of the first row.
    pub async fn value(&mut self, sql: &str) -> String {
        match self.0.execute(sql, 1).await.unwrap() {
            ExecOutcome::Rows(set) => set.rows[0][0].clone().unwrap_or_default(),
            ExecOutcome::Command { .. } => panic!("{sql} has no rows"),
        }
    }
}
