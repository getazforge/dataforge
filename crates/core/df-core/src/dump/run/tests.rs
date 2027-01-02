use std::net::Ipv4Addr;

use df_driver_api::{ConnectionConfig, Engine};
use forge_secrets::{MemoryStore, Secret, SecretRef};

use super::*;
use crate::dump::{
    DumpFormat, DumpOptions, RestoreOptions, command_line, dump, read_script, restore,
};

const PASSWORD: &str = "s3cret-Pass";

fn profile() -> (ConnectionProfile, MemoryStore) {
    let secrets = MemoryStore::default();
    let reference = SecretRef::new("shop");
    secrets
        .set(&reference, Secret::new(PASSWORD.to_owned()))
        .expect("the memory store accepts any secret");
    let profile = ConnectionProfile {
        config: ConnectionConfig {
            name: "shop".to_owned(),
            engine: Engine::Postgres,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port: 5432,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: Some(reference),
        application_name: None,
        ssh: None,
        ddl: None,
    };
    (profile, secrets)
}

#[test]
fn the_password_goes_in_the_environment_only() {
    let (profile, _) = profile();
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    let command = crate::dump::command::dump(&profile.config, &options);
    let child = child(&command, &profile.config, Some(PASSWORD));
    let child = child.as_std();
    assert!(
        child
            .get_envs()
            .any(|env| env == (OsStr::new("PGPASSWORD"), Some(OsStr::new(PASSWORD))))
    );
    assert!(
        child
            .get_args()
            .all(|arg| !arg.to_string_lossy().contains(PASSWORD))
    );
    assert!(!command.shown().contains(PASSWORD));
}

#[test]
fn the_tls_mode_goes_in_the_environment_only() {
    let (profile, _) = profile();
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    let command = crate::dump::command::dump(&profile.config, &options);
    let verify_ca = SslMode::VerifyCa {
        root_cert: Some("certs/my ca.crt".into()),
    };
    let verify_full = SslMode::VerifyFull {
        root_cert: Some("certs/my ca.crt".into()),
    };
    let system_roots = SslMode::VerifyFull { root_cert: None };
    for (ssl_mode, expected, root_cert) in [
        (SslMode::Disable, "disable", None),
        (SslMode::Require, "require", None),
        (verify_ca, "verify-ca", Some("certs/my ca.crt")),
        (verify_full, "verify-full", Some("certs/my ca.crt")),
        (system_roots, "verify-full", Some("system")),
    ] {
        let config = ConnectionConfig {
            ssl_mode,
            ..profile.config.clone()
        };
        let child = child(&command, &config, None);
        let child = child.as_std();
        let env = |name| {
            let mut envs = child.get_envs();
            envs.find_map(|(key, value)| (key == name).then_some(value).flatten())
        };
        assert_eq!(env("PGSSLMODE"), Some(OsStr::new(expected)));
        assert_eq!(env("PGSSLROOTCERT"), root_cert.map(OsStr::new));
        assert!(
            child
                .get_args()
                .all(|arg| !arg.to_string_lossy().contains("sslmode"))
        );
    }
}

#[test]
fn a_trusted_certificate_is_the_ca_file_of_a_mode_that_checks_it() {
    let (mut profile, _) = profile();
    profile.config.trusted_certificate = Some("PEM".to_owned());
    let root_cert = Some("other-ca.crt".into());
    for (ssl_mode, expected) in [
        (SslMode::Require, "verify-ca"),
        (SslMode::VerifyCa { root_cert: None }, "verify-ca"),
        (SslMode::VerifyFull { root_cert }, "verify-full"),
    ] {
        profile.config.ssl_mode = ssl_mode;
        assert!(check(&profile).is_ok());
        let (config, file) = with_trusted_as_ca(&profile.config).expect("a temporary file");
        let file = file.expect("the certificate");
        let (SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert }) =
            &config.ssl_mode
        else {
            panic!("{} checks nothing", config.ssl_mode);
        };
        assert_eq!(config.ssl_mode.to_string(), expected);
        assert_eq!(root_cert.as_ref(), Some(&file.path));
        let written = std::fs::read_to_string(&file.path).expect("it is written");
        assert_eq!(written, "PEM");
    }
    // There is no certificate to check.
    profile.config.ssl_mode = SslMode::Disable;
    let (config, file) = with_trusted_as_ca(&profile.config).expect("nothing to write");
    assert!(config.ssl_mode == SslMode::Disable && file.is_none());
}

