use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};
use forge_ssh::SshConfig;

use super::*;

/// A configuration directory that removes itself, and the keychain that outlives the
/// stores opened on it.
struct Fixture {
    directory: PathBuf,
    keychain: Arc<MemoryStore>,
}

impl Fixture {
    fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("df-profiles-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self {
            directory,
            keychain: Arc::default(),
        }
    }

    /// A store as a fresh process would open it: empty session memory.
    fn open(&self) -> ProfileStore {
        ProfileStore::new(&self.directory, self.keychain.clone())
    }

    fn in_keychain(&self, reference: &str) -> Option<String> {
        self.keychain
            .get(&SecretRef::new(reference))
            .unwrap()
            .map(|secret| secret.to_string())
    }

    fn files(&self) -> Vec<String> {
        fs::read_dir(&self.directory)
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn saved(name: &str, storage: PasswordStorage) -> SavedProfile {
    SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: name.into(),
                engine: Engine::Postgres,
                host: "db.example".into(),
                port: 5432,
                database: "shop".into(),
                user: Some("audit".into()),
                read_only: true,
                ssl_mode: SslMode::Disable,
            },
            password: Some(SecretRef::new("ref-1")),
            application_name: Some("reports".into()),
            ssh: None,
        },
        storage,
    }
}

fn secret(value: &str) -> Option<Secret> {
    Some(Secret::new(value.into()))
}

fn no_prompt(_: &ConnectionProfile) -> Option<Secret> {
    panic!("the user was asked for a password")
}

fn resolve(store: &ProfileStore, profile: &SavedProfile, answer: &str) -> (String, bool) {
    let mut asked = false;
    let password = store
        .password(profile, |_| {
            asked = true;
            secret(answer)
        })
        .unwrap()
        .unwrap();
    (password.to_string(), asked)
}

#[test]
fn keychain_passwords_survive_a_restart_and_stay_out_of_the_files() {
    let fixture = Fixture::new("keychain");
    let profile = saved("prod", PasswordStorage::Keychain);
    fixture
        .open()
        .save(&profile, secret("pw-keychain"))
        .unwrap();

    let store = fixture.open();
    let loaded = store.load("prod").unwrap();
    assert_eq!(loaded, profile);
    let password = store.password(&loaded, no_prompt).unwrap().unwrap();
    assert_eq!(password.as_str(), "pw-keychain");
    assert!(fixture.files().iter().all(|f| !f.contains("pw-keychain")));
}

#[test]
fn tls_and_the_ssh_bastion_survive_a_restart() {
    let fixture = Fixture::new("transport");
    let mut profile = saved("tunnelled", PasswordStorage::Never);
    profile.profile.ssh = Some(SshConfig {
        host: "bastion.example".into(),
        port: 2222,
        user: "jump".into(),
        key_file: PathBuf::from("keys/id_ed25519"),
        known_hosts: PathBuf::from("known_hosts"),
    });
    for ssl_mode in [
        SslMode::Require,
        SslMode::VerifyFull { root_cert: None },
        SslMode::VerifyFull {
            root_cert: Some(PathBuf::from("certs/my ca.crt")),
        },
    ] {
        profile.profile.config.ssl_mode = ssl_mode;
        fixture.open().save(&profile, None).unwrap();

        assert_eq!(fixture.open().load("tunnelled").unwrap(), profile);
    }
}

#[test]
fn a_keychain_password_that_is_gone_is_an_error() {
    let fixture = Fixture::new("keychain-gone");
    let profile = saved("prod", PasswordStorage::Keychain);
    let store = fixture.open();
    store.save(&profile, None).unwrap();
    assert!(matches!(
        store.password(&profile, no_prompt),
        Err(ProfileError::MissingPassword(name)) if name == "prod"
    ));
}

#[test]
fn session_passwords_are_kept_until_the_process_ends() {
    let fixture = Fixture::new("session");
    let profile = saved("prod", PasswordStorage::Session);
    let store = fixture.open();
    store.save(&profile, secret("pw-session")).unwrap();
    assert_eq!(resolve(&store, &profile, "-"), ("pw-session".into(), false));
    assert_eq!(fixture.in_keychain("ref-1"), None);
    assert!(fixture.files().iter().all(|f| !f.contains("pw-session")));

    let restarted = fixture.open();
    assert_eq!(
        resolve(&restarted, &profile, "typed"),
        ("typed".into(), true)
    );
    assert_eq!(resolve(&restarted, &profile, "-"), ("typed".into(), false));
}

