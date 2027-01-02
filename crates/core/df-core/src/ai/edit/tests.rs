use std::sync::Arc;

use forge_secrets::{Secret, SecretError, SecretRef, SecretStore};

use super::*;
use crate::connection::{
    ConnectionProfile, Environment, Fixture, Listing, PasswordStorage, ProfileStore, SavedProfile,
    SourceLabel,
};
use crate::ddl_source::{DdlMapping, DdlSource};

const PRODUCTION: SourceLabel = SourceLabel {
    color: None,
    environment: Some(Environment::Production),
    no_history: true,
};

/// A keychain nobody may touch.
#[derive(Debug)]
struct Untouched;

impl SecretStore for Untouched {
    fn get(&self, _: &SecretRef) -> Result<Option<Secret>, SecretError> {
        panic!("the keychain was read")
    }

    fn set(&self, _: &SecretRef, _: Secret) -> Result<(), SecretError> {
        panic!("the keychain was written")
    }

    fn delete(&self, _: &SecretRef) -> Result<(), SecretError> {
        panic!("the keychain was emptied")
    }
}

fn source(name: &str, engine: Engine) -> SavedProfile {
    SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: name.to_owned(),
                engine,
                host: "db.example".to_owned(),
                host_addr: None,
                port: 5432,
                database: "shop".to_owned(),
                user: Some("audit".to_owned()),
                read_only: true,
                ssl_mode: SslMode::VerifyFull {
                    root_cert: Some("ca.crt".into()),
                },
                properties: vec![("search_path".to_owned(), "sales".to_owned())],
                trusted_certificate: None,
            },
            password: Some(SecretRef::new(format!("ref-{name}"))),
            application_name: Some("reports".to_owned()),
            ssh: None,
            ddl: None,
        },
        storage: PasswordStorage::Keychain,
        ai_access: AiAccess::ReadOnly,
    }
}

/// An assistant over `shop`, marked as production, and `hidden`, without AI access.
fn assistant(fixture: &Fixture) -> Assistant {
    let mut hidden = source("hidden", Engine::Postgres);
    hidden.ai_access = AiAccess::Off;
    let store = fixture.open();
    store.save(&hidden, None).unwrap();
    let listing = |_| Listing {
        label: PRODUCTION,
        position: Some(3),
    };
    let shop = source("shop", Engine::Postgres);
    store
        .save_listed(&shop, Default::default(), listing)
        .unwrap();
    Assistant {
        store: ProfileStore::new(&fixture.directory, Arc::new(Untouched)),
        cursors: Default::default(),
    }
}

