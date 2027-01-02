//! The bastion of an edited data source, and the secret it takes.

use std::sync::Arc;

use forge_ssh::{SshAuth, SshConfig};

use super::*;
use crate::connection::SecretKind::{SshPassphrase, SshPassword};
use crate::connection::{KeptSecret, Locked, SecretKind};
use PasswordStorage::{Keychain, Never};

fn server(auth: SshAuth) -> SshConfig {
    SshConfig {
        host: "bastion.example".into(),
        port: 22,
        user: "jump".into(),
        auth,
        known_hosts: "known_hosts".into(),
    }
}

fn key_file() -> SshAuth {
    SshAuth::KeyFile("keys/id_ed25519".into())
}

fn kept(editor: &DataSourceEditor, id: SourceId, kind: SecretKind) -> Option<KeptSecret> {
    editor.get(id).unwrap().secret(kind)
}

/// What the keychain holds for the data source saved as `name`.
fn in_keychain(fixture: &Fixture, name: &str, kind: SecretKind) -> Option<String> {
    let kept = fixture.open().load(name).unwrap().secret(kind)?;
    fixture.in_keychain(kept.reference.id())
}

#[test]
fn a_password_is_required_and_a_passphrase_is_not() {
    let fixture = Fixture::new("editor-ssh-required");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");

    editor.set_ssh(a, Some(server(key_file()))).unwrap();
    assert!(!editor.lacks_secret(a, SshPassphrase));
    assert_eq!(kept(&editor, a, SshPassphrase), None);

    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    assert!(editor.lacks_secret(a, SshPassword));
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    assert!(!editor.lacks_secret(a, SshPassword));
    editor.unset_secret(a, SshPassword).unwrap();
    assert!(editor.lacks_secret(a, SshPassword));
    // One that is asked for is not lacking.
    editor.set_storage(a, SshPassword, Never).unwrap();
    assert!(!editor.lacks_secret(a, SshPassword));
}

#[test]
fn a_secret_for_another_bastion_than_the_one_there_is_dropped() {
    let fixture = Fixture::new("editor-ssh-dropped");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");

    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    assert!(!editor.has_unsaved_changes());
    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    editor.set_ssh(a, None).unwrap();
    assert!(!editor.has_unsaved_changes());
}

#[test]
fn the_secret_is_applied_copied_renamed_and_removed_with_its_data_source() {
    let fixture = Fixture::new("editor-ssh-apply");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    assert!(!format!("{editor:?}").contains("bastion\""));
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    let first = kept(&editor, a, SshPassword).unwrap();

    editor.duplicate(a).unwrap();
    editor.rename(a, "b").unwrap();
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    for name in ["a [2]", "b"] {
        let held = in_keychain(&fixture, name, SshPassword);
        assert_eq!(held.as_deref(), Some("bastion"), "{name}");
    }
    assert_eq!(fixture.in_keychain(first.reference.id()), None);

    let second = kept(&editor, a, SshPassword).unwrap();
    editor.set_ssh(a, None).unwrap();
    editor.apply(&store).unwrap();
    assert_eq!(fixture.in_keychain(second.reference.id()), None);
    assert_eq!(on_disk(&fixture)[1], entry("b", "pw-a"));
}

#[test]
fn another_kind_starts_without_a_secret_and_the_saved_kind_keeps_its_own() {
    let fixture = Fixture::new("editor-ssh-kinds");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.set_ssh(a, Some(server(key_file()))).unwrap();
    editor.set_secret(a, SshPassphrase, secret("pass")).unwrap();
    editor.apply(&store).unwrap();
    let passphrase = kept(&editor, a, SshPassphrase);

    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    assert!(editor.lacks_secret(a, SshPassword));
    assert_ne!(kept(&editor, a, SshPassword), passphrase);
    editor.set_ssh(a, Some(server(key_file()))).unwrap();
    assert_eq!(kept(&editor, a, SshPassphrase), passphrase);
    assert!(!editor.has_unsaved_changes());

    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    // Renamed in the same write, which moves what was saved first.
    editor.rename(a, "b").unwrap();
    editor.apply(&store).unwrap();
    let held = in_keychain(&fixture, "b", SshPassword);
    assert_eq!(held.as_deref(), Some("bastion"));
    let old = passphrase.unwrap().reference;
    assert_eq!(fixture.in_keychain(old.id()), None);
}

#[test]
fn the_agent_takes_no_secret_and_leaves_none_kept() {
    let fixture = Fixture::new("editor-ssh-agent");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.set_ssh(a, Some(server(key_file()))).unwrap();
    editor.set_secret(a, SshPassphrase, secret("pass")).unwrap();
    editor.apply(&store).unwrap();
    let passphrase = kept(&editor, a, SshPassphrase).unwrap().reference;
    assert!(fixture.in_keychain(passphrase.id()).is_some());

    editor.set_ssh(a, Some(server(SshAuth::Agent))).unwrap();
    for kind in [SshPassphrase, SshPassword] {
        editor.set_secret(a, kind, secret("other")).unwrap();
        assert!(!editor.lacks_secret(a, kind));
    }
    editor.apply(&store).unwrap();

    let ssh = store.load("a").unwrap().profile.ssh.unwrap();
    assert_eq!(ssh, server(SshAuth::Agent).into());
    assert_eq!(fixture.in_keychain(passphrase.id()), None);
}

#[test]
fn what_the_keychain_does_not_take_stays_unsaved() {
    let fixture = Fixture::new("editor-ssh-locked");
    stored(&fixture, &["a"]);
    let store = ProfileStore::new(&fixture.directory, Arc::new(Locked));
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();

    assert!(editor.apply(&store).is_err());

    assert!(editor.has_unsaved_changes());
    assert_eq!(store.load("a").unwrap().profile.ssh, None);
    let storage = kept(&editor, a, SshPassword).unwrap().storage;
    assert_eq!(storage, Keychain);
}

#[test]
fn a_storage_mode_of_the_secret_written_elsewhere_is_not_undone_by_applying() {
    let fixture = Fixture::new("editor-ssh-storage");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.set_ssh(a, Some(server(SshAuth::Password))).unwrap();
    editor
        .set_secret(a, SshPassword, secret("bastion"))
        .unwrap();
    editor.apply(&store).unwrap();

    store.set_storage("a", SshPassword, Never, None).unwrap();
    editor.storage_written("a", SshPassword, Never);
    assert!(!editor.has_unsaved_changes());
    editor.rename(a, "b").unwrap();
    editor.apply(&store).unwrap();

    let saved = store.load("b").unwrap();
    assert_eq!(saved.secret(SshPassword).unwrap().storage, Never);
    assert_eq!(in_keychain(&fixture, "b", SshPassword), None);
    assert_eq!(on_disk(&fixture), [entry("b", "pw-a")]);
}