#[test]
fn never_asks_every_time_and_keeps_nothing() {
    let fixture = Fixture::new("never");
    let profile = saved("prod", PasswordStorage::Never);
    let store = fixture.open();
    store.save(&profile, secret("pw-never")).unwrap();
    assert_eq!(resolve(&store, &profile, "one"), ("one".into(), true));
    assert_eq!(resolve(&store, &profile, "two"), ("two".into(), true));
    assert_eq!(fixture.in_keychain("ref-1"), None);
    assert!(fixture.files().iter().all(|f| !f.contains("pw-never")));
    assert!(matches!(
        store.password(&profile, |_| None),
        Err(ProfileError::MissingPassword(_))
    ));
}

#[test]
fn a_profile_without_a_password_asks_for_none() {
    let fixture = Fixture::new("no-password");
    let mut profile = saved("local", PasswordStorage::Never);
    profile.profile.password = None;
    let store = fixture.open();
    assert!(matches!(
        store.save(&profile, secret("pw")),
        Err(ProfileError::NoSecretReference(_))
    ));
    store.save(&profile, None).unwrap();
    assert!(store.password(&profile, no_prompt).unwrap().is_none());
}

#[test]
fn saving_over_a_profile_replaces_it_and_moves_its_password() {
    let fixture = Fixture::new("overwrite");
    let mut profile = saved("prod", PasswordStorage::Keychain);
    let store = fixture.open();
    store.save(&profile, secret("pw")).unwrap();

    profile.profile.config.host = "replica.example".into();
    store.save(&profile, None).unwrap();
    assert_eq!(store.load_all().unwrap(), [profile.clone()]);
    assert_eq!(fixture.in_keychain("ref-1").as_deref(), Some("pw"));

    profile.storage = PasswordStorage::Session;
    store.save(&profile, None).unwrap();
    assert_eq!(fixture.in_keychain("ref-1"), None);
    assert_eq!(resolve(&store, &profile, "-"), ("pw".into(), false));

    profile.storage = PasswordStorage::Keychain;
    store.save(&profile, None).unwrap();
    assert_eq!(fixture.in_keychain("ref-1").as_deref(), Some("pw"));

    profile.storage = PasswordStorage::Never;
    store.save(&profile, None).unwrap();
    assert_eq!(fixture.in_keychain("ref-1"), None);
    assert_eq!(resolve(&store, &profile, "typed"), ("typed".into(), true));
    assert_eq!(fixture.files().len(), 1);
}

#[test]
fn a_changed_or_removed_reference_leaves_no_secret_behind() {
    let fixture = Fixture::new("reference");
    let mut profile = saved("prod", PasswordStorage::Keychain);
    let store = fixture.open();
    store.save(&profile, secret("pw")).unwrap();

    profile.profile.password = Some(SecretRef::new("ref-2"));
    store.save(&profile, None).unwrap();
    assert_eq!(fixture.in_keychain("ref-1"), None);
    assert_eq!(fixture.in_keychain("ref-2").as_deref(), Some("pw"));

    profile.profile.password = None;
    store.save(&profile, None).unwrap();
    assert_eq!(fixture.in_keychain("ref-2"), None);
}

#[test]
fn names_stay_inside_the_directory_and_apart() {
    let fixture = Fixture::new("names");
    let store = fixture.open();
    for name in ["prod", "Prod", "../up/ prod"] {
        store
            .save(&saved(name, PasswordStorage::Never), None)
            .unwrap();
    }
    let names: Vec<_> = store
        .load_all()
        .unwrap()
        .into_iter()
        .map(|saved| saved.profile.config.name)
        .collect();
    assert_eq!(names, ["../up/ prod", "Prod", "prod"]);
    assert_eq!(fixture.files().len(), 3);
}

#[test]
fn a_file_that_fails_to_parse_is_named_and_can_be_saved_over() {
    let fixture = Fixture::new("parse");
    let profile = saved("prod", PasswordStorage::Never);
    let store = fixture.open();
    assert!(store.load_all().unwrap().is_empty());
    store.save(&profile, None).unwrap();
    let path = fixture.directory.join("connection-prod.json");
    fs::write(&path, "{\"config\":").unwrap();

    for error in [
        store.load("prod").unwrap_err(),
        store.load_all().unwrap_err(),
    ] {
        assert!(matches!(&error, ProfileError::Parse { path: named, .. } if named == &path));
        assert!(error.to_string().contains("connection-prod.json"));
    }

    store.save(&profile, None).unwrap();
    assert_eq!(store.load("prod").unwrap(), profile);
}
