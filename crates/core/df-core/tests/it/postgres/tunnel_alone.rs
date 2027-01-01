//! The test of a tunnel through a real SSH bastion, without a session of the database. It runs
//! when `DF_TEST_SSH_PORT` is set, with the variables of `ddl_tunnel.rs`, and is skipped
//! otherwise.
//!
//! No test here fails to sign in: OpenSSH then refuses this machine for a while, and with it the
//! other tests. `forge-ssh` tries that against a server of its own.

use std::path::{Path, PathBuf};
use std::process::Command;

use df_core::connection::test_tunnel;
use df_core::{ConnectionProfile, CoreError, SshAuth, SshError};
use forge_secrets::MemoryStore;

use super::ddl_tunnel::profile;

/// Set where an agent of the test's own runs.
const WITH_AGENT: &str = "DF_TEST_WITH_AGENT";

/// A folder of the test's own and the profile through the bastion, unless there is none.
fn setup(test: &str) -> Option<(PathBuf, ConnectionProfile)> {
    let Ok(ssh_port) = std::env::var("DF_TEST_SSH_PORT") else {
        eprintln!("DF_TEST_SSH_PORT is not set; skipping");
        return None;
    };
    let name = format!("{test}-{}", std::process::id());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut profile, _) = profile(&ssh_port, &dir);
    // Whoever logs in to the database fails.
    profile.config.user = Some("nobody".to_owned());
    Some((dir, profile))
}

/// The test of `profile`'s tunnel. The database's password is not in the store.
async fn tested(profile: &ConnectionProfile) -> Result<(), SshError> {
    let ssh = profile.ssh.as_ref().expect("it has a bastion");
    match test_tunnel(ssh, profile, &MemoryStore::default()).await {
        Err(CoreError::Ssh(err)) => Err(err),
        other => {
            other.expect("only the tunnel can fail");
            Ok(())
        }
    }
}

async fn accept_host_key(profile: &ConnectionProfile) {
    let first = tested(profile).await;
    let Err(SshError::UnknownHostKey(unknown)) = first else {
        panic!("expected an unknown host key, got {first:?}");
    };
    unknown.accept().unwrap();
}

fn make_key(dir: &Path, name: &str) -> PathBuf {
    let key = dir.join(name);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status();
    assert!(made.expect("ssh-keygen runs").success());
    key
}

#[tokio::test]
async fn each_failure_of_the_tunnel_is_told_apart() {
    let Some((dir, profile)) = setup("tunnel_alone") else {
        return;
    };
    let other = |change: &dyn Fn(&mut ConnectionProfile)| {
        let mut other = profile.clone();
        change(&mut other);
        other
    };
    accept_host_key(&profile).await;
    tested(&profile).await.unwrap();

    let refused = tested(&other(&|of| of.config.port = 1)).await;
    assert!(
        matches!(refused, Err(SshError::Forward { .. })),
        "{refused:?}"
    );

    let absent = tested(&other(&|of| of.ssh.as_mut().unwrap().server.port = 1)).await;
    assert!(
        matches!(absent, Err(SshError::Connect { .. })),
        "{absent:?}"
    );

    let known_hosts = dir.join("known_hosts");
    let stored = std::fs::read_to_string(&known_hosts).unwrap();
    let host = stored.split(' ').next().unwrap();
    let key = make_key(&dir, "other");
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    std::fs::write(&known_hosts, format!("{host} {public}")).unwrap();
    let changed = tested(&profile).await;
    assert!(
        matches!(changed, Err(SshError::HostKeyChanged { .. })),
        "{changed:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Runs itself again under an agent of its own, which the environment names.
#[tokio::test]
async fn the_agents_key_enters_the_bastion() {
    let Some((dir, mut profile)) = setup("tunnel_agent") else {
        return;
    };
    if std::env::var_os(WITH_AGENT).is_none() {
        std::fs::remove_dir_all(&dir).unwrap();
        let name = "postgres::tunnel_alone::the_agents_key_enters_the_bastion";
        let run = Command::new("ssh-agent")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(WITH_AGENT, "1")
            .output()
            .expect("ssh-agent runs");
        // A name that matches nothing also succeeds.
        let ran = String::from_utf8_lossy(&run.stdout).contains("1 passed");
        assert!(run.status.success() && ran, "{run:?}");
        return;
    }
    let server = &mut profile.ssh.as_mut().unwrap().server;
    let SshAuth::KeyFile(key) = std::mem::replace(&mut server.auth, SshAuth::Agent) else {
        panic!("it takes a key file");
    };
    accept_host_key(&profile).await;

    let added = Command::new("ssh-add").arg("-q").arg(key).status();
    assert!(added.expect("ssh-add runs").success());
    tested(&profile).await.unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