fn text(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn other_fields_keep_the_access_and_all_that_was_not_asked_for() {
    let fixture = Fixture::new("ai-edit-keeps");
    let assistant = assistant(&fixture);
    let edited = assistant.edit_source(
        "shop",
        SourceEdit {
            // The same as before, so it is no change.
            host: text("db.example"),
            port: Some(5432),
            database: text("sales"),
            user: text("reader"),
            ssl_mode: Some(SslMode::VerifyFull { root_cert: None }),
            properties: BTreeMap::from([
                ("search_path".to_owned(), None),
                ("statement_timeout".to_owned(), text("5000")),
            ]),
            ..SourceEdit::default()
        },
    );
    let expected = EditedSource {
        name: "shop".to_owned(),
        changed: vec!["database", "user", "properties"],
        ai_access: AiAccess::ReadOnly,
    };
    assert_eq!(edited.unwrap(), expected);

    let mut wanted = source("shop", Engine::Postgres);
    let config = &mut wanted.profile.config;
    config.database = "sales".to_owned();
    config.user = text("reader");
    config.properties = vec![("statement_timeout".to_owned(), "5000".to_owned())];
    assert_eq!(assistant.store.load("shop").unwrap(), wanted);
    assert_eq!(assistant.store.label("shop").unwrap(), PRODUCTION);
}

#[test]
fn a_new_name_keeps_the_access_the_label_and_the_password() {
    let fixture = Fixture::new("ai-edit-name");
    let assistant = assistant(&fixture);
    let mut ddl = source("files", Engine::Postgres);
    ddl.profile.password = None;
    ddl.profile.ddl = Some(DdlSource {
        mappings: vec![DdlMapping {
            data_source: "shop".to_owned(),
            schema: "public".to_owned(),
        }],
        ..DdlSource::default()
    });
    assistant.store.save(&ddl, None).unwrap();

    let named = |name| SourceEdit {
        name: text(name),
        ..SourceEdit::default()
    };
    let edited = assistant.edit_source("shop", named("Store")).unwrap();
    assert_eq!(
        (edited.name.as_str(), edited.changed),
        ("Store", vec!["name"])
    );
    assert_eq!(edited.ai_access, AiAccess::ReadOnly);

    let mut wanted = source("shop", Engine::Postgres);
    wanted.profile.config.name = "Store".to_owned();
    assert_eq!(assistant.store.load("Store").unwrap(), wanted);
    assert_eq!(assistant.store.label("Store").unwrap(), PRODUCTION);
    assert!(!assistant.store.contains("shop").unwrap());
    let files = assistant.store.load("files").unwrap().profile.ddl.unwrap();
    assert_eq!(files.mappings[0].data_source, "Store");

    let refused = assistant.edit_source("Store", named(" ")).unwrap_err();
    assert_eq!(refused.to_string(), "Name required");
}

#[test]
fn a_name_in_use_is_told_only_of_a_shared_source() {
    let fixture = Fixture::new("ai-edit-taken");
    let assistant = assistant(&fixture);
    let mut other = source("other", Engine::Postgres);
    other.profile.password = None;
    assistant.store.save(&other, None).unwrap();
    // Found only when the edit is written: the file is not named after its data source.
    let file = |name| fixture.directory.join(format!("connection-{name}.json"));
    std::fs::copy(file("hidden"), file("misnamed")).unwrap();

    let rename = |name| {
        let edit = SourceEdit {
            name: text(name),
            ..SourceEdit::default()
        };
        assistant.edit_source("shop", edit).unwrap_err().to_string()
    };
    assert_eq!(
        rename("other"),
        "there is already a connection called `other`"
    );
    let unknown = assistant.edit_source("no such", SourceEdit::default());
    let unknown = unknown.unwrap_err().to_string();
    for name in ["hidden", "misnamed"] {
        assert_eq!(rename(name), unknown.replace("no such", name));
    }
    let shop = assistant.store.load("shop").unwrap();
    assert_eq!(shop, source("shop", Engine::Postgres));
}

#[test]
fn only_a_weaker_tls_mode_turns_the_access_off() {
    let fixture = Fixture::new("ai-edit-tls");
    let assistant = assistant(&fixture);
    let tls = |mode| SourceEdit {
        ssl_mode: Some(mode),
        ..SourceEdit::default()
    };
    // The CA file is not the assistant's to choose.
    let other_ca = tls(SslMode::VerifyFull {
        root_cert: Some("other.crt".into()),
    });
    let refused = assistant.edit_source("shop", other_ca);
    assert!(matches!(refused, Err(AiError::Refused(_))));

    // From the weakest to the strongest.
    let modes = |root_cert: Option<&str>| {
        let root_cert = root_cert.map(Into::into);
        [
            SslMode::Disable,
            SslMode::Require,
            SslMode::VerifyCa {
                root_cert: root_cert.clone(),
            },
            SslMode::VerifyFull { root_cert },
        ]
    };
    for (from, before) in modes(Some("ca.crt")).into_iter().enumerate() {
        for (to, asked) in modes(None).into_iter().enumerate() {
            let mut saved = source("tls", Engine::Postgres);
            saved.profile.password = None;
            saved.profile.config.ssl_mode = before.clone();
            assistant.store.save(&saved, None).unwrap();
            let edited = assistant.edit_source("tls", tls(asked)).unwrap();

            let access = if to < from {
                AiAccess::Off
            } else {
                AiAccess::ReadOnly
            };
            assert_eq!(edited.ai_access, access, "{from} to {to}");
            // A mode that had a CA file hands it on.
            let kept = (from >= 2).then_some("ca.crt");
            saved.profile.config.ssl_mode = modes(kept)[to].clone();
            saved.ai_access = access;
            assert_eq!(assistant.store.load("tls").unwrap(), saved);
        }
    }
}

#[test]
fn another_server_or_file_turns_the_access_off() {
    let fixture = Fixture::new("ai-edit-moves");
    let assistant = assistant(&fixture);
    let host = SourceEdit {
        host: text("other.example"),
        ..SourceEdit::default()
    };
    let port = SourceEdit {
        port: Some(5433),
        ..SourceEdit::default()
    };
    let file = SourceEdit {
        database: text("other.sqlite"),
        ..SourceEdit::default()
    };
    for (engine, edit, field) in [
        (Engine::Postgres, host, "host"),
        (Engine::Postgres, port, "port"),
        (Engine::Sqlite, file, "database"),
    ] {
        let mut saved = source("moved", engine);
        saved.profile.password = None;
        saved.profile.config.properties.clear();
        assistant.store.save(&saved, None).unwrap();
        let edited = assistant.edit_source("moved", edit.clone()).unwrap();
        assert_eq!(
            (edited.changed, edited.ai_access),
            (vec![field], AiAccess::Off)
        );
        let written = assistant.store.load("moved").unwrap();
        assert_eq!(written.ai_access, AiAccess::Off, "{field}");
        // From then on it is one the assistant is not told of.
        let again = assistant.edit_source("moved", edit);
        assert!(matches!(again, Err(AiError::NotShared(_))), "{field}");
    }
}

#[test]
fn what_is_refused_changes_nothing() {
    const SECRET: &str = "hunter2";
    let fixture = Fixture::new("ai-edit-refused");
    let assistant = assistant(&fixture);
    let property = |name: &str, value: &str| SourceEdit {
        properties: BTreeMap::from([(name.to_owned(), text(value))]),
        ..SourceEdit::default()
    };
    let none = SourceEdit::default;
    for edit in [
        SourceEdit {
            name: text("postgres://ann:hunter2@db"),
            ..none()
        },
        SourceEdit {
            host: text("ann:hunter2@db"),
            ..none()
        },
        SourceEdit {
            host: text(""),
            ..none()
        },
        SourceEdit {
            database: text("shop password=hunter2"),
            ..none()
        },
        SourceEdit {
            user: text("ann:hunter2"),
            ..none()
        },
        property("password", SECRET),
        property("sslkey", SECRET),
        property("password=hunter2", "1"),
        property("search_path", "password=hunter2"),
        property("search_path", "postgres://ann:hunter2@db"),
        property("statement_timeout", SECRET),
    ] {
        let refused = assistant.edit_source("shop", edit.clone());
        let why = refused.expect_err(&format!("{edit:?}")).to_string();
        assert!(!why.contains(SECRET), "{why}");
    }
    let shop = assistant.store.load("shop").unwrap();
    assert_eq!(shop, source("shop", Engine::Postgres));

    let user = SourceEdit {
        user: text("ann"),
        ..none()
    };
    for name in ["hidden", "no such"] {
        let refused = assistant.edit_source(name, user.clone());
        assert!(matches!(refused, Err(AiError::NotShared(_))), "{name}");
    }
    let hidden = assistant.store.load("hidden").unwrap();
    assert_eq!(hidden.profile, source("hidden", Engine::Postgres).profile);
}

#[test]
fn an_engine_is_given_only_what_it_has() {
    let tls = |mode| SourceEdit {
        ssl_mode: Some(mode),
        ..SourceEdit::default()
    };
    let require = tls(SslMode::Require);
    let verify_ca = tls(SslMode::VerifyCa { root_cert: None });
    let verify_full = tls(SslMode::VerifyFull { root_cert: None });
    let user = SourceEdit {
        user: text("ann"),
        ..SourceEdit::default()
    };
    for (engine, edit) in [
        (Engine::Postgres, &require),
        (Engine::Postgres, &verify_ca),
        (Engine::SqlServer, &require),
        (Engine::SqlServer, &verify_full),
        (Engine::MongoDb, &verify_full),
        (Engine::MySql, &user),
    ] {
        assert!(check(engine, edit).is_ok(), "{engine}");
    }
    for (engine, edit) in [
        (Engine::SqlServer, &verify_ca),
        (Engine::MongoDb, &verify_ca),
        (Engine::MySql, &require),
        (Engine::Sqlite, &require),
        (Engine::Sqlite, &user),
    ] {
        assert!(
            matches!(check(engine, edit), Err(AiError::Refused(_))),
            "{engine}"
        );
    }
}

#[test]
fn a_trusted_certificate_is_dropped_with_its_server_and_excuses_no_weaker_mode() {
    let fixture = Fixture::new("ai-edit-trusted");
    let assistant = assistant(&fixture);
    let mut trusting = source("trusting", Engine::Postgres);
    trusting.profile.password = None;
    trusting.profile.config.trusted_certificate = text("PEM");
    let host = SourceEdit {
        host: text("other.example"),
        ..SourceEdit::default()
    };
    let port = SourceEdit {
        port: Some(1),
        ..SourceEdit::default()
    };
    let weaker = SourceEdit {
        ssl_mode: Some(SslMode::Require),
        ..SourceEdit::default()
    };
    let user = SourceEdit {
        user: text("reader"),
        ..SourceEdit::default()
    };
    for (edit, changed, access) in [
        (host, vec!["host", "trusted_certificate"], AiAccess::Off),
        (port, vec!["port", "trusted_certificate"], AiAccess::Off),
        (weaker, vec!["tls_mode"], AiAccess::Off),
        (user, vec!["user"], AiAccess::ReadOnly),
    ] {
        assistant.store.save(&trusting, None).unwrap();
        let edited = assistant.edit_source("trusting", edit).unwrap();
        let saved = assistant.store.load("trusting").unwrap().profile.config;
        let dropped = changed.contains(&"trusted_certificate");
        assert_eq!(saved.trusted_certificate.is_none(), dropped, "{changed:?}");
        assert_eq!((edited.changed, edited.ai_access), (changed, access));
    }
}
