//! `connect`: open a session on a data source with the given authentication and SSL mode,
//! directly or through an SSH bastion.

use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow};
use df_core::{ConnectionProfile, CoreError, SshAuth, SshConfig, SshError};
use df_driver_api::{DriverError, Engine, ExecOutcome, Session, SslMode};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source", "auth", "ssl_mode", "ssh"])?;
    let mut profile = env.profile(params.str("data_source")?)?;
    match params.opt_str("auth")?.unwrap_or("password") {
        "password" => {}
        "none" => {
            profile.config.user = None;
            profile.password = None;
        }
        other => {
            return Err(OpError::Pending(format!(
                "authentication `{other}` is not implemented yet"
            )));
        }
    }
    if let Some(name) = params.opt_str("ssl_mode")? {
        profile.config.ssl_mode = name
            .parse::<SslMode>()
            .map_err(|err| OpError::Pending(err.message))?;
    }
    if params.has("ssh") {
        return through_ssh(env, case, &params.mapping("ssh")?, profile).await;
    }
    let mut session = df_core::open_session(&profile, env.secrets.as_ref()).await?;
    // Only PostgreSQL is asked: elsewhere the report line stays unchecked.
    let encrypted = match profile.config.engine {
        Engine::Postgres => Some(is_encrypted(session.as_mut()).await?),
        _ => None,
    };

    let report = report_checks(case, |line| match line {
        "the session is encrypted" => encrypted.map(|encrypted| {
            Check::new(
                encrypted,
                format!("the server reports pg_stat_ssl.ssl = {encrypted} for this session"),
            )
        }),
        _ => None,
    });
    Ok(OpOutcome {
        sent: session.take_sent(),
        report,
        state_session: Some(session),
        ..OpOutcome::default()
    })
}

/// What the server says about the session's own connection.
async fn is_encrypted(session: &mut dyn Session) -> Result<bool, DriverError> {
    let sql = "select ssl from pg_stat_ssl where pid = pg_backend_pid()";
    let ExecOutcome::Rows(set) = session.execute(sql, 1).await? else {
        return Ok(false);
    };
    Ok(set.rows.first().and_then(|row| row[0].as_deref()) == Some("t"))
}

/// Connects through the bastion the way a user meets it: an unknown host key to accept, a
/// working connection, then a stored key that no longer matches.
async fn through_ssh(
    env: &Env,
    case: &Case,
    ssh: &Params<'_>,
    mut profile: ConnectionProfile,
) -> OpResult {
    ssh.only(&["host", "port", "user", "auth"])?;
    let auth = ssh.str("auth")?;
    if auth != "key" {
        return Err(OpError::Pending(format!(
            "SSH authentication `{auth}` is not implemented yet"
        )));
    }
    // A directory of its own, so that anything else written there shows.
    let dir = env.work_dir.join(format!("ssh-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    let key_file = audit_home()?.join("ssh/id_ed25519");
    let config = SshConfig {
        host: ssh.str("host")?.to_owned(),
        port: u16::try_from(ssh.u64("port")?).context("the SSH port is out of range")?,
        user: ssh.str("user")?.to_owned(),
        auth: SshAuth::KeyFile(key_file.clone()),
        known_hosts: dir.join("known_hosts"),
    };
    // The database as the bastion sees it: data sources are named after their service.
    profile.config.host = profile.config.name.clone();
    profile.config.port = 5432;
    profile.ssh = Some(config.clone().into());
    let outcome = check_tunnel(env, case, &profile, &config, &key_file).await;
    std::fs::remove_dir_all(&dir)?;
    outcome
}

async fn check_tunnel(
    env: &Env,
    case: &Case,
    profile: &ConnectionProfile,
    config: &SshConfig,
    key_file: &Path,
) -> OpResult {
    let secrets = env.secrets.as_ref();
    let unknown = match df_core::open_session(profile, secrets).await {
        Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) => unknown,
        other => return Err(anyhow!("expected an unknown host key, got {other:?}").into()),
    };
    let fingerprint = unknown.fingerprint();
    let untouched = !config.known_hosts.exists();
    unknown.accept()?;
    let stored = std::fs::read_to_string(&config.known_hosts)?;
    let entry = format!("[{}]:{} ssh-ed25519 ", config.host, config.port);
    let files = std::fs::read_dir(parent(&config.known_hosts)?)?.count();
    let stored_only_there =
        files == 1 && stored.trim().lines().count() == 1 && stored.trim().starts_with(&entry);

    let tested = df_core::test_connection(profile, secrets).await;
    let mut session = df_core::open_session(profile, secrets).await?;

    // Another valid key in place of the server's: the client's own.
    let other = std::fs::read_to_string(key_file.with_extension("pub"))?;
    let tampered = format!("[{}]:{} {other}", config.host, config.port);
    std::fs::write(&config.known_hosts, &tampered)?;
    let blocked = df_core::open_session(profile, secrets).await;
    let kept = std::fs::read_to_string(&config.known_hosts)? == tampered;

    let report = report_checks(case, |line| match line {
        "the connection test succeeds through the tunnel" => Some(Check::new(
            tested
                .as_ref()
                .is_ok_and(|info| info.product == "PostgreSQL"),
            format!("app reports: {tested:?}"),
        )),
        "an unknown host key is shown with its fingerprint and stored only in the application's own known-hosts file" => {
            Some(Check::new(
                fingerprint.starts_with("SHA256:") && untouched && stored_only_there,
                format!(
                    "shown {fingerprint}; nothing written before accepting: {untouched}; \
                     {files} file(s) after it, holding {stored:?}"
                ),
            ))
        }
        "a changed host key blocks the connection with a warning" => Some(Check::new(
            kept && matches!(
                &blocked,
                Err(CoreError::Ssh(err @ SshError::HostKeyChanged { offered, .. }))
                    if *offered == fingerprint && err.to_string().starts_with("WARNING")
            ),
            format!("app reports: {blocked:?}; stored key left as it was: {kept}"),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        sent: session.take_sent(),
        report,
        // Opened before the key was replaced: the tunnel lives as long as the session.
        state_session: Some(session),
        ..OpOutcome::default()
    })
}

fn parent(file: &Path) -> anyhow::Result<&Path> {
    file.parent()
        .with_context(|| format!("{} has no directory", file.display()))
}

/// Where the audit stack keeps its certificates and keys (see `docker-compose.yml`).
fn audit_home() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DFAUDIT_HOME") {
        return Ok(dir.into());
    }
    let home = std::env::var_os("HOME").context("neither DFAUDIT_HOME nor HOME is set")?;
    Ok(PathBuf::from(home).join(".cache/dataforge-audit"))
}
