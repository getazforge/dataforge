//! Authentication against a server of the tests' own, which notes what it is sent. The keys
//! are made for each run with `ssh-keygen`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_secrets::Secret;
use russh::keys::{Algorithm, HashAlg, load_secret_key};
use russh::server::{Auth, Config, Handler, VerifiedPublicKey, run_stream};
use tokio::net::TcpListener;

use crate::{SshAuth, SshConfig, SshError, Tunnel};

const PASSWORD: &str = "right password";
const PASSPHRASE: &str = "right passphrase";

/// What the server was sent to authenticate with: a password, or the algorithm of a
/// key's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sent {
    Password(String),
    Signature(Algorithm),
}

/// Takes [`PASSWORD`] and any key.
struct Server(Arc<Mutex<Vec<Sent>>>);

impl Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, russh::Error> {
        self.0
            .lock()
            .unwrap()
            .push(Sent::Password(password.to_owned()));
        Ok(if password == PASSWORD {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, russh::Error> {
        let sent = Sent::Signature(key.algorithm.clone());
        self.0.lock().unwrap().push(sent);
        Ok(Auth::Accept)
    }
}

/// A folder of the test's own, and a server whose host key is in it.
struct Bastion {
    folder: PathBuf,
    port: u16,
    sent: Arc<Mutex<Vec<Sent>>>,
}

impl Bastion {
    async fn start(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("forge-ssh-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let host_key = load_secret_key(make_key(&folder, "host", &["-t", "ed25519"], ""), None);
        let config = Arc::new(Config {
            keys: vec![host_key.unwrap()],
            auth_rejection_time: Duration::ZERO,
            ..Config::default()
        });
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let sent: Arc<Mutex<Vec<Sent>>> = Arc::default();
        let noted = Arc::clone(&sent);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // A client that hangs up at the host key ends its session with an error.
                if let Ok(session) = run_stream(config.clone(), stream, Server(noted.clone())).await
                {
                    tokio::spawn(session);
                }
            }
        });
        Self { folder, port, sent }
    }

    /// Opens a tunnel, accepting the host key the first time.
    async fn open(&self, auth: &SshAuth, secret: Option<&str>) -> Result<Tunnel, SshError> {
        match self.open_strictly(auth, secret).await {
            Err(SshError::UnknownHostKey(key)) => {
                key.accept().unwrap();
                self.open_strictly(auth, secret).await
            }
            opened => opened,
        }
    }

    async fn open_strictly(
        &self,
        auth: &SshAuth,
        secret: Option<&str>,
    ) -> Result<Tunnel, SshError> {
        let config = SshConfig {
            host: "127.0.0.1".to_owned(),
            port: self.port,
            user: "tunnel".to_owned(),
            auth: auth.clone(),
            known_hosts: self.known_hosts(),
        };
        let secret = secret.map(|text| Secret::new(text.to_owned()));
        Tunnel::open(&config, secret, "db", 5432).await
    }

    fn known_hosts(&self) -> PathBuf {
        self.folder.join("known_hosts")
    }

    fn take_sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.sent.lock().unwrap())
    }
}

