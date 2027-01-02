//! The bastion's password and passphrase follow the rules of the database's password.

use forge_ssh::{SshAuth, SshError};

use super::*;
use crate::connection::secrets::SshTunnel;
use PasswordStorage::{Keychain, Never, Session};
use SecretKind::{SshPassphrase, SshPassword};

const STORAGES: [PasswordStorage; 3] = [Never, Session, Keychain];

fn key_file() -> SshAuth {
    SshAuth::KeyFile("keys/id_ed25519".into())
}

/// `prod`, whose database takes no password and whose bastion takes a secret.
fn tunnelled(auth: SshAuth, storage: PasswordStorage) -> SavedProfile {
    let mut saved = saved("prod", Keychain);
    saved.profile.password = None;
    saved.profile.ssh = Some(SshTunnel {
        server: SshConfig {
            host: "bastion.example".into(),
            port: 2222,
            user: "jump".into(),
            auth,
            known_hosts: "known_hosts".into(),
        },
        secret: Some(KeptSecret {
            reference: SecretRef::new("ssh-1"),
            storage,
        }),
    });
    saved
}

fn save(store: &ProfileStore, saved: &SavedProfile, kind: SecretKind, text: &str) {
    let given = GivenSecrets::from([(kind, Secret::new(text.into()))]);
    store.save_listed(saved, given, |listing| listing).unwrap();
}

/// The secret a connect gets, and whether the user was asked.
fn given(store: &ProfileStore, saved: &SavedProfile, kind: SecretKind) -> (String, bool) {
    let mut asked = false;
    let secret = store.secret(saved, kind, |question| {
        asked = true;
        assert_eq!((question.kind, question.connection), (kind, "prod"));
        secret("typed")
    });
    (secret.unwrap().unwrap().to_string(), asked)
}

#[test]
fn each_kind_is_kept_as_its_storage_says_and_never_in_a_file() {
    for (auth, kind) in [
        (key_file(), SshPassphrase),
        (SshAuth::Password, SshPassword),
    ] {
        for storage in STORAGES {
            let case = format!("{kind} {storage:?}");
            let fixture = Fixture::new(&format!("ssh-{kind:?}-{storage:?}"));
            let profile = tunnelled(auth.clone(), storage);
            let store = fixture.open();
            save(&store, &profile, kind, "hunter2");

            let files = fixture.files();
            assert!(files.iter().all(|file| !file.contains("hunter2")), "{case}");
            assert!(!format!("{profile:?} {store:?}").contains("hunter2"));
            let kept = (storage == Keychain).then_some("hunter2");
            assert_eq!(fixture.in_keychain("ssh-1").as_deref(), kept, "{case}");
            assert_eq!(store.load("prod").unwrap(), profile, "{case}");
            assert_eq!(
                store.to_ask(&profile),
                if storage == Never { vec![kind] } else { vec![] },
                "{case}"
            );
            let expected = match storage {
                Never => ("typed".into(), true),
                Session | Keychain => ("hunter2".into(), false),
            };
            assert_eq!(given(&store, &profile, kind), expected, "{case}");

            let restarted = fixture.open();
            let expected = match storage {
                Never | Session => ("typed".into(), true),
                Keychain => ("hunter2".into(), false),
            };
            assert_eq!(given(&restarted, &profile, kind), expected, "{case}");
        }
    }
}

#[test]
fn a_copy_a_rename_and_a_removal_take_the_secret_along() {
    let fixture = Fixture::new("ssh-manage");
    let store = fixture.open();
    let mut profile = tunnelled(SshAuth::Password, Keychain);
    profile.profile.password = Some(SecretRef::new("ref-1"));
    store.save(&profile, secret("database")).unwrap();
    save(&store, &profile, SshPassword, "bastion");
    let held = |references: [&str; 2]| references.map(|name| fixture.in_keychain(name));
    let both = [Some("database".to_owned()), Some("bastion".to_owned())];
    assert_eq!(held(["ref-1", "ssh-1"]), both);

    let copied = store.duplicate("prod", "copy", SecretRef::new("ref-2"));
    copied.unwrap();
    assert_eq!(held(["ref-1", "ssh-1"]), both);
    assert_eq!(held(["ref-2", "ref-2-ssh"]), both);

    let renamed = store.rename("prod", "new", SecretRef::new("ref-3"));
    renamed.unwrap();
    assert_eq!(held(["ref-1", "ssh-1"]), [None, None]);
    assert_eq!(held(["ref-3", "ref-3-ssh"]), both);

    store.delete("new").unwrap();
    store.delete("copy").unwrap();
    assert_eq!(held(["ref-3", "ref-3-ssh"]), [None, None]);
    assert_eq!(held(["ref-2", "ref-2-ssh"]), [None, None]);
}

