//! How a session gets its password: from where the source keeps it, or from the user.

use df_core::connection::{PasswordStorage, SavedProfile};
use df_core::{CoreError, OpenSessions};
use df_driver_api::Session;
use forge_secrets::Secret;
use tokio::sync::{Mutex, mpsc, oneshot};

use super::{ActiveSource, Core, Opener};

/// The core waits for the user to type a password. A reply dropped is a refusal.
pub struct PasswordRequest {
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

    /// `None` when the user cancels, or there is no UI to ask.
    async fn ask(&self, source: &str) -> Option<Secret> {
        let (reply, answer) = oneshot::channel();
        let source = source.to_owned();
        self.requests.send(PasswordRequest { source, reply }).ok()?;
        answer.await.ok().flatten()
    }
}

impl Core {
    /// Opens a session, asking the user for a password that is not kept.
    pub(super) async fn session(&self, opener: Opener) -> Result<Box<dyn Session>, CoreError> {
        // Boxed: whatever opens a session on its way would hold all of it, and all of them
        // together no longer fit in a thread's stack.
        Box::pin(self.open_session(opener)).await
    }

    async fn open_session(&self, opener: Opener) -> Result<Box<dyn Session>, CoreError> {
        let source = self.source();
        let saved = source.current();
        if !source.must_ask(&saved) {
            return source.open(&saved, None, &self.sessions, opener).await;
        }
        // One question at a time. The turn lasts until the session is open, so that a
        // password kept for the session also serves those waiting, once it is accepted.
        let _turn = self.passwords.turn.lock().await;
        let typed = if source.must_ask(&saved) {
            self.passwords.ask(&saved.profile.config.name).await
        } else {
            None
        };
        source.open(&saved, typed, &self.sessions, opener).await
    }

    /// What a tool that connects by itself needs typed; `None` when the password is kept,
    /// or the user cancels.
    pub(super) async fn typed_password(
        &self,
        source: &ActiveSource,
        saved: &SavedProfile,
    ) -> Result<Option<Secret>, CoreError> {
        if !source.must_ask(saved) {
            return Ok(None);
        }
        if saved.storage == PasswordStorage::Session {
            // Kept once a server accepts it, which a tool's failure does not tell.
            self.session(Opener::Transfer { writes: false }).await?;
            return Ok(None);
        }
        let _turn = self.passwords.turn.lock().await;
        Ok(self.passwords.ask(&saved.profile.config.name).await)
    }

    /// [`Self::session`] for work the user did not ask for: it fails instead of asking.
    pub(super) async fn session_without_asking(
        &self,
        opener: Opener,
    ) -> Result<Box<dyn Session>, CoreError> {
        let source = self.source();
        source
            .open(&source.current(), None, &self.sessions, opener)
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

    fn must_ask(&self, saved: &SavedProfile) -> bool {
        let mut asks = false;
        // The keychain is slow to read, and never leads to a question.
        if saved.storage != PasswordStorage::Keychain {
            // Only whether it asks matters here; `open` reports what fails.
            let _ = self.store.password(saved, |_| {
                asks = true;
                None
            });
        }
        asks
    }

    async fn open(
        &self,
        saved: &SavedProfile,
        typed: Option<Secret>,
        sessions: &OpenSessions<Opener>,
        opener: Opener,
    ) -> Result<Box<dyn Session>, CoreError> {
        self.store
            .with_password(
                saved,
                |_| typed,
                async |secrets| sessions.open(&saved.profile, &secrets, opener).await,
            )
            .await
    }
}