impl Drop for Bastion {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn make_key(folder: &Path, name: &str, kind: &[&str], passphrase: &str) -> PathBuf {
    let path = folder.join(name);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-C", "test", "-N", passphrase, "-f"])
        .arg(&path)
        .args(kind)
        .status();
    assert!(made.expect("ssh-keygen runs").success());
    path
}

#[tokio::test]
async fn a_password_opens_the_tunnel_and_a_wrong_one_does_not() {
    let bastion = Bastion::start("password").await;

    let opened = bastion.open(&SshAuth::Password, Some(PASSWORD)).await;
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(bastion.take_sent(), [Sent::Password(PASSWORD.to_owned())]);

    let wrong = bastion.open(&SshAuth::Password, Some("hunter2")).await;
    let Err(error @ SshError::PasswordRejected { .. }) = wrong else {
        panic!("expected a rejected password, got {wrong:?}");
    };
    assert!(!format!("{error} {error:?}").contains("hunter2"));

    bastion.take_sent();
    let none = bastion.open(&SshAuth::Password, None).await;
    assert!(
        matches!(none, Err(SshError::PasswordNeeded { .. })),
        "{none:?}"
    );
    assert_eq!(bastion.take_sent(), []);
}

#[tokio::test]
async fn nothing_is_sent_to_an_unknown_or_changed_host() {
    let bastion = Bastion::start("host-key").await;
    let key = make_key(&bastion.folder, "key", &["-t", "ed25519"], PASSPHRASE);
    let kinds = [
        (SshAuth::Password, PASSWORD),
        (SshAuth::KeyFile(key.clone()), PASSPHRASE),
    ];

    for (auth, secret) in &kinds {
        let unknown = bastion.open_strictly(auth, Some(secret)).await;
        assert!(
            matches!(unknown, Err(SshError::UnknownHostKey(_))),
            "{unknown:?}"
        );
    }
    let other = fs::read_to_string(key.with_extension("pub")).unwrap();
    let stored = format!("[127.0.0.1]:{} {other}", bastion.port);
    fs::write(bastion.known_hosts(), stored).unwrap();
    for (auth, secret) in &kinds {
        let changed = bastion.open_strictly(auth, Some(secret)).await;
        assert!(
            matches!(changed, Err(SshError::HostKeyChanged { .. })),
            "{changed:?}"
        );
    }

    assert_eq!(bastion.take_sent(), []);
}

#[tokio::test]
async fn every_kind_of_key_signs_in_with_its_passphrase_or_without_one() {
    let bastion = Bastion::start("keys").await;
    let rsa = Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    };
    let ecdsa = Algorithm::new("ecdsa-sha2-nistp256").unwrap();
    for (name, kind, algorithm) in [
        ("ed25519", &["-t", "ed25519"][..], Algorithm::Ed25519),
        ("ecdsa", &["-t", "ecdsa"], ecdsa.clone()),
        ("rsa", &["-t", "rsa", "-b", "2048"], rsa.clone()),
        ("ecdsa-pkcs8", &["-t", "ecdsa", "-m", "PKCS8"], ecdsa),
        ("rsa-pem", &["-t", "rsa", "-b", "2048", "-m", "PEM"], rsa),
    ] {
        let open = async |key: &Path, secret| {
            let auth = SshAuth::KeyFile(key.to_owned());
            bastion.open(&auth, secret).await
        };
        let plain = make_key(&bastion.folder, name, kind, "");
        // A passphrase the key does not have is ignored.
        for secret in [None, Some(PASSPHRASE)] {
            let opened = open(&plain, secret).await;
            assert!(opened.is_ok(), "{name}: {opened:?}");
        }
        let encrypted = format!("{name}-encrypted");
        let encrypted = make_key(&bastion.folder, &encrypted, kind, PASSPHRASE);
        let opened = open(&encrypted, Some(PASSPHRASE)).await;
        assert!(opened.is_ok(), "{name}: {opened:?}");
        let signature = Sent::Signature(algorithm);
        assert_eq!(bastion.take_sent(), vec![signature; 3], "{name}");

        let wrong = open(&encrypted, Some("hunter2")).await;
        let Err(error @ SshError::WrongPassphrase { .. }) = wrong else {
            panic!("{name}: expected a wrong passphrase, got {wrong:?}");
        };
        assert!(!format!("{error} {error:?}").contains("hunter2"));
        let none = open(&encrypted, None).await;
        assert!(
            matches!(none, Err(SshError::PassphraseNeeded { .. })),
            "{name}: {none:?}"
        );
        assert_eq!(bastion.take_sent(), [], "{name}");
    }
}

#[tokio::test]
async fn a_file_that_is_no_key_is_refused_before_connecting() {
    let bastion = Bastion::start("no-key").await;
    let path = bastion.folder.join("note.txt");
    let open = async || {
        let auth = SshAuth::KeyFile(path.clone());
        bastion.open_strictly(&auth, Some(PASSPHRASE)).await
    };

    let missing = open().await;
    assert!(matches!(missing, Err(SshError::Key { .. })), "{missing:?}");
    fs::write(&path, "not a key").unwrap();
    let other = open().await;
    assert!(matches!(other, Err(SshError::Key { .. })), "{other:?}");
}