#[test]
fn the_address_to_dial_goes_in_the_environment_only() {
    let (mut profile, _) = profile();
    profile.config.host = "db.internal".to_owned();
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    for (host_addr, expected) in [
        (None, None),
        (Some(Ipv4Addr::LOCALHOST.into()), Some("127.0.0.1")),
    ] {
        profile.config.host_addr = host_addr;
        let command = crate::dump::command::dump(&profile.config, &options);
        let child = child(&command, &profile.config, None);
        let child = child.as_std();
        let mut envs = child.get_envs();
        let value = envs.find_map(|(key, value)| (key == "PGHOSTADDR").then_some(value)?);
        assert_eq!(value, expected.map(OsStr::new));
        assert!(child.get_args().any(|arg| arg == "--host=db.internal"));
    }
}

#[test]
fn no_inherited_setting_reaches_the_tool() {
    for name in [
        "PGPASSWORD",
        "PGSERVICE",
        "PGSSLROOTCERT",
        "PGOPTIONS",
        "pghostaddr",
    ] {
        assert!(is_libpq_variable(OsStr::new(name)), "{name}");
    }
    for name in ["PATH", "HOME", "XPG", "LANG"] {
        assert!(!is_libpq_variable(OsStr::new(name)), "{name}");
    }
    let (profile, _) = profile();
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    let command = crate::dump::command::dump(&profile.config, &options);
    let child = child(&command, &profile.config, None);
    let mut envs = child.as_std().get_envs();
    assert!(envs.any(|env| env == (OsStr::new("PGPASSFILE"), Some(OsStr::new(NO_FILE)))));
}

#[tokio::test]
async fn a_non_zero_exit_is_an_error_carrying_the_output() {
    let (mut profile, secrets) = profile();
    profile.config.properties = vec![("statement_timeout".into(), "500".into())];
    let mut options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    // Cargo exists wherever tests run, and rejects pg_dump's arguments.
    options.tool = env!("CARGO").into();
    let mut told = Vec::new();
    let Err(err) = dump(&profile, &secrets, &options, &mut |line| {
        told.push(line.to_owned())
    })
    .await
    else {
        panic!("a bad argument must fail");
    };
    let shown = err.to_string();
    let CoreError::ToolFailed(run) = err else {
        panic!("expected a failed tool, got {shown}");
    };
    assert_ne!(run.exit_code, Some(0));
    assert!(run.stderr.contains("--host"), "{}", run.stderr);
    assert!(shown.contains(run.stderr.trim_end()));
    // After the line that says which file the tool writes.
    assert_eq!(told[1..].join("\n"), run.stderr.trim_end());
    assert!(shown.contains("\nproperties the tool sets itself: statement_timeout\n"));
    assert!(!shown.contains(PASSWORD));
}

