//! Signing in with the keys of the user's SSH agent. Only it ever sees them, and it is never
//! forwarded to the bastion.

use std::ffi::OsString;

use russh::AgentAuthError;
use russh::client::{AuthResult, Handle, Handler};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use tokio::time::timeout;

use crate::SshError;
use crate::auth::rsa_hash;
use crate::tunnel::CONNECT_TIMEOUT;

#[cfg(unix)]
type Stream = tokio::net::UnixStream;
#[cfg(windows)]
type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

pub(crate) type Agent = AgentClient<Stream>;

/// The user's agent: the one `SSH_AUTH_SOCK` names, or OpenSSH's on Windows.
pub(crate) async fn connect() -> Result<Agent, SshError> {
    #[cfg(unix)]
    let address = std::env::var_os("SSH_AUTH_SOCK");
    #[cfg(windows)]
    let address = Some(r"\\.\pipe\openssh-ssh-agent".into());
    connect_to(address).await
}

pub(crate) async fn connect_to(address: Option<OsString>) -> Result<Agent, SshError> {
    let address = address.ok_or_else(|| failed("SSH_AUTH_SOCK is not set"))?;
    #[cfg(unix)]
    let connecting = Agent::connect_uds(&address);
    #[cfg(windows)]
    let connecting = Agent::connect_named_pipe(&address);
    let named = |reason: String| failed(format!("{}: {reason}", address.display()));
    // A busy pipe is waited for without end.
    match timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(connected) => connected.map_err(|err| named(err.to_string())),
        Err(_) => Err(named("no answer in time".to_owned())),
    }
}

/// Offers the agent's keys in its order until the server takes one or wants no more.
pub(crate) async fn sign_in<H: Handler>(
    mut agent: Agent,
    session: &mut Handle<H>,
    user: &str,
) -> Result<(), SshError> {
    if let Some(binding) = session.agent_session_binding() {
        // OpenSSH's agent shows the keys it holds for some servers only once it knows which
        // this is. The agents that do not know this request refuse it and go on.
        let _ = agent.bind_session(binding, false).await;
    }
    let keys = agent.request_identities().await.map_err(failed)?;
    if keys.is_empty() {
        return Err(failed("it holds no keys"));
    }
    let has_rsa = keys.iter().any(|key| key.public_key().algorithm().is_rsa());
    let hash = match has_rsa {
        true => Some(rsa_hash(session).await?),
        false => None,
    };
    let held = keys.len();
    let mut unsigned = None;
    for (tried, key) in (1..).zip(keys) {
        let hash = hash.filter(|_| key.public_key().algorithm().is_rsa());
        let signer = &mut agent;
        let answer = match key {
            AgentIdentity::PublicKey { key, .. } => {
                session
                    .authenticate_publickey_with(user, key, hash, signer)
                    .await
            }
            AgentIdentity::Certificate { certificate, .. } => {
                session
                    .authenticate_certificate_with(user, certificate, hash, signer)
                    .await
            }
        };
        let ended = match answer {
            Ok(AuthResult::Success) => return Ok(()),
            // Also how russh reports that the server hung up, as OpenSSH's does at its limit.
            Ok(AuthResult::Failure {
                remaining_methods, ..
            }) => remaining_methods.is_empty(),
            Err(AgentAuthError::Send(_)) => true,
            // One the user did not confirm, for example. Another may do.
            Err(AgentAuthError::Key(err)) => {
                unsigned = Some(err);
                false
            }
        };
        if ended && tried < held {
            let user = user.to_owned();
            return Err(SshError::AgentKeysLimited { user, tried, held });
        }
    }
    Err(match unsigned {
        Some(err) => failed(format!("no signature with a key the server takes: {err}")),
        None => SshError::AgentRejected {
            user: user.to_owned(),
        },
    })
}

fn failed(reason: impl ToString) -> SshError {
    SshError::Agent {
        reason: reason.to_string(),
    }
}
