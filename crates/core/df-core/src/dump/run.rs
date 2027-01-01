//! Runs a tool as a child process, with no shell in between, through the profile's SSH
//! tunnel if it has one.

use std::ffi::OsStr;
use std::process::Stdio;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, SslMode};
use forge_secrets::SecretStore;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;

use super::command::ToolCommand;
use super::{Messages, NO_FILE};
use crate::connection::{password, through};
use crate::{ConnectionProfile, CoreError};

/// One finished run of a tool, as shown to the user.
#[derive(Clone, Debug)]
pub struct ToolRun {
    pub command_line: String,
    /// `None` when a signal ended the process.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// The connection's properties the tool could not take.
    pub left_out: Vec<String>,
    /// The connection's properties the tool replaced with its own settings.
    pub overridden: Vec<String>,
}

impl ToolRun {
    /// What became of the connection's properties the tool did not run with.
    pub fn notes(&self) -> impl Iterator<Item = String> {
        [
            ("properties left out", &self.left_out),
            ("properties the tool sets itself", &self.overridden),
        ]
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(label, names)| format!("{label}: {}", names.join(", ")))
    }
}

impl std::fmt::Display for ToolRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.exit_code {
            Some(code) => write!(f, "`{}` exited with code {code}", self.command_line)?,
            None => write!(f, "`{}` was stopped by a signal", self.command_line)?,
        }
        for note in self.notes() {
            write!(f, "\n{note}")?;
        }
        for output in [&self.stdout, &self.stderr] {
            if !output.is_empty() {
                write!(f, "\n{}", output.trim_end())?;
            }
        }
        Ok(())
    }
}

/// Refuses the TLS mode the PostgreSQL tools would not check as the driver does.
pub(super) fn check(profile: &ConnectionProfile) -> Result<(), CoreError> {
    // libpq takes the system's roots with the name check only. Without a file it would look
    // for one of its own, which the driver never does.
    let mode = &profile.config.ssl_mode;
    if let SslMode::VerifyCa { root_cert: None } = mode {
        return Err(CoreError::Driver(DriverError::new(
            ErrorKind::Unsupported,
            format!("the PostgreSQL tools need a CA file for {mode}"),
        )));
    }
    Ok(())
}

/// Runs the tool for `profile`. `command` builds its command line from the address it has
/// to connect to, right before it starts. Dropping the future kills the tool and closes
/// the tunnel.
pub(super) async fn run(
    command: impl FnOnce(&ConnectionConfig) -> Result<ToolCommand, CoreError>,
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    check(profile)?;
    let password = password(profile, secrets)?;
    let password = password.as_deref().map(String::as_str);
    // Held until the tool has exited.
    let tunneled = match &profile.ssh {
        Some(ssh) => Some(through(ssh, profile).await?),
        None => None,
    };
    let config = tunneled
        .as_ref()
        .map_or(&profile.config, |(_, local)| &local.config);
    let command = command(config)?;
    let run = finish(&command, child(&command, config, password), messages).await?;
    if run.exit_code == Some(0) {
        return Ok(run);
    }
    // A tool that did not get through the tunnel only saw its connection close.
    let tunnel_failure = tunneled.and_then(|(tunnel, _)| tunnel.take_failure());
    Err(tunnel_failure.map_or_else(|| CoreError::ToolFailed(Box::new(run)), CoreError::from))
}

/// Runs `child` to its end and reports it, whatever its exit code.
pub(super) async fn finish(
    command: &ToolCommand,
    mut child: Command,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    child.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = child.spawn().map_err(|source| CoreError::ToolNotStarted {
        tool: command.program.display().to_string(),
        source,
    })?;
    let (stdout, stderr) = match (child.stdout.take(), child.stderr.take()) {
        (Some(stdout), Some(stderr)) => read(stdout, stderr, messages).await?,
        // Both were just asked for.
        _ => Default::default(),
    };
    Ok(ToolRun {
        command_line: command.shown(),
        exit_code: child.wait().await?.code(),
        stdout,
        stderr,
        left_out: command.left_out.clone(),
        overridden: command.overridden.clone(),
    })
}

/// Reads both to their end, handing on each line as it comes.
async fn read(
    stdout: impl AsyncRead + Unpin,
    stderr: impl AsyncRead + Unpin,
    messages: Messages<'_>,
) -> std::io::Result<(String, String)> {
    let mut output = BufReader::new(stdout).split(b'\n');
    let mut errors = BufReader::new(stderr).split(b'\n');
    let (mut output_text, mut error_text) = (String::new(), String::new());
    let (mut output_open, mut errors_open) = (true, true);
    while output_open || errors_open {
        let (line, text, open) = tokio::select! {
            line = output.next_segment(), if output_open => {
                (line?, &mut output_text, &mut output_open)
            }
            line = errors.next_segment(), if errors_open => {
                (line?, &mut error_text, &mut errors_open)
            }
        };
        let Some(line) = line else {
            *open = false;
            continue;
        };
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end_matches('\r');
        messages(line);
        text.push_str(line);
        text.push('\n');
    }
    Ok((output_text, error_text))
}

/// Whether libpq may read the environment variable. Inherited, one could replace what the
/// connection says: its address, its TLS mode, or a password when the profile has none.
fn is_libpq_variable(name: &OsStr) -> bool {
    name.to_string_lossy()
        .to_ascii_uppercase()
        .starts_with("PG")
}

fn child(command: &ToolCommand, config: &ConnectionConfig, password: Option<&str>) -> Command {
    let mut child = Command::new(&command.program);
    for (name, _) in std::env::vars_os() {
        if is_libpq_variable(&name) {
            child.env_remove(name);
        }
    }
    child
        .args(&command.args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        // Always set: libpq's own default is `prefer`, which the driver never uses.
        .env("PGSSLMODE", config.ssl_mode.to_string())
        // The user's own `.pgpass` would answer for a profile without a password.
        .env("PGPASSFILE", NO_FILE);
    if let Some(address) = config.host_addr {
        // libpq dials this and checks the certificate against `--host`.
        child.env("PGHOSTADDR", address.to_string());
    }
    match &config.ssl_mode {
        SslMode::VerifyCa {
            root_cert: Some(path),
        }
        | SslMode::VerifyFull {
            root_cert: Some(path),
        } => {
            child.env("PGSSLROOTCERT", path);
        }
        // libpq's name for the system's roots since version 16. An older one looks for a
        // file called so, and refuses to connect without it.
        SslMode::VerifyFull { root_cert: None } => {
            child.env("PGSSLROOTCERT", "system");
        }
        SslMode::Disable | SslMode::Require | SslMode::VerifyCa { root_cert: None } => {}
    }
    if let Some(password) = password {
        child.env("PGPASSWORD", password);
    }
    child
}

#[cfg(test)]
mod tests {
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
        assert_eq!(told.join("\n"), run.stderr.trim_end());
        assert!(shown.contains("\nproperties the tool sets itself: statement_timeout\n"));
        assert!(!shown.contains(PASSWORD));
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
}
