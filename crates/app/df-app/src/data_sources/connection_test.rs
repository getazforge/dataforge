//! Trying a data source as it is edited. The app's core runs only on a data source that
//! is saved, so a test has a thread of its own for as long as it lasts.

use std::sync::Arc;
use std::thread;
use std::time::Instant;

use df_core::connection::{
    GivenSecrets, ProfileStore, SavedProfile, SecretKind, test_connection, test_tunnel,
};
use df_core::{CoreError, UnknownHostKey};
use df_driver_api::ServerInfo;
use forge_secrets::{MemoryStore, SecretStore};
use gpui_kit::{SharedString, Task};
use tokio::runtime;
use tokio::sync::oneshot;

/// How far a test goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tested {
    Connection,
    /// To the database's port through the bastion, without logging in to the database.
    Tunnel,
}

/// What to connect with.
pub struct Request {
    pub saved: SavedProfile,
    /// The secrets typed and not yet saved.
    pub typed: GivenSecrets,
    /// Whose saved secrets are used when none is typed: the data source itself, or the
    /// one it is an unsaved copy of.
    pub secrets_of: SavedProfile,
    pub store: Arc<ProfileStore>,
}

/// The test of the data source shown, as it was when the test began.
pub enum Test {
    /// Stops when dropped.
    Running(
        Tested,
        #[expect(dead_code, reason = "held to be dropped")] Task<()>,
    ),
    Connected(SharedString),
    /// The bastion's key waits for the user to trust it.
    UnknownHost(Tested, Box<UnknownHostKey>),
    Failed(SharedString),
}

impl Test {
    /// `result` is what was reached.
    pub fn of(tested: Tested, result: Result<String, CoreError>) -> Self {
        match result {
            Ok(reached) => Self::Connected(reached.into()),
            Err(CoreError::Ssh(df_core::SshError::UnknownHostKey(key))) => {
                Self::UnknownHost(tested, key)
            }
            Err(error) => Self::Failed(error.to_string().into()),
        }
    }
}

/// Starts the test. Dropping the receiver stops it.
pub fn start(request: Request, tested: Tested) -> oneshot::Receiver<Result<String, CoreError>> {
    let (mut reply, result) = oneshot::channel();
    let work = move || {
        let connected = match runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime.block_on(async {
                tokio::select! {
                    connected = connect(request, tested) => connected,
                    () = reply.closed() => return None,
                }
                .into()
            }),
            Err(error) => Some(Err(error.into())),
        };
        if let Some(connected) = connected {
            // Nobody waits for it any more.
            let _ = reply.send(connected);
        }
    };
    // Without a thread the reply is dropped, which the receiver reports.
    let _ = thread::Builder::new()
        .name("connection-test".to_owned())
        .spawn(work);
    result
}

async fn connect(request: Request, tested: Tested) -> Result<String, CoreError> {
    let Request {
        saved,
        mut typed,
        secrets_of,
        store,
    } = request;
    let secrets = MemoryStore::default();
    for kind in SecretKind::ALL {
        if tested == Tested::Tunnel && kind == SecretKind::Password {
            continue;
        }
        let Some(kept) = saved.secret(kind) else {
            continue;
        };
        let secret = match typed.remove(&kind) {
            Some(secret) => Some(secret),
            // One that is not saved has to be typed.
            None => store.secret(&secrets_of, kind, |_| None)?,
        };
        if let Some(secret) = secret {
            secrets.set(&kept.reference, secret)?;
        }
    }
    let started = Instant::now();
    let profile = &saved.profile;
    let reached = match &profile.ssh {
        Some(ssh) if tested == Tested::Tunnel => {
            test_tunnel(ssh, profile, &secrets).await?;
            "Tunnel open".to_owned()
        }
        _ => {
            let ServerInfo { product, version } = test_connection(profile, &secrets).await?;
            format!("{product} {version}")
        }
    };
    Ok(format!("{reached} · {} ms", started.elapsed().as_millis()))
}
