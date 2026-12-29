//! Starts only the `dfaudit` services a run needs. A running container is never
//! recreated, and no other container is touched.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::process::Command;

use super::sources::TLS_SERVICE;

const PROJECT: &str = "dfaudit";

/// The bastion that the SSH tunnel cases go through.
const SSH_SERVICE: &str = "sshd";

/// A new `pg-b` creates its database and loads its seeds before it listens on TCP, and a
/// new bastion downloads its tunnelling mod before it listens at all.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

/// Starts `service`, the TLS server that the `postgres-tls` cases connect to and the SSH
/// bastion.
pub(super) async fn ensure_running(compose_file: &Path, service: &str) -> Result<()> {
    start(compose_file, service).await?;
    start(compose_file, TLS_SERVICE).await?;
    // Over TCP: the server that loads the seeds listens on the Unix socket only.
    wait_until_ready(
        TLS_SERVICE,
        &["pg_isready", "-q", "-h", "127.0.0.1"],
        "a certificate in $DFAUDIT_HOME/certs",
    )
    .await?;
    start(compose_file, SSH_SERVICE).await?;
    wait_until_ready(
        SSH_SERVICE,
        &["nc", "-z", "127.0.0.1", "2222"],
        "a key pair in $DFAUDIT_HOME/ssh",
    )
    .await
}

/// Starts `service` unless its container is already running.
pub(super) async fn start(compose_file: &Path, service: &str) -> Result<()> {
    let container = container_name(service);
    match container_running(&container).await? {
        Some(true) => Ok(()),
        Some(false) => docker(&["start", &container]).await,
        None => {
            let file = compose_file
                .to_str()
                .context("compose file path is not UTF-8")?;
            docker(&["compose", "-p", PROJECT, "-f", file, "up", "-d", service]).await
        }
    }
}

/// Runs `command` inside the service's container.
pub(super) async fn exec(service: &str, command: &[&str]) -> Result<()> {
    let container = container_name(service);
    docker(&[&["exec", container.as_str()], command].concat()).await
}

/// What `command` prints when run inside the service's container. A failure shows what it
/// said, but not the command, which can carry a password.
pub(super) async fn output(service: &str, command: &[&str]) -> Result<String> {
    let output = Command::new("docker")
        .args(["exec", &container_name(service)])
        .args(command)
        .output()
        .await
        .context("running docker")?;
    let printed = String::from_utf8(output.stdout)?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!("{}{}", printed.trim(), said.trim());
    }
    Ok(printed)
}

fn container_name(service: &str) -> String {
    format!("{PROJECT}-{service}")
}

/// Waits until `probe` succeeds inside the service's container.
async fn wait_until_ready(service: &str, probe: &[&str], needs: &str) -> Result<()> {
    let container = container_name(service);
    let started = Instant::now();
    loop {
        let ready = Command::new("docker")
            .args(["exec", &container])
            .args(probe)
            // Some probes report success on every run.
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .context("running docker")?
            .success();
        if ready {
            return Ok(());
        }
        let stopped = container_running(&container).await? != Some(true);
        if stopped || started.elapsed() > STARTUP_TIMEOUT {
            bail!(
                "{container} is not accepting connections; it needs {needs} \
                 (`docker logs {container}`)"
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// `None` when the container does not exist.
async fn container_running(container: &str) -> Result<Option<bool>> {
    let output = Command::new("docker")
        .args(["inspect", "-f", "{{.State.Running}}", container])
        .output()
        .await
        .context("running docker")?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8_lossy(&output.stdout).trim() == "true",
    ))
}

async fn docker(args: &[&str]) -> Result<()> {
    let status = Command::new("docker")
        .args(args)
        .status()
        .await
        .context("running docker")?;
    if !status.success() {
        bail!("`docker {}` failed with {status}", args.join(" "));
    }
    Ok(())
}
