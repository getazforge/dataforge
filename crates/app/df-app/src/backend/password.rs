//! How a session gets its password: from where the source keeps it, or from the user.

use df_core::connection::{PasswordStorage, SavedProfile};
use df_core::{CoreError, open_session};
use df_driver_api::Session;
use forge_secrets::Secret;
use tokio::sync::{Mutex, mpsc, oneshot};

use super::{ActiveSource, Backend, Core};

/// The core waits for the user to type a password. A reply dropped is a refusal.
pub struct PasswordRequest {
    pub source: String,
    pub reply: oneshot::Sender<Option<Secret>>,
}

/// The core's way to ask the UI.
#[derive(Debug)]
pub(super) struct Passwords {
    requests: mpsc::UnboundedSender<PasswordRequest>,
    /// Held by the session being asked for, until it is open.
    turn: Mutex<()>,
}

impl Passwords {
    pub(super) fn new() -> (Self, mpsc::UnboundedReceiver<PasswordRequest>) {
        let (requests, receiver) = mpsc::unbounded_channel();
        let turn = Mutex::default();
        (Self { requests, turn }, receiver)
    }

    /// `None` when the user cancels, or there is no UI to ask.
    async fn ask(&self, source: &str) -> Option<Secret> {
        let (reply, answer) = oneshot::channel();
        let source = source.to_owned();
        self.requests.send(PasswordRequest { source, reply }).ok()?;
        answer.await.ok().flatten()
    }
}

impl Backend {
    /// Waits until a session needs a password typed. `None` when none ever will.
    pub async fn password_request(&self) -> Option<PasswordRequest> {
        self.passwords.lock().await.recv().await
    }

    /// Has the test ask for the passwords, in place of the core.
    #[cfg(test)]
    pub fn asked_by_test(mut self) -> (Self, mpsc::UnboundedSender<PasswordRequest>) {
        let (requests, receiver) = mpsc::unbounded_channel();
        self.passwords = std::sync::Arc::new(Mutex::new(receiver));
        (self, requests)
    }
}

impl Core {
    /// Opens a session, asking the user for a password that is not kept.
    pub(super) async fn session(&self) -> Result<Box<dyn Session>, CoreError> {
        let saved = self.source.current();
        if !self.source.must_ask(&saved) {
            return self.source.open(&saved, None).await;
        }
        // One question at a time. The turn lasts until the session is open, so that a
        // password kept for the session also serves those waiting, once it is accepted.
        let _turn = self.passwords.turn.lock().await;
        let typed = if self.source.must_ask(&saved) {
            self.passwords.ask(&saved.profile.config.name).await
        } else {
            None
        };
        self.source.open(&saved, typed).await
    }

    /// [`Self::session`] for work the user did not ask for: it fails instead of asking.
    pub(super) async fn session_without_asking(&self) -> Result<Box<dyn Session>, CoreError> {
        self.source.open(&self.source.current(), None).await
    }
}

impl ActiveSource {
    /// The source with its password kept as the file says now. The rest of a changed
    /// file waits for a restart, and so does one that cannot be read or was renamed.
    fn current(&self) -> SavedProfile {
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
    ) -> Result<Box<dyn Session>, CoreError> {
        self.store
            .with_password(
                saved,
                |_| typed,
                async |secrets| open_session(&saved.profile, &secrets).await,
            )
            .await
    }
}
