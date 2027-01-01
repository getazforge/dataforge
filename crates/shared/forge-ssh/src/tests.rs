//! Tunnels through a server of the tests' own, which notes what it is sent. The keys are made
//! for each run with `ssh-keygen`.

// The agent is OpenSSH's, which has a socket of the test's own only here: on Windows it is a
// service of the machine.
#[cfg(unix)]
mod agent;
mod reach;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_secrets::Secret;
use russh::keys::{Algorithm, Certificate, HashAlg, PublicKey, load_secret_key};
use russh::server::{
    Auth, ChannelOpenHandle, Config, Handler, Msg, PublicKeyOffer, Session, VerifiedPublicKey,
    run_stream,
};
use russh::{Channel, ChannelOpenFailure};
use tokio::net::TcpListener;

use crate::{SshAuth, SshConfig, SshError, Tunnel};

const PASSWORD: &str = "right password";
const PASSPHRASE: &str = "right passphrase";

/// An ECDSA key that the `ssh-keygen -m PKCS8` of Windows encrypted with [`PASSPHRASE`]: PBES2
/// with AES-128-CBC as on other systems, but PBKDF2 over HMAC-SHA1 instead of HMAC-SHA256.
const WINDOWS_KEY: &str = "MIHeMEkGCSqGSIb3DQEFDTA8MBsGCSqGSIb3DQEFDDAOBAiPSTlxKxv7vQICCAAw
HQYJYIZIAWUDBAECBBD8z84wDbkuhxfYStTl75wqBIGQMTuBkzNH4Z5UMOzuQmn7
orHDsw4BW8ax2i9A2q/AOjbIgHyQlaoRs8i02W2qQWGYDOVMTug0rMqZ+VbJ00BG
cRveNvELyM5ynvSg6fq1aSQOeghVO3a4QkyuEwlBnXd9phnwSK0N55DCqE1mJ4Bp
+4iu8YeUt57iNFajtiuUWOSCVSg3AMHX9rzys09vRm10";

/// An ECDSA key that `openssl pkcs8 -v2 des-ede3-cbc` encrypted with [`PASSPHRASE`].
const TRIPLE_DES_KEY: &str = "MIHrMFYGCSqGSIb3DQEFDTBJMDEGCSqGSIb3DQEFDDAkBBDDb0QCP/mEIFUQUzsx
R00JAgIIADAMBggqhkiG9w0CCQUAMBQGCCqGSIb3DQMHBAiKOpLCQdygZQSBkD1k
+rvAs3rgXQ6rzNnupF833oqg9SLPjiilKUrM43ySPqIU57In1KrDeIj1Y/1mFzxh
X1hFP7aYq7J5ICL/P4c29m+qdYD3JU2Dtbvo3utk8nbveznDNYbKzcwzmHqMvm+F
BlY+hTkylYwsIbkTPPHhlg8UhRjYobj6lqS0O6RXwfWmxspZL1cMS5Aa48rz6A==";

/// What the server was sent to authenticate with: a password, the algorithm of a key's
/// signature, or a certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sent {
    Password(String),
    Signature(Algorithm),
    Certificate,
}

/// What the server lets in, and where it connects to.
#[derive(Clone, Default)]
struct Rules {
    /// The only key taken, or any.
    key: Option<PublicKey>,
    /// A key is taken only with a certificate.
    certificates_only: bool,
    /// Zero is no limit.
    max_attempts: usize,
    /// Why it connects nowhere.
    refuses: Option<ChannelOpenFailure>,
}

/// Takes [`PASSWORD`], the keys of its rules and any certificate.
#[derive(Clone)]
struct Server {
    rules: Rules,
    sent: Arc<Mutex<Vec<Sent>>>,
    /// Whether the client gave its agent, which every session asks for.
    got_agent: Arc<Mutex<Option<bool>>>,
}

