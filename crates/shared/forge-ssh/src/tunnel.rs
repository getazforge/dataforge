//! A local port on the loopback interface, forwarded through the bastion.

use std::borrow::Cow;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use forge_secrets::Secret;
use russh::client::{self, ChannelOpenHandle, Handle, Msg, Session};
use russh::keys::PublicKeyOrCertificate;
use russh::{Channel, ChannelOpenFailure, Preferred};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, timeout, timeout_at};

use crate::auth::Credential;
use crate::{SshConfig, SshError, host_keys};

/// To connect and authenticate to the bastion, and for it to reach the target when asked to.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Why the last connection through the tunnel did not reach its target.
type Failure = Arc<Mutex<Option<String>>>;

/// An open tunnel. Dropping it closes the local port, the forwarded connections and the
/// SSH session.
pub struct Tunnel {
    local_addr: SocketAddr,
    session: Arc<Handle<HostKeyCheck>>,
    target: (String, u16),
    failure: Failure,
    forwarder: JoinHandle<()>,
}

impl Tunnel {
    /// Connects to the bastion and forwards a free port on `127.0.0.1` to
    /// `host:port` as the bastion sees it. `secret` is the password, or the passphrase of
    /// the key file if it has one.
    pub async fn open(
        config: &SshConfig,
        secret: Option<Secret>,
        host: &str,
        port: u16,
    ) -> Result<Self, SshError> {
        let credential = Credential::load(config, secret).await?;
        Self::open_with(config, credential, host, port).await
    }

    pub(crate) async fn open_with(
        config: &SshConfig,
        credential: Credential,
        host: &str,
        port: u16,
    ) -> Result<Self, SshError> {
        let session = Arc::new(connect(config, credential).await?);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local_addr = listener.local_addr()?;
        let failure = Failure::default();
        let target = (host.to_owned(), port);
        let forwarder = tokio::spawn(forward(
            listener,
            session.clone(),
            target.clone(),
            failure.clone(),
        ));
        Ok(Self {
            local_addr,
            session,
            target,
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
        let reason = lock(&self.failure).take()?;
        Some(self.unreached(reason))
    }

    /// Has the bastion connect to the target, and hangs up without sending it anything.
    pub async fn reach_target(&self) -> Result<(), SshError> {
        let opening = open_channel(&self.session, self.local_addr, self.target.clone());
        match timeout(CONNECT_TIMEOUT, opening).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(err)) => Err(self.unreached(describe(&err))),
            Err(_) => Err(self.unreached("no answer in time".to_owned())),
        }
    }

    fn unreached(&self, reason: String) -> SshError {
        let (host, port) = &self.target;
        SshError::Forward {
            target: format!("{host}:{port}"),
            reason,
        }
    }
}

impl fmt::Debug for Tunnel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tunnel")
            .field("local_addr", &self.local_addr)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // The task owns the listener and the forwarded connections. It has the
        // only other handle to the SSH session, which ends without one.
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

    /// The user's agent is never forwarded, so a server that asks for it is refused, which
    /// dropping `reply` does. By default russh accepts.
    async fn server_channel_open_agent_forward(
        &mut self,
        _: Channel<Msg>,
        _reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), SshError> {
        Ok(())
    }
}

async fn connect(
    config: &SshConfig,
    credential: Credential,
) -> Result<Handle<HostKeyCheck>, SshError> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut session = timeout_at(deadline, greet(config))
        .await
        .map_err(|_| SshError::Timeout)??;
    let user = config.user.as_str();
    timeout_at(deadline, credential.authenticate(&mut session, user))
        .await
        .map_err(|_| SshError::SignInTimeout {
            user: user.to_owned(),
        })??;
    Ok(session)
}

/// Connects as far as the host key, which fails if it is not the stored one: nothing is
/// authenticated before.
async fn greet(config: &SshConfig) -> Result<Handle<HostKeyCheck>, SshError> {
    let preferred = Preferred {
        key: Cow::Owned(host_keys::stored_first(
            &config.known_hosts,
            &config.host,
            config.port,
            &Preferred::DEFAULT.key,
        )?),
        ..Preferred::DEFAULT
    };
    let connected = client::connect(
        Arc::new(client::Config {
            preferred,
            ..client::Config::default()
        }),
        (config.host.as_str(), config.port),
        HostKeyCheck(config.clone()),
    )
    .await;
    connected.map_err(|err| match err {
        SshError::Protocol(reason) => SshError::Connect {
            server: format!("{}:{}", config.host, config.port),
            reason: reason.to_string(),
        },
        other => other,
    })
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
    target: (String, u16),
) -> Result<(), russh::Error> {
    let channel = open_channel(session, peer, target).await?;
    // An error here is one side hanging up, which the other end sees as its connection
    // closing.
    let _ = tokio::io::copy_bidirectional(&mut stream, &mut channel.into_stream()).await;
    Ok(())
}

/// Has the bastion connect to `target` on behalf of `from`.
async fn open_channel(
    session: &Handle<HostKeyCheck>,
    from: SocketAddr,
    (host, port): (String, u16),
) -> Result<Channel<Msg>, russh::Error> {
    let (from, from_port) = (from.ip().to_string(), from.port().into());
    session
        .channel_open_direct_tcpip(host, port.into(), from, from_port)
        .await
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
