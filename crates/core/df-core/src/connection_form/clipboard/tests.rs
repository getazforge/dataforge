use std::path::PathBuf;

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};
use forge_ssh::SshConfig;

use super::{MARKER, copy_data_source, draft_from_clipboard};
use crate::connection::ConnectionProfile;

fn config(engine: Engine, user: Option<&str>) -> ConnectionConfig {
    ConnectionConfig {
        name: "pg-a".to_owned(),
        engine,
        host: "127.0.0.1".to_owned(),
        host_addr: None,
        port: 55432,
        database: "shop".to_owned(),
        user: user.map(str::to_owned),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
    }
}

fn profile(config: ConnectionConfig) -> ConnectionProfile {
    ConnectionProfile {
        config,
        password: None,
        application_name: None,
        ssh: None,
        ddl: None,
    }
}

fn bastion() -> SshConfig {
    SshConfig {
        host: "bastion.example.test".to_owned(),
        port: 2222,
        user: "jump".to_owned(),
        key_file: PathBuf::from("my keys/id_ed25519: josé "),
        known_hosts: PathBuf::from("known_hosts"),
    }
}

fn tunnelled() -> ConnectionProfile {
    ConnectionProfile {
        ssh: Some(bastion()),
        ddl: None,
        ..profile(config(Engine::Postgres, None))
    }
}

#[test]
fn a_copy_pastes_back_as_the_same_data_source() {
    let users = [None, Some("audit"), Some("ann@corp:ro /?#% josé")];
    for engine in [Engine::Postgres, Engine::MySql, Engine::MariaDb] {
        for user in users {
            for (read_only, ssl_mode) in [
                (false, SslMode::Disable),
                (false, SslMode::Require),
                (true, SslMode::Disable),
                (true, SslMode::Require),
            ] {
                for ssh in [None, Some(bastion())] {
                    let config = ConnectionConfig {
                        read_only,
                        ssl_mode: ssl_mode.clone(),
                        ..config(engine, user)
                    };
                    let source = ConnectionProfile {
                        ssh: ssh.clone(),
                        ..profile(config.clone())
                    };
                    let text = copy_data_source(&source).expect("the engine has a URL");
                    let draft = draft_from_clipboard(&text, &[]).expect("the copy is recognised");
                    assert_eq!(draft.name, config.name, "{text}");
                    assert_eq!(draft.read_only, read_only, "{text}");
                    assert_eq!(draft.ssl_mode, ssl_mode, "{text}");
                    assert_eq!(draft.ssh, ssh, "{text}");
                    assert_eq!(draft.fields.engine, engine, "{text}");
                    assert_eq!(draft.fields.host, config.host, "{text}");
                    assert_eq!(draft.fields.port, config.port, "{text}");
                    assert_eq!(draft.fields.database, config.database, "{text}");
                    assert_eq!(draft.fields.user, config.user, "{text}");
                }
            }
        }
    }
}

fn with_properties(engine: Engine, given: &[(&str, &str)]) -> ConnectionProfile {
    let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    profile(ConnectionConfig {
        properties: given.iter().map(owned).collect(),
        ..config(engine, None)
    })
}

#[test]
fn the_driver_properties_paste_back() {
    let cases = [
        (
            Engine::Postgres,
            &[("search_path", " a=b, josé "), ("connect_timeout", "3")][..],
        ),
        (Engine::MySql, &[("time_zone", "+02:00")]),
        (Engine::MariaDb, &[("lock_wait_timeout", "5")]),
    ];
    for (engine, given) in cases {
        for ssh in [None, Some(bastion())] {
            let source = ConnectionProfile {
                ssh,
                ..with_properties(engine, given)
            };
            let text = copy_data_source(&source).expect("the engine has a URL");
            let pasted = draft_from_clipboard(&text, &[]).map(|draft| draft.properties);
            assert_eq!(pasted, Some(source.config.properties), "{text}");
        }
    }
}

