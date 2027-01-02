use df_driver_api::ConnectionConfig;
use forge_ssh::{SshAuth, SshConfig};

use super::*;
use crate::connection::{ProfileError, SecretKind};

const PEM: &str = "a certificate";

type Change = fn(&mut ConnectionConfig);

fn trusted(editor: &DataSourceEditor, id: SourceId) -> Option<&str> {
    let config = &editor.get(id).unwrap().profile.config;
    config.trusted_certificate.as_deref()
}

/// `a`, saved with a trusted certificate.
fn trusting(fixture: &Fixture) -> (ProfileStore, DataSourceEditor, SourceId) {
    let store = stored(fixture, &["a"]);
    let server = store.load("a").unwrap().profile.config;
    store.trust_certificate("a", &server, PEM).unwrap();
    let editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    (store, editor, a)
}

#[test]
fn a_trusted_certificate_goes_with_the_server() {
    let fixture = Fixture::new("editor-trusted");
    let (store, mut editor, a) = trusting(&fixture);
    let changes: [(&str, Change, bool); 6] = [
        ("database", |config| config.database = "other".into(), true),
        ("user", |config| config.user = None, true),
        (
            "mode",
            |config| config.ssl_mode = SslMode::VerifyFull { root_cert: None },
            true,
        ),
        ("host", |config| config.host = "other".into(), false),
        ("port", |config| config.port = 1, false),
        ("engine", |config| config.engine = Engine::SqlServer, false),
    ];
    for (what, change, kept) in changes {
        let mut edited = editor.get(a).unwrap().clone();
        change(&mut edited.profile.config);
        editor.edit(a, edited).unwrap();
        assert_eq!(trusted(&editor, a), kept.then_some(PEM), "{what}");
        editor.revert(a).unwrap();
        assert_eq!(trusted(&editor, a), Some(PEM), "{what}");
    }

    editor.rename(a, "renamed").unwrap();
    editor.duplicate(a).unwrap();
    editor.apply(&store).unwrap();
    for saved in store.load_all().unwrap() {
        let config = saved.profile.config;
        assert_eq!(config.trusted_certificate.as_deref(), Some(PEM));
    }
}

#[test]
fn a_bastions_password_and_a_trusted_certificate_are_kept_together() {
    let fixture = Fixture::new("editor-trusted-ssh");
    let (store, mut editor, a) = trusting(&fixture);
    let server = SshConfig {
        host: "bastion.example".into(),
        port: 22,
        user: "jump".into(),
        auth: SshAuth::Password,
        known_hosts: "known_hosts".into(),
    };
    editor.set_ssh(a, Some(server)).unwrap();
    editor
        .set_storage(a, SecretKind::SshPassword, PasswordStorage::Never)
        .unwrap();
    editor.apply(&store).unwrap();

    let server = store.load("a").unwrap().profile.config;
    store.trust_certificate("a", &server, "another").unwrap();
    let saved = store.load("a").unwrap();
    let certificate = saved.profile.config.trusted_certificate.as_deref();
    assert_eq!(certificate, Some("another"));
    let bastion = saved.secret(SecretKind::SshPassword).unwrap();
    assert_eq!(bastion.storage, PasswordStorage::Never);
}

#[test]
fn a_certificate_is_trusted_only_for_the_server_that_showed_it() {
    let fixture = Fixture::new("store-trusted");
    let store = stored(&fixture, &["a", "b"]);
    let mut server = store.load("a").unwrap().profile.config;
    server.port = 1;
    let refused = store.trust_certificate("a", &server, PEM);
    assert!(matches!(refused, Err(ProfileError::ServerChanged(name)) if name == "a"));
    for saved in store.load_all().unwrap() {
        assert_eq!(saved.profile.config.trusted_certificate, None);
    }
}

#[test]
fn a_certificate_trusted_elsewhere_is_not_undone_by_applying() {
    let fixture = Fixture::new("apply-trusted");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let [a, b] = ["a", "b"].map(|name| id(&editor, name));
    editor.rename(a, "renamed").unwrap();
    let mut moved = editor.get(b).unwrap().clone();
    moved.profile.config.port = 1;
    editor.edit(b, moved).unwrap();
    for name in ["a", "b"] {
        let server = store.load(name).unwrap().profile.config;
        store.trust_certificate(name, &server, PEM).unwrap();
        editor.certificate_written(name, PEM);
    }
    assert_eq!(trusted(&editor, a), Some(PEM));
    assert_eq!(trusted(&editor, b), None);

    editor.apply(&store).unwrap();
    let saved = |name: &str| store.load(name).unwrap().profile.config.trusted_certificate;
    assert_eq!(saved("renamed").as_deref(), Some(PEM));
    assert_eq!(saved("b"), None);
}