#[test]
fn a_passphrase_never_becomes_the_password() {
    let fixture = Fixture::new("ssh-kinds");
    let store = fixture.open();
    save(
        &store,
        &tunnelled(key_file(), Keychain),
        SshPassphrase,
        "passphrase",
    );

    let mut profile = tunnelled(SshAuth::Password, Keychain);
    let reference = SecretRef::new("ssh-2");
    profile.set_secret(
        SshPassword,
        Some(KeptSecret {
            reference,
            storage: Keychain,
        }),
    );
    store.save(&profile, None).unwrap();

    assert_eq!(fixture.in_keychain("ssh-1"), None);
    assert_eq!(fixture.in_keychain("ssh-2"), None);
    let missing = store.secret(&profile, SshPassword, |_| panic!("asked"));
    let error = missing.unwrap_err().to_string();
    assert_eq!(error, "no SSH password for connection `prod`");
}

#[tokio::test]
async fn one_the_bastion_refuses_is_asked_for_again() {
    let user = || "jump".to_owned();
    for (auth, kind, error) in [
        (
            SshAuth::Password,
            SshPassword,
            SshError::PasswordRejected { user: user() },
        ),
        (
            key_file(),
            SshPassphrase,
            SshError::WrongPassphrase {
                path: "keys/id_ed25519".into(),
            },
        ),
    ] {
        let fixture = Fixture::new(&format!("ssh-refused-{kind:?}"));
        let store = fixture.open();
        let mut profile = tunnelled(auth, Session);
        profile.profile.password = Some(SecretRef::new("ref-1"));
        profile.storage = Session;
        store.save(&profile, None).unwrap();

        let mut asked = Vec::new();
        let refused = store
            .with_secrets(
                &profile,
                |question| {
                    asked.push(question.kind);
                    secret("typed")
                },
                async |secrets| {
                    let sent = secrets.get(&SecretRef::new("ssh-1"))?;
                    assert_eq!(sent, secret("typed"));
                    Err::<(), _>(error.into())
                },
            )
            .await;

        assert!(refused.is_err());
        assert_eq!(asked, [SecretKind::Password, kind]);
        // The database's password was not what failed.
        assert_eq!(store.to_ask(&profile), [kind]);
    }
}

#[test]
fn a_keychain_that_fails_says_so_and_nothing_is_written() {
    let fixture = Fixture::new("ssh-locked");
    let store = ProfileStore::new(&fixture.directory, Arc::new(Locked));
    let profile = tunnelled(SshAuth::Password, Keychain);

    let given = GivenSecrets::from([(SshPassword, Secret::new("hunter2".into()))]);
    let saved = store.save_listed(&profile, given, |listing| listing);
    let read = store.secret(&profile, SshPassword, |_| panic!("asked"));

    for error in [saved.unwrap_err(), read.unwrap_err()] {
        let text = error.to_string();
        assert_eq!(text, "the secret store is unavailable: locked");
        assert!(!format!("{error:?}").contains("hunter2"));
    }
    assert!(store.load_all().unwrap().is_empty());
}

#[test]
fn the_file_says_how_the_bastion_is_entered_only_when_it_is_not_by_a_plain_key() {
    let fixture = Fixture::new("ssh-file");
    let store = fixture.open();
    let mut plain = tunnelled(key_file(), Keychain);
    plain.set_secret(SshPassphrase, None);
    let ssh = |saved: &SavedProfile| {
        store.save(saved, None).unwrap();
        let file: serde_json::Value = serde_json::from_str(&fixture.files()[0]).unwrap();
        file["ssh"].clone()
    };

    assert_eq!(ssh(&plain).get("auth"), None);
    assert_eq!(
        ssh(&tunnelled(key_file(), Session))["auth"],
        serde_json::json!({
            "kind": "key_file", "secret_storage": "session", "secret_ref": "ssh-1"
        })
    );
    let password = ssh(&tunnelled(SshAuth::Password, Never));
    // 0.1.2 and earlier need the key file's path.
    assert_eq!(password["key_file"], "");
    assert_eq!(
        password["auth"],
        serde_json::json!({
            "kind": "password", "secret_storage": "never", "secret_ref": "ssh-1"
        })
    );
    let mut agent = tunnelled(SshAuth::Agent, Keychain);
    agent.profile.ssh.as_mut().unwrap().secret = None;
    let written = ssh(&agent);
    assert_eq!(written["key_file"], "");
    assert_eq!(
        written["auth"],
        serde_json::json!({
            "kind": "agent", "secret_storage": "keychain", "secret_ref": null
        })
    );
    assert_eq!(store.load("prod").unwrap(), agent);
    assert_eq!(store.to_ask(&agent), []);
}

#[test]
fn each_secret_is_removed_without_the_other() {
    let fixture = Fixture::new("ssh-storage-change");
    let store = fixture.open();
    let mut profile = tunnelled(key_file(), Keychain);
    profile.profile.password = Some(SecretRef::new("ref-1"));
    store.save(&profile, secret("database")).unwrap();
    save(&store, &profile, SshPassphrase, "passphrase");
    let held = || ["ref-1", "ssh-1"].map(|name| fixture.in_keychain(name));

    store
        .set_storage("prod", SshPassphrase, Never, None)
        .unwrap();
    assert_eq!(held(), [Some("database".to_owned()), None]);
    store
        .set_storage("prod", SshPassphrase, Keychain, secret("again"))
        .unwrap();
    store
        .set_storage("prod", SecretKind::Password, Never, None)
        .unwrap();
    assert_eq!(held(), [None, Some("again".to_owned())]);
}
