//! Runs a tool as a child process, with no shell in between, through the profile's SSH
//! tunnel if it has one.

use std::ffi::OsStr;
use std::process::Stdio;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, SslMode};
use forge_secrets::SecretStore;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;

use super::command::ToolCommand;
use super::private_file::PrivateFile;
use super::{Messages, NO_FILE};
use crate::connection::{password, through};
use crate::{ConnectionProfile, CoreError};

const REFUSED_TRUSTED: &str = "the PostgreSQL tools cannot be told to trust one certificate: \
     they take the data source's only when it is self-signed, in date and for this host";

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
    /// The tool refused the certificate trusted for the data source.
    pub refused_trusted: bool,
}

impl ToolRun {
    /// What became of what the tool did not run with.
    pub fn notes(&self) -> impl Iterator<Item = String> {
        [
            ("properties left out", &self.left_out),
            ("properties the tool sets itself", &self.overridden),
        ]
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(label, names)| format!("{label}: {}", names.join(", ")))
        .chain(self.refused_trusted.then(|| REFUSED_TRUSTED.to_owned()))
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
    if let SslMode::VerifyCa { root_cert: None } = mode
        && profile.config.trusted_certificate.is_none()
    {
        return Err(CoreError::from(DriverError::new(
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
        Some(ssh) => Some(through(ssh, profile, secrets).await?),
        None => None,
    };
    let config = tunneled
        .as_ref()
        .map_or(&profile.config, |(_, local)| &local.config);
    // The file stays until the tool has exited.
    let (config, trusted) = with_trusted_as_ca(config)?;
    let command = command(&config)?;
    let mut run = finish(&command, child(&command, &config, password), messages).await?;
    if run.exit_code == Some(0) {
        return Ok(run);
    }
    run.refused_trusted = trusted.is_some() && run.stderr.contains("certificate");
    // A tool that did not get through the tunnel only saw its connection close.
    let tunnel_failure = tunneled.and_then(|(tunnel, _)| tunnel.take_failure());
    Err(tunnel_failure.map_or_else(|| CoreError::ToolFailed(Box::new(run)), CoreError::from))
}

/// `config` with the certificate it trusts, if any, as its CA file: libpq cannot be held to
/// one certificate. It makes the checks of the mode besides, so it may refuse what the
/// driver accepts.
fn with_trusted_as_ca(
    config: &ConnectionConfig,
) -> std::io::Result<(ConnectionConfig, Option<PrivateFile>)> {
    let mut config = config.clone();
    let pem = match &config.trusted_certificate {
        Some(pem) if config.ssl_mode != SslMode::Disable => pem,
        _ => return Ok((config, None)),
    };
    let file = PrivateFile::create("trusted.crt", pem)?;
    let root_cert = Some(file.path.clone());
    config.ssl_mode = match config.ssl_mode {
        SslMode::VerifyFull { .. } => SslMode::VerifyFull { root_cert },
        // libpq's `require` checks nothing.
        _ => SslMode::VerifyCa { root_cert },
    };
    Ok((config, Some(file)))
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
        refused_trusted: false,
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
mod tests;