#[test]
fn writes_the_properties_before_read_only() {
    let source = with_properties(Engine::Postgres, &[("timezone", "UTC")]);
    let text = copy_data_source(&source).expect("the engine has a URL");
    assert!(
        text.contains("\ntls: disable\nproperty: timezone=UTC\nread-only: false\n"),
        "{text}"
    );
}

#[test]
fn refuses_a_copy_with_a_property_the_form_would_refuse() {
    let source = with_properties(Engine::Postgres, &[("connect_timeout", "3")]);
    let copy = copy_data_source(&source).expect("the engine has a URL");
    for line in [
        "property: connect_timeout=0\n",
        "property: sslmode=disable\n",
        "property: password=x\n",
        "property: time_zone=UTC\n",
        "property: connect_timeout\n",
        "property:connect_timeout=3\n",
        "property: connect_timeout=3\nproperty: connect_timeout=4\n",
    ] {
        let text = copy.replace("property: connect_timeout=3\n", line);
        assert_eq!(draft_from_clipboard(&text, &[]), None, "{text}");
    }
}

#[test]
fn a_property_that_would_not_paste_back_is_not_copied() {
    for given in [
        ("", "x"),
        ("timezone=a", "x"),
        ("timezone", ""),
        ("timezone", "UTC\nread-only: true"),
    ] {
        let source = with_properties(Engine::Postgres, &[given]);
        assert_eq!(copy_data_source(&source), None, "{given:?}");
    }
}

#[test]
fn writes_one_line_per_member() {
    assert_eq!(
        copy_data_source(&profile(config(Engine::Postgres, Some("audit")))).as_deref(),
        Some(
            "# DataForge data source\nname: pg-a\nengine: PostgreSQL\n\
             url: postgres://audit@127.0.0.1:55432/shop\ntls: disable\nread-only: false\n"
        )
    );
}

#[test]
fn writes_the_bastion_after_the_tls_mode() {
    let source = ConnectionProfile {
        ssh: Some(SshConfig {
            key_file: PathBuf::from("keys/id_ed25519"),
            ..bastion()
        }),
        ddl: None,
        ..profile(config(Engine::Postgres, Some("audit")))
    };
    assert_eq!(
        copy_data_source(&source).as_deref(),
        Some(
            "# DataForge data source\nname: pg-a\nengine: PostgreSQL\n\
             url: postgres://audit@127.0.0.1:55432/shop\ntls: disable\n\
             ssh-host: bastion.example.test\nssh-port: 2222\nssh-user: jump\n\
             ssh-key-file: keys/id_ed25519\nssh-known-hosts: known_hosts\n\
             read-only: false\n"
        )
    );
}

#[test]
fn refuses_a_partial_or_malformed_bastion() {
    let copy = copy_data_source(&tunnelled()).expect("the engine has a URL");
    let lines: Vec<&str> = copy.split_inclusive('\n').collect();
    let (ssh, rest): (Vec<&str>, Vec<&str>) =
        lines.iter().partition(|line| line.starts_with("ssh-"));
    assert_eq!(ssh.len(), 5, "{copy}");

    let mut refused = Vec::new();
    for line in &ssh {
        let key = line.split(':').next().expect("split yields a first part");
        refused.extend([
            // Missing, alone, repeated and empty.
            copy.replace(line, ""),
            format!("{}{line}{}", rest[..5].concat(), rest[5..].concat()),
            copy.replace(line, &line.repeat(2)),
            copy.replace(line, &format!("{key}: \n")),
            copy.replace(line, &format!("{key}\n")),
        ]);
    }
    for port in ["65536", "-1", "+22", "22 ", "ssh"] {
        refused.push(copy.replace("ssh-port: 2222", &format!("ssh-port: {port}")));
    }
    refused.push(copy.replace("ssh-host", "ssh-hostname"));
    refused.push(copy.replace("ssh-user: jump\n", "ssh-user: jump\nssh-password: x\n"));
    refused.push(format!("{}{}", rest.concat(), ssh.concat()));
    for text in refused {
        assert_eq!(draft_from_clipboard(&text, &[]), None, "{text}");
    }
}

