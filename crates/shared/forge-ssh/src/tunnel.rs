//! A local port on the loopback interface, forwarded through the bastion.

use std::borrow::Cow;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{Algorithm, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelOpenFailure, Preferred};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use crate::{SshConfig, SshError, host_keys};

/// To connect and authenticate to the bastion.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Why the last connection through the tunnel did not reach its target.
type Failure = Arc<Mutex<Option<String>>>;

/// An open tunnel. Dropping it closes the local port, the forwarded connections and the
/// SSH session.
#[derive(Debug)]
pub struct Tunnel {
    local_addr: SocketAddr,
    target: String,
    failure: Failure,
    forwarder: JoinHandle<()>,
}

impl Tunnel {
    /// Connects to the bastion and forwards a free port on `127.0.0.1` to
    /// `host:port` as the bastion sees it.
    pub async fn open(config: &SshConfig, host: &str, port: u16) -> Result<Self, SshError> {
        let session = tokio::time::timeout(CONNECT_TIMEOUT, authenticate(config))
            .await
            .map_err(|_| SshError::Timeout)??;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local_addr = listener.local_addr()?;
        let failure = Failure::default();
        let forwarder = tokio::spawn(forward(
            listener,
            Arc::new(session),
            (host.to_owned(), port),
            failure.clone(),
        ));
        Ok(Self {
            local_addr,
            target: format!("{host}:{port}"),
            failure,
            forwarder,
        })
    }

    /// Where to connect instead of the target.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The reason the target was not reached, if the last attempt failed: whoever
    /// connects to the local port only sees it close.
    pub fn take_failure(&self) -> Option<SshError> {
        lock(&self.failure).take().map(|reason| SshError::Forward {
            target: self.target.clone(),
            reason,
        })
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // The task owns the listener, the forwarded connections and the SSH session.
        self.forwarder.abort();
    }
}

struct HostKeyCheck(SshConfig);

impl client::Handler for HostKeyCheck {
    type Error = SshError;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, SshError> {
        let SshConfig {
            host,
            port,
            known_hosts,
            ..
        } = &self.0;
        match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                host_keys::verify(known_hosts, host, *port, key)?;
                Ok(true)
            }
            // No certificate algorithm is offered, so none can be negotiated.
            PublicKeyOrCertificate::Certificate(_) => Ok(false),
        }
    }
}

async fn authenticate(config: &SshConfig) -> Result<Handle<HostKeyCheck>, SshError> {
    let key = load_key(config)?;
    let preferred = Preferred {
        key: Cow::Owned(host_keys::stored_first(
            &config.known_hosts,
            &config.host,
            config.port,
            &Preferred::DEFAULT.key,
        )?),
        ..Preferred::DEFAULT
    };
    let mut session = client::connect(
        Arc::new(client::Config {
            preferred,
            ..client::Config::default()
        }),
        (config.host.as_str(), config.port),
        HostKeyCheck(config.clone()),
    )
    .await?;
    let key = PrivateKeyWithHashAlg::new(Arc::new(key), None);
    if !session
        .authenticate_publickey(&config.user, key)
        .await?
        .success()
    {
        return Err(SshError::AuthRejected {
            user: config.user.clone(),
        });
    }
    Ok(session)
}

fn load_key(config: &SshConfig) -> Result<PrivateKey, SshError> {
    let refused = |reason: String| SshError::Key {
        path: config.key_file.clone(),
        reason,
    };
    let key = russh::keys::load_secret_key(&config.key_file, None)
        .map_err(|err| refused(err.to_string()))?;
    if key.algorithm() != Algorithm::Ed25519 {
        return Err(refused("only ed25519 keys are supported".to_owned()));
    }
    Ok(key)
}

/// Gives each connection to the local port its own channel to the target.
async fn forward(
    listener: TcpListener,
    session: Arc<Handle<HostKeyCheck>>,
    target: (String, u16),
    failure: Failure,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    let (session, target) = (session.clone(), target.clone());
                    let failure = failure.clone();
                    connections.spawn(async move {
                        if let Err(err) = relay(stream, peer, &session, target).await {
                            *lock(&failure) = Some(describe(&err));
                        }
                    });
                }
                Err(err) => {
                    *lock(&failure) = Some(err.to_string());
                    return;
                }
            },
            // Frees the finished ones.
            Some(_) = connections.join_next() => {}
        }
    }
}

async fn relay(
    mut stream: TcpStream,
    peer: SocketAddr,
    session: &Handle<HostKeyCheck>,
    (host, port): (String, u16),
) -> Result<(), russh::Error> {
    let channel = session
        .channel_open_direct_tcpip(host, port.into(), peer.ip().to_string(), peer.port().into())
        .await?;
    // An error here is one side hanging up, which the other end sees as its connection
    // closing.
    let _ = tokio::io::copy_bidirectional(&mut stream, &mut channel.into_stream()).await;
    Ok(())
}

fn describe(err: &russh::Error) -> String {
    match err {
        russh::Error::ChannelOpenFailure(ChannelOpenFailure::ConnectFailed) => {
            "the connection was refused or the name does not resolve".to_owned()
        }
        russh::Error::ChannelOpenFailure(ChannelOpenFailure::AdministrativelyProhibited) => {
            "the server does not allow forwarding".to_owned()
        }
        other => other.to_string(),
    }
}

fn lock(failure: &Failure) -> MutexGuard<'_, Option<String>> {
    // Every change is a single assignment, so a poisoned lock holds a consistent value.
    failure.lock().unwrap_or_else(PoisonError::into_inner)
}
