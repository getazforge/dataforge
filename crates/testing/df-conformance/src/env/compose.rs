//! Starts only the `dfaudit` services a run needs. A running container is never
//! recreated, and no other container is touched.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::process::Command;

use super::sources::TLS_SERVICE;

const PROJECT: &str = "dfaudit";

/// A new `pg-b` creates its database and loads its seeds before it listens on TCP.
const TLS_STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

/// Starts `service` and the TLS server that the `postgres-tls` cases connect to.
pub(super) async fn ensure_running(compose_file: &Path, service: &str) -> Result<()> {
    start(compose_file, service).await?;
    start(compose_file, TLS_SERVICE).await?;
    wait_until_ready(TLS_SERVICE).await
}

async fn start(compose_file: &Path, service: &str) -> Result<()> {
    let container = format!("{PROJECT}-{service}");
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

async fn wait_until_ready(service: &str) -> Result<()> {
    let container = format!("{PROJECT}-{service}");
    let started = Instant::now();
    loop {
        // Over TCP: the server that loads the seeds listens on the Unix socket only.
        let ready = Command::new("docker")
            .args(["exec", &container, "pg_isready", "-q", "-h", "127.0.0.1"])
            .status()
            .await
            .context("running docker")?
            .success();
        if ready {
            return Ok(());
        }
        let stopped = container_running(&container).await? != Some(true);
        if stopped || started.elapsed() > TLS_STARTUP_TIMEOUT {
            bail!(
                "{container} is not accepting connections; it needs a certificate in \
                 $DFAUDIT_HOME/certs (`docker logs {container}`)"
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