impl Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, russh::Error> {
        self.sent
            .lock()
            .unwrap()
            .push(Sent::Password(password.to_owned()));
        Ok(if password == PASSWORD {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, russh::Error> {
        let only = self.rules.key.as_ref();
        let taken = only.is_none_or(|key| key.key_data() == offer.public_key.key_data());
        Ok(if taken { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, russh::Error> {
        let sent = Sent::Signature(key.algorithm.clone());
        self.sent.lock().unwrap().push(sent);
        Ok(if self.rules.certificates_only {
            Auth::reject()
        } else {
            Auth::Accept
        })
    }

    async fn auth_openssh_certificate(
        &mut self,
        _: &str,
        _: &Certificate,
    ) -> Result<Auth, russh::Error> {
        self.sent.lock().unwrap().push(Sent::Certificate);
        Ok(Auth::Accept)
    }

    async fn auth_succeeded(&mut self, session: &mut Session) -> Result<(), russh::Error> {
        let (handle, got_agent) = (session.handle(), self.got_agent.clone());
        tokio::spawn(async move {
            let opened = handle.channel_open_agent().await.is_ok();
            *got_agent.lock().unwrap() = Some(opened);
        });
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        _: Channel<Msg>,
        _: &str,
        _: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        match self.rules.refuses.clone() {
            Some(reason) => reply.reject(reason).await,
            None => reply.accept().await,
        }
        Ok(())
    }
}

/// A folder of the test's own, and a server whose host key is in it.
struct Bastion {
    folder: PathBuf,
    port: u16,
    server: Server,
}

impl Bastion {
    async fn start(test: &str) -> Self {
        Self::start_with(test, |_| Rules::default()).await
    }

    /// `rules` is given the folder.
    async fn start_with(test: &str, rules: impl FnOnce(&Path) -> Rules) -> Self {
        let folder = std::env::temp_dir().join(format!("forge-ssh-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let host_key = load_secret_key(make_key(&folder, "host", &["-t", "ed25519"], ""), None);
        let server = Server {
            rules: rules(&folder),
            sent: Arc::default(),
            got_agent: Arc::default(),
        };
        let config = Arc::new(Config {
            max_auth_attempts: server.rules.max_attempts,
            keys: vec![host_key.unwrap()],
            auth_rejection_time: Duration::ZERO,
            ..Config::default()
        });
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepting = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // A client that hangs up at the host key ends its session with an error.
                let session = run_stream(config.clone(), stream, accepting.clone()).await;
                if let Ok(session) = session {
                    tokio::spawn(session);
                }
            }
        });
        Self {
            folder,
            port,
            server,
        }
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
        let secret = secret.map(|text| Secret::new(text.to_owned()));
        Tunnel::open(&self.config(auth), secret, "db", 5432).await
    }

    fn config(&self, auth: &SshAuth) -> SshConfig {
        SshConfig {
            host: "127.0.0.1".to_owned(),
            port: self.port,
            user: "tunnel".to_owned(),
            auth: auth.clone(),
            known_hosts: self.known_hosts(),
        }
    }

    fn known_hosts(&self) -> PathBuf {
        self.folder.join("known_hosts")
    }

    fn take_sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.server.sent.lock().unwrap())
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

/// Writes an encrypted PKCS#8 key from its base64 text.
fn write_pkcs8(folder: &Path, name: &str, body: &str) -> PathBuf {
    let path = folder.join(name);
    let label = "ENCRYPTED PRIVATE KEY-----";
    fs::write(
        &path,
        format!("-----BEGIN {label}\n{body}\n-----END {label}\n"),
    )
    .unwrap();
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
async fn a_key_encrypted_by_the_ssh_keygen_of_windows_signs_in_everywhere() {
    let bastion = Bastion::start("windows-key").await;
    let key = write_pkcs8(&bastion.folder, "key", WINDOWS_KEY);
    let auth = SshAuth::KeyFile(key);

    let opened = bastion.open(&auth, Some(PASSPHRASE)).await;
    assert!(opened.is_ok(), "{opened:?}");
    let wrong = bastion.open(&auth, Some("hunter2")).await;
    assert!(
        matches!(wrong, Err(SshError::WrongPassphrase { .. })),
        "{wrong:?}"
    );
}

#[tokio::test]
async fn an_encryption_that_cannot_be_read_is_named_and_is_no_wrong_passphrase() {
    let bastion = Bastion::start("encryptions").await;
    let folder = &bastion.folder;
    let pem = ["-t", "ecdsa", "-m", "PEM"];
    let triple_des = ["-t", "ed25519", "-Z", "3des-cbc"];
    for (key, named) in [
        (make_key(folder, "pem", &pem, PASSPHRASE), "PEM"),
        (
            make_key(folder, "3des", &triple_des, PASSPHRASE),
            "3des-cbc",
        ),
        // The OID of des-ede3-cbc.
        (
            write_pkcs8(folder, "pkcs8", TRIPLE_DES_KEY),
            "1.2.840.113549.3.7",
        ),
    ] {
        let auth = SshAuth::KeyFile(key);
        let opened = bastion.open_strictly(&auth, Some(PASSPHRASE)).await;
        let Err(error @ SshError::UnsupportedKeyEncryption { .. }) = opened else {
            panic!("{named}: expected an unsupported encryption, got {opened:?}");
        };
        assert!(error.to_string().contains(named), "{error}");
        assert!(!format!("{error} {error:?}").contains(PASSPHRASE));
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
