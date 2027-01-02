use std::path::PathBuf;

use df_driver_api::Engine;
use forge_ssh::{SshAuth, SshConfig};

use super::{bastion, config, copy_data_source, draft_from_clipboard, profile};
use crate::connection::ConnectionProfile;

fn tunnelled() -> ConnectionProfile {
    ConnectionProfile {
        ssh: Some(bastion().into()),
        ddl: None,
        ..profile(config(Engine::Postgres, None))
    }
}

#[test]
fn writes_the_bastion_after_the_tls_mode() {
    let source = ConnectionProfile {
        ssh: Some(
            SshConfig {
                auth: SshAuth::KeyFile(PathBuf::from("keys/id_ed25519")),
                ..bastion()
            }
            .into(),
        ),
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
fn a_bastion_entered_without_a_key_file_says_how() {
    for (auth, name) in [(SshAuth::Password, "password"), (SshAuth::Agent, "agent")] {
        let source = ConnectionProfile {
            ssh: Some(SshConfig { auth, ..bastion() }.into()),
            ..tunnelled()
        };
        let copy = copy_data_source(&source).expect("the engine has a URL");
        let line = format!("ssh-auth: {name}");
        let lines = format!("\nssh-user: jump\n{line}\nssh-known-hosts: known_hosts\n");
        assert!(copy.contains(&lines), "{copy}");

        let other = copy.replace(&line, "ssh-auth: kerberos");
        assert_eq!(draft_from_clipboard(&other, &[]), None);
    }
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
            auth: SshAuth::KeyFile(PathBuf::new()),
            ..bastion()
        },
        SshConfig {
            known_hosts: PathBuf::from("known_hosts\r"),
            ..bastion()
        },
    ];
    for ssh in unwritable {
        let source = ConnectionProfile {
            ssh: Some(ssh.into()),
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
            auth: SshAuth::KeyFile(path.clone()),
            ..bastion()
        },
        SshConfig {
            known_hosts: path.clone(),
            ..bastion()
        },
    ] {
        let source = ConnectionProfile {
            ssh: Some(ssh.into()),
            ddl: None,
            ..tunnelled()
        };
        assert_eq!(copy_data_source(&source), None);
    }
}