/// Stands for a tool that writes part of its file and then fails, goes on or ends well.
#[cfg(unix)]
#[tokio::test]
async fn a_failed_or_stopped_dump_leaves_the_old_file_alone() {
    let folder = std::env::temp_dir().join(format!("df-dump-tool-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a writable temporary directory");
    let chosen = folder.join("out.sql");
    std::fs::write(&chosen, "older dump").expect("a writable folder");
    let (profile, secrets) = profile();
    let mut options = DumpOptions::new(DumpFormat::Plain, "catalog", &chosen);
    options.tool = folder.join("tool");
    let script = |end: &str| {
        let text = format!(
            "#!/bin/sh\nfor a; do case $a in --file=*) echo part >\"${{a#--file=}}\";; esac; done\n\
             echo wrote\n{end}\n"
        );
        // Written by another process: a test forking meanwhile would inherit this one's
        // open file, and a file open for writing cannot be run.
        let written = std::process::Command::new("sh")
            .args(["-c", r#"printf %s "$1" >"$0" && chmod 700 "$0""#])
            .arg(&options.tool)
            .arg(text)
            .status();
        assert!(written.is_ok_and(|status| status.success()));
    };
    let content = || std::fs::read_to_string(&chosen).expect("the chosen file");
    let files = || {
        std::fs::read_dir(&folder)
            .expect("the test's folder")
            .count()
    };

    script("exit 1");
    let failed = dump(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(
        matches!(failed, Err(CoreError::ToolFailed(_))),
        "{failed:?}"
    );
    // The file and the tool.
    assert_eq!((content().as_str(), files()), ("older dump", 2));

    script("exec sleep 60");
    let wrote = tokio::sync::Notify::new();
    let mut tell = |line: &str| {
        if line == "wrote" {
            wrote.notify_one();
        }
    };
    tokio::select! {
        run = dump(&profile, &secrets, &options, &mut tell) => panic!("it sleeps: {run:?}"),
        () = wrote.notified() => {}
    }
    assert_eq!((content().as_str(), files()), ("older dump", 2));

    script("exit 0");
    dump(&profile, &secrets, &options, &mut |_| {})
        .await
        .expect("the tool ends well");
    assert_eq!((content().as_str(), files()), ("part\n", 2));
    std::fs::remove_dir_all(folder).expect("removable");
}

#[tokio::test]
async fn a_missing_tool_is_reported_by_name() {
    let (profile, secrets) = profile();
    let mut options = RestoreOptions::new(DumpFormat::Custom, "copy", "in.dump");
    options.tool = "no-such-pg-restore".into();
    let result = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(
        matches!(result, Err(CoreError::ToolNotStarted { ref tool, .. }) if tool == "no-such-pg-restore")
    );
}

#[tokio::test]
async fn verify_ca_without_a_ca_file_starts_no_tool() {
    let (mut profile, secrets) = profile();
    let mut options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    options.tool = "no-such-pg-dump".into();
    profile.config.ssl_mode = SslMode::VerifyCa { root_cert: None };
    let result = dump(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(
        matches!(result, Err(CoreError::Driver(ref err)) if err.kind == ErrorKind::Unsupported)
    );
}

#[test]
fn a_source_made_from_files_has_nothing_to_dump() {
    let (mut profile, _) = profile();
    profile.ddl = Some(crate::DdlSource::default());
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", "out.sql");
    let result = command_line(&profile, &options);
    assert!(
        matches!(result, Err(CoreError::Driver(ref err)) if err.kind == ErrorKind::Unsupported)
    );
}

#[tokio::test]
async fn a_read_only_connection_refuses_to_restore() {
    let (mut profile, secrets) = profile();
    profile.config.read_only = true;
    let options = RestoreOptions::new(DumpFormat::Plain, "copy", "in.sql");
    let result = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(result, Err(CoreError::ReadOnly(_))));
}

#[tokio::test]
async fn an_unsafe_script_starts_no_tool() {
    let (profile, secrets) = profile();
    let file = std::env::temp_dir().join(format!("df-unsafe-{}.sql", std::process::id()));
    std::fs::write(&file, "select 1;\n\\! id\n").expect("a writable folder");
    let mut options = RestoreOptions::new(DumpFormat::Plain, "copy", &file);
    options.tool = "no-such-psql".into();
    let result = restore(&profile, &secrets, &options, &mut |_| {}).await;
    std::fs::remove_file(&file).expect("it was written");
    assert!(matches!(
        result,
        Err(CoreError::UnsafeScript { line: 2, .. })
    ));
}

#[tokio::test]
async fn a_script_that_changed_since_it_was_read_starts_no_tool() {
    let (profile, secrets) = profile();
    let file = std::env::temp_dir().join(format!("df-changed-{}.sql", std::process::id()));
    std::fs::write(&file, "\\connect a\n").expect("a writable folder");
    let mut options = RestoreOptions::new(DumpFormat::Plain, "copy", &file);
    options.tool = "no-such-psql".into();
    let script = read_script(Engine::Postgres, &options).await;
    options.script = script.expect("it is safe");
    let same = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(same, Err(CoreError::ToolNotStarted { .. })));

    std::fs::write(&file, "\\connect other\n").expect("a writable folder");
    let longer = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(longer, Err(CoreError::ScriptChanged(_))));

    std::fs::remove_file(&file).expect("it was written");
    let gone = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(gone, Err(CoreError::ScriptChanged(_))));
}
