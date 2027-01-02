//! Signing in with OpenSSH's agent, started for each test with keys made for it.

use std::process::Child;

use russh::keys::load_public_key;

use super::*;
use crate::agent::connect_to;
use crate::auth::Credential;

/// Stops when dropped.
struct Agent {
    process: Child,
    socket: PathBuf,
}

impl Agent {
    async fn start(folder: &Path) -> Self {
        let socket = folder.join("agent");
        let process = Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            // What asks the user to confirm a signature. Without one, the answer is no.
            .env("SSH_ASKPASS", folder.join("no-askpass"))
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ssh-agent runs");
        let agent = Self { process, socket };
        let listening = async {
            while tokio::net::UnixStream::connect(&agent.socket)
                .await
                .is_err()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let started = tokio::time::timeout(Duration::from_secs(10), listening).await;
        started.expect("ssh-agent listens");
        agent
    }

    /// Runs `ssh-add`, whose last argument is a path.
    fn add(&self, options: &[&str], key: &Path) {
        let added = Command::new("ssh-add")
            .arg("-q")
            .args(options)
            .arg(key)
            .env("SSH_AUTH_SOCK", &self.socket)
            .status();
        assert!(added.expect("ssh-add runs").success());
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Bastion {
    /// Opens a tunnel with the keys of `agent`. Its host key is accepted before.
    async fn open_with(&self, agent: &Agent) -> Result<Tunnel, SshError> {
        let connected = connect_to(Some(agent.socket.clone().into())).await?;
        let config = self.config(&SshAuth::Agent);
        Tunnel::open_with(&config, Credential::Agent(connected), "db", 5432).await
    }

    async fn accept_host_key(&self) {
        let opened = self.open(&SshAuth::Password, Some(PASSWORD)).await;
        assert!(opened.is_ok(), "{opened:?}");
        self.take_sent();
    }
}

const ED25519: [&str; 2] = ["-t", "ed25519"];

/// A server that takes only the key called `key`, which it makes.
async fn only(test: &str, max_attempts: usize) -> Bastion {
    let rules = |folder: &Path| {
        let key = make_key(folder, "key", &ED25519, "");
        Rules {
            key: Some(load_public_key(key.with_extension("pub")).unwrap()),
            max_attempts,
            ..Rules::default()
        }
    };
    let bastion = Bastion::start_with(test, rules).await;
    bastion.accept_host_key().await;
    bastion
}

#[tokio::test]
async fn the_keys_are_offered_in_order_until_one_is_taken() {
    let bastion = only("agent-order", 0).await;
    let agent = Agent::start(&bastion.folder).await;
    for name in ["first", "second"] {
        agent.add(&[], &make_key(&bastion.folder, name, &ED25519, ""));
    }
    let refused = bastion.open_with(&agent).await.unwrap_err();
    assert!(
        matches!(refused, SshError::AgentRejected { .. }),
        "{refused:?}"
    );
    assert_eq!(bastion.take_sent(), []);

    agent.add(&[], &bastion.folder.join("key"));
    let opened = bastion.open_with(&agent).await;
    assert!(opened.is_ok(), "{opened:?}");
    // Only the one that is taken signs.
    assert_eq!(bastion.take_sent(), [Sent::Signature(Algorithm::Ed25519)]);
}

#[tokio::test]
async fn the_servers_limit_ends_the_offers_and_is_told() {
    let bastion = only("agent-limit", 2).await;
    let agent = Agent::start(&bastion.folder).await;
    for name in ["first", "second", "third"] {
        agent.add(&[], &make_key(&bastion.folder, name, &ED25519, ""));
    }
    agent.add(&[], &bastion.folder.join("key"));

    let error = bastion.open_with(&agent).await.unwrap_err();

    // The server hangs up at the offer after its limit.
    assert_eq!(
        error.to_string(),
        "the SSH server allows user tunnel no more attempts after 3 of the SSH agent's 4 keys"
    );
    assert_eq!(bastion.take_sent(), []);
}

#[tokio::test]
async fn an_rsa_key_signs_with_sha2() {
    let bastion = Bastion::start("agent-rsa").await;
    bastion.accept_host_key().await;
    let agent = Agent::start(&bastion.folder).await;
    let key = make_key(&bastion.folder, "rsa", &["-t", "rsa", "-b", "2048"], "");
    agent.add(&[], &key);

    let opened = bastion.open_with(&agent).await;

    assert!(opened.is_ok(), "{opened:?}");
    let hash = Some(HashAlg::Sha512);
    let signature = Sent::Signature(Algorithm::Rsa { hash });
    assert_eq!(bastion.take_sent(), [signature]);
}

#[tokio::test]
async fn a_certificate_signs_in_where_its_key_does_not() {
    let rules = |_: &Path| Rules {
        certificates_only: true,
        ..Rules::default()
    };
    let bastion = Bastion::start_with("agent-certificate", rules).await;
    bastion.accept_host_key().await;
    let key = make_key(&bastion.folder, "signed", &ED25519, "");
    let signed = Command::new("ssh-keygen")
        .args(["-q", "-I", "test", "-n", "tunnel", "-s"])
        .args([&bastion.folder.join("host"), &key.with_extension("pub")])
        .status();
    assert!(signed.expect("ssh-keygen runs").success());
    let agent = Agent::start(&bastion.folder).await;
    // Takes the certificate beside it along.
    agent.add(&[], &key);

    let opened = bastion.open_with(&agent).await;

    assert!(opened.is_ok(), "{opened:?}");
    let signature = Sent::Signature(Algorithm::Ed25519);
    assert_eq!(bastion.take_sent(), [signature, Sent::Certificate]);
}

/// Such a key is not even listed to a client that does not say which server it talks to.
#[tokio::test]
async fn a_key_held_for_this_server_alone_is_used() {
    let bastion = only("agent-destination", 0).await;
    let agent = Agent::start(&bastion.folder).await;
    let host = format!("[127.0.0.1]:{}", bastion.port);
    let known_hosts = bastion.known_hosts();
    let known_hosts = known_hosts.to_str().unwrap();
    let key = bastion.folder.join("key");
    agent.add(&["-H", known_hosts, "-h", &host], &key);

    let opened = bastion.open_with(&agent).await;

    assert!(opened.is_ok(), "{opened:?}");
}

#[tokio::test]
async fn a_signature_the_agent_refuses_is_told() {
    let bastion = only("agent-confirm", 0).await;
    let agent = Agent::start(&bastion.folder).await;
    agent.add(&["-c"], &bastion.folder.join("key"));

    let error = bastion.open_with(&agent).await.unwrap_err();

    let expected = "SSH agent: no signature with a key the server takes: Agent failure";
    assert_eq!(error.to_string(), expected);
    assert_eq!(bastion.take_sent(), []);
}

#[tokio::test]
async fn no_agent_or_one_without_keys_is_told() {
    let bastion = Bastion::start("agent-none").await;
    bastion.accept_host_key().await;

    let unset = connect_to(None).await.err().map(|err| err.to_string());
    let expected = "SSH agent: SSH_AUTH_SOCK is not set";
    assert_eq!(unset.as_deref(), Some(expected));

    let gone = bastion.folder.join("gone");
    let error = connect_to(Some(gone.clone().into())).await.err();
    let error = error.expect("nothing is there").to_string();
    let named = format!("SSH agent: {}: ", gone.display());
    assert!(error.starts_with(&named), "{error}");

    let empty = Agent::start(&bastion.folder).await;
    let error = bastion.open_with(&empty).await.unwrap_err();
    assert_eq!(error.to_string(), "SSH agent: it holds no keys");
}
