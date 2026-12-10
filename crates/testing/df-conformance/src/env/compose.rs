//! Starts only the `dfaudit` services a run needs. A running container is never
//! recreated, and no other container is touched.

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

const PROJECT: &str = "dfaudit";

pub(super) async fn ensure_running(compose_file: &Path, service: &str) -> Result<()> {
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