#[test]
fn a_bastion_that_would_not_paste_back_is_not_copied() {
    let unwritable = [
        SshConfig {
            host: String::new(),
            ..bastion()
        },
        SshConfig {
            user: "jump\nread-only: true".to_owned(),
            ..bastion()
        },
        SshConfig {
            key_file: PathBuf::new(),
            ..bastion()
        },
        SshConfig {
            known_hosts: PathBuf::from("known_hosts\r"),
            ..bastion()
        },
    ];
    for ssh in unwritable {
        let source = ConnectionProfile {
            ssh: Some(ssh),
            ddl: None,
            ..tunnelled()
        };
        assert_eq!(copy_data_source(&source), None, "{source:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_bastion_path_that_is_not_utf8_is_not_copied() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let path = PathBuf::from(OsString::from_vec(b"keys/\xff".to_vec()));
    for ssh in [
        SshConfig {
            key_file: path.clone(),
            ..bastion()
        },
        SshConfig {
            known_hosts: path.clone(),
            ..bastion()
        },
    ] {
        let source = ConnectionProfile {
            ssh: Some(ssh),
            ddl: None,
            ..tunnelled()
        };
        assert_eq!(copy_data_source(&source), None);
    }
}

#[test]
fn a_copy_never_holds_the_password_or_its_reference() {
    let store = MemoryStore::default();
    let reference = SecretRef::new("secret-ref-7");
    store
        .set(&reference, Secret::new("Audit_pass1!".to_owned()))
        .expect("the memory store takes a secret");
    for ssh in [None, Some(bastion())] {
        for ssl_mode in [SslMode::Disable, SslMode::Require] {
            let source = ConnectionProfile {
                password: Some(reference.clone()),
                ssh: ssh.clone(),
                ..profile(ConnectionConfig {
                    ssl_mode,
                    ..config(Engine::Postgres, Some("audit"))
                })
            };
            let text = copy_data_source(&source).expect("the engine has a URL");
            assert!(!text.contains("Audit_pass1!"), "{text}");
            assert!(!text.contains(reference.id()), "{text}");
        }
    }
}

#[test]
fn writes_the_tls_mode_under_libpqs_name() {
    for (ssl_mode, line) in [
        (SslMode::Disable, "\ntls: disable\n"),
        (SslMode::Require, "\ntls: require\n"),
    ] {
        let config = ConnectionConfig {
            ssl_mode,
            ..config(Engine::Postgres, None)
        };
        let text = copy_data_source(&profile(config)).expect("the engine has a URL");
        assert!(text.contains(line), "{text}");
    }
}

#[test]
fn refuses_a_copy_whose_tls_line_is_missing_or_unknown() {
    let config = ConnectionConfig {
        ssl_mode: SslMode::Require,
        ..config(Engine::Postgres, None)
    };
    let copy = copy_data_source(&profile(config)).expect("the engine has a URL");
    for line in [
        "",
        "tls: \n",
        "tls: prefer\n",
        "tls: verify-ca\ntls-root-cert: \n",
        "tls: verify-full\ntls-root-cert: \n",
        "tls: verify-full\ntls-root-cert=ca.crt\n",
        "tls: require\ntls-root-cert: ca.crt\n",
        "tls: Require\n",
        "tls=require\n",
        "tls: require\ntls: require\n",
    ] {
        let text = copy.replace("tls: require\n", line);
        assert_eq!(draft_from_clipboard(&text, &[]), None, "{text}");
    }
}

#[test]
fn verifying_modes_and_their_ca_file_paste_back() {
    let path = PathBuf::from("certs/CA: año .crt ");
    for ssl_mode in [
        SslMode::VerifyCa { root_cert: None },
        SslMode::VerifyCa {
            root_cert: Some(path.clone()),
        },
        SslMode::VerifyFull { root_cert: None },
        SslMode::VerifyFull {
            root_cert: Some(path),
        },
    ] {
        for ssh in [None, Some(bastion())] {
            let source = ConnectionProfile {
                ssh,
                ..profile(ConnectionConfig {
                    ssl_mode: ssl_mode.clone(),
                    ..config(Engine::Postgres, None)
                })
            };
            let text = copy_data_source(&source).expect("the engine has a URL");
            let pasted = draft_from_clipboard(&text, &[]).map(|draft| (draft.ssl_mode, draft.ssh));
            assert_eq!(pasted, Some((ssl_mode.clone(), source.ssh)), "{text}");
        }
    }
}

#[test]
fn a_ca_file_that_would_not_paste_back_is_not_copied() {
    for path in ["", "ca\n.crt", "ca\r.crt"] {
        let root_cert = Some(PathBuf::from(path));
        for ssl_mode in [
            SslMode::VerifyCa {
                root_cert: root_cert.clone(),
            },
            SslMode::VerifyFull { root_cert },
        ] {
            let config = ConnectionConfig {
                ssl_mode,
                ..config(Engine::Postgres, None)
            };
            assert_eq!(copy_data_source(&profile(config)), None, "{path:?}");
        }
    }
}

#[test]
fn engines_without_a_url_are_not_copied() {
    for engine in [Engine::Sqlite, Engine::SqlServer, Engine::Redis] {
        assert_eq!(
            copy_data_source(&profile(config(engine, None))),
            None,
            "{engine}"
        );
    }
}

#[test]
fn a_line_break_in_the_name_stays_on_its_line() {
    let config = ConnectionConfig {
        name: "a\r\nurl: x".to_owned(),
        ..config(Engine::Postgres, None)
    };
    let text = copy_data_source(&profile(config)).expect("the engine has a URL");
    let name = draft_from_clipboard(&text, &[]).map(|draft| draft.name);
    assert_eq!(name.as_deref(), Some("a  url: x"));
}

#[test]
fn a_pasted_copy_takes_the_first_free_suffix() {
    let text =
        copy_data_source(&profile(config(Engine::Postgres, None))).expect("the engine has a URL");
    let table: [(&[&str], &str); 5] = [
        (&[], "pg-a"),
        (&["pg-b", "pg-a [2]"], "pg-a"),
        (&["pg-a"], "pg-a [2]"),
        (&["pg-a", "pg-a [2]"], "pg-a [3]"),
        (&["pg-a [3]", "pg-a"], "pg-a [2]"),
    ];
    for (taken, expected) in table {
        let name = draft_from_clipboard(&text, taken).map(|draft| draft.name);
        assert_eq!(name.as_deref(), Some(expected), "{taken:?}");
    }
}

#[test]
fn offers_a_draft_for_a_url() {
    let draft = draft_from_clipboard("jdbc:mysql://127.0.0.1:53306/shop", &[]);
    assert_eq!(
        draft.map(|draft| (draft.name, draft.ssl_mode)),
        Some(("shop@127.0.0.1".to_owned(), SslMode::Disable))
    );
}

#[test]
fn accepts_windows_line_endings() {
    let text =
        copy_data_source(&profile(config(Engine::Postgres, None))).expect("the engine has a URL");
    assert!(draft_from_clipboard(&text.replace('\n', "\r\n"), &[]).is_some());
}

#[test]
fn offers_nothing_for_other_text() {
    let copy = copy_data_source(&profile(config(Engine::Postgres, Some("audit"))))
        .expect("the engine has a URL");
    let almost = [
        copy.replace(MARKER, "# DataForge data sources"),
        copy.replace(MARKER, "#DataSourceSettings#"),
        format!("\n{copy}"),
        format!("{copy}password: x\n"),
        format!("{copy}{copy}"),
        copy.replace("name: pg-a", "name: "),
        copy.replace("name: pg-a\n", ""),
        copy.replace("engine: PostgreSQL", "engine: MySQL"),
        copy.replace("engine: ", "engine="),
        copy.replace("audit@", "audit:x@"),
        copy.replace("url: postgres://", "url: http://"),
        copy.replace("read-only: false", "read-only: no"),
        copy.replace("read-only: false\n", ""),
    ];
    let other = [
        "",
        MARKER,
        "shop",
        "select * from shop",
        "https://example.test",
    ];
    for text in almost.iter().map(String::as_str).chain(other) {
        assert_eq!(draft_from_clipboard(text, &[]), None, "{text}");
    }
}
