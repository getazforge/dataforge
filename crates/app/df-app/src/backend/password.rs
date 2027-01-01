//! How a session gets its secrets, the database's password and the bastion's: from where the
//! source keeps them, or from the user.

use df_core::connection::{GivenSecrets, PasswordStorage, SavedProfile, SecretKind};
use df_core::{CoreError, OpenSessions};
use df_driver_api::Session;
use forge_secrets::Secret;
use tokio::sync::{Mutex, mpsc, oneshot};

use super::{ActiveSource, Core, Opener};

/// The core waits for the user to type a password. A reply dropped is a refusal.
pub struct PasswordRequest {
    pub kind: SecretKind,
    pub source: String,
    pub reply: oneshot::Sender<Option<Secret>>,
}

/// A core's way to ask the UI.
#[derive(Debug)]
pub(super) struct Passwords {
    requests: mpsc::UnboundedSender<PasswordRequest>,
    /// Held by the session being asked for, until it is open.
    turn: Mutex<()>,
}

impl Passwords {
    pub(super) fn new(requests: mpsc::UnboundedSender<PasswordRequest>) -> Self {
        let turn = Mutex::default();
        Self { requests, turn }
    }

    /// Nobody to ask: every question is refused.
    pub(super) fn nobody() -> Self {
        Self::new(mpsc::unbounded_channel().0)
    }

    /// For a core that takes the place of this one's.
    pub(super) fn renewed(&self) -> Self {
        Self::new(self.requests.clone())
    }

    /// Asks for each of `kinds`, up to one the user cancels.
    async fn ask(&self, kinds: Vec<SecretKind>, source: &str) -> GivenSecrets {
        let mut typed = GivenSecrets::new();
        for kind in kinds {
            let Some(secret) = self.ask_one(kind, source).await else {
                break;
            };
            typed.insert(kind, secret);
        }
        typed
    }

    /// `None` when the user cancels, or there is no UI to ask.
    async fn ask_one(&self, kind: SecretKind, source: &str) -> Option<Secret> {
        let (reply, answer) = oneshot::channel();
        let source = source.to_owned();
        let request = PasswordRequest {
            kind,
            source,
            reply,
        };
        self.requests.send(request).ok()?;
        answer.await.ok().flatten()
    }
}

impl Core {
    /// Opens a session, asking the user for the secrets that are not kept.
    pub(super) async fn session(&self, opener: Opener) -> Result<Box<dyn Session>, CoreError> {
        // Boxed: whatever opens a session on its way would hold all of it, and all of them
        // together no longer fit in a thread's stack.
        Box::pin(self.open_session(opener)).await
    }

    async fn open_session(&self, opener: Opener) -> Result<Box<dyn Session>, CoreError> {
        let source = self.source();
        let saved = source.current();
        if source.store.to_ask(&saved).is_empty() {
            let none = GivenSecrets::new();
            return source.open(&saved, none, &self.sessions, opener).await;
        }
        // One question at a time. The turn lasts until the session is open, so that a
        // password kept for the session also serves those waiting, once it is accepted.
        let _turn = self.passwords.turn.lock().await;
        let kinds = source.store.to_ask(&saved);
        let typed = self.passwords.ask(kinds, &saved.profile.config.name).await;
        source.open(&saved, typed, &self.sessions, opener).await
    }

    /// What a tool that connects by itself needs typed, without what the user cancels.
    pub(super) async fn typed_secrets(
        &self,
        source: &ActiveSource,
        saved: &SavedProfile,
    ) -> Result<GivenSecrets, CoreError> {
        let asks_password = source.store.to_ask(saved).contains(&SecretKind::Password);
        if asks_password && saved.storage == PasswordStorage::Session {
            // Kept once a server accepts it, which a tool's failure does not tell.
            self.session(Opener::Transfer { writes: false }).await?;
        }
        let kinds = source.store.to_ask(saved);
        if kinds.is_empty() {
            return Ok(GivenSecrets::new());
        }
        let _turn = self.passwords.turn.lock().await;
        Ok(self.passwords.ask(kinds, &saved.profile.config.name).await)
    }

    /// [`Self::session`] for work the user did not ask for: it fails instead of asking.
    pub(super) async fn session_without_asking(
        &self,
        opener: Opener,
    ) -> Result<Box<dyn Session>, CoreError> {
        let source = self.source();
        source
            .open(
                &source.current(),
                GivenSecrets::new(),
                &self.sessions,
                opener,
            )
            .await
    }
}

impl ActiveSource {
    /// The source with its password kept as the file says now, which the settings change
    /// too.
    pub(super) fn current(&self) -> SavedProfile {
        let mut saved = self.saved.clone();
        if let Ok(now) = self.store.load(&saved.profile.config.name) {
            saved.storage = now.storage;
        }
        saved
    }

    async fn open(
        &self,
        saved: &SavedProfile,
        mut typed: GivenSecrets,
        sessions: &OpenSessions<Opener>,
        opener: Opener,
    ) -> Result<Box<dyn Session>, CoreError> {
        self.store
            .with_secrets(
                saved,
                |asked| typed.remove(&asked.kind),
                async |secrets| sessions.open(&saved.profile, &secrets, opener).await,
            )
            .await
    }
}
