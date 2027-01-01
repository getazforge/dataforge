//! Trying a data source as it is edited. The app's core runs only on a data source that
//! is saved, so a test has a thread of its own for as long as it lasts.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use df_core::connection::{GivenSecrets, ProfileStore, SavedProfile, SecretKind, test_connection};
use df_core::{CoreError, UnknownHostKey};
use df_driver_api::ServerInfo;
use forge_secrets::{MemoryStore, SecretStore};
use gpui_kit::{SharedString, Task};
use tokio::runtime;
use tokio::sync::oneshot;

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

pub struct Connected {
    pub server: ServerInfo,
    pub took: Duration,
}

/// The test of the data source shown, as it was when the test began.
pub enum Test {
    /// Stops when dropped.
    Running(#[expect(dead_code, reason = "held to be dropped")] Task<()>),
    Connected(SharedString),
    /// The bastion's key waits for the user to trust it.
    UnknownHost(Box<UnknownHostKey>),
    Failed(SharedString),
}

impl Test {
    pub fn of(result: Result<Connected, CoreError>) -> Self {
        match result {
            Ok(Connected { server, took }) => {
                let ServerInfo { product, version } = server;
                Self::Connected(format!("{product} {version} · {} ms", took.as_millis()).into())
            }
            Err(CoreError::Ssh(df_core::SshError::UnknownHostKey(key))) => Self::UnknownHost(key),
            Err(error) => Self::Failed(error.to_string().into()),
        }
    }
}

/// Starts the test. Dropping the receiver stops it.
pub fn start(request: Request) -> oneshot::Receiver<Result<Connected, CoreError>> {
    let (mut reply, result) = oneshot::channel();
    let work = move || {
        let connected = match runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime.block_on(async {
                tokio::select! {
                    connected = connect(request) => connected,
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

async fn connect(request: Request) -> Result<Connected, CoreError> {
    let Request {
        saved,
        mut typed,
        secrets_of,
        store,
    } = request;
    let secrets = MemoryStore::default();
    for kind in SecretKind::ALL {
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
    let server = test_connection(&saved.profile, &secrets).await?;
    Ok(Connected {
        server,
        took: started.elapsed(),
    })
}
