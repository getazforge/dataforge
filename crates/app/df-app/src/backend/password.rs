//! What a session needs to open: its secrets, the database's password and the bastion's, from
//! where the source keeps them or from the user, and the user's word on a certificate that was
//! refused.

use df_core::connection::{
    GivenSecrets, PasswordStorage, SavedProfile, SecretKind, is_same_server,
};
use df_core::{CoreError, OpenSessions};
use df_driver_api::{ConnectionConfig, ServerCertificate, Session};
use forge_secrets::Secret;
use tokio::sync::{Mutex, mpsc, oneshot};

use super::{ActiveSource, Core, Opener};

/// The core waits for the user to type a password. A reply dropped is a refusal.
pub struct PasswordRequest {
    pub kind: SecretKind,
    pub source: String,
    pub reply: oneshot::Sender<Option<Secret>>,
}

/// The core waits for the user to trust a certificate or not, which the UI then saves. A
/// reply dropped is a refusal.
pub struct CertificateRequest {
    /// The source as it was connected to.
    pub server: ConnectionConfig,
    pub certificate: Box<ServerCertificate>,
    pub reply: oneshot::Sender<bool>,
}

pub enum Question {
    Password(PasswordRequest),
    Certificate(CertificateRequest),
}

/// A core's way to ask the UI.
#[derive(Debug)]
pub(super) struct Questions {
    requests: mpsc::UnboundedSender<Question>,
    /// Held by the session being asked for, until it is open.
    turn: Mutex<()>,
}

impl Questions {
    pub(super) fn new(requests: mpsc::UnboundedSender<Question>) -> Self {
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
        self.requests.send(Question::Password(request)).ok()?;
        answer.await.ok().flatten()
    }

    /// Whether the user trusts `certificate` for `server`.
    async fn trusts(&self, server: &ConnectionConfig, certificate: &ServerCertificate) -> bool {
        let (reply, answer) = oneshot::channel();
        let request = CertificateRequest {
            server: server.clone(),
            certificate: Box::new(certificate.clone()),
            reply,
        };
        let asked = self.requests.send(Question::Certificate(request)).is_ok();
        asked && answer.await.unwrap_or(false)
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
        let mut saved = source.current();
        // One question at a time. The turn lasts until the session is open, so that a
        // password kept for the session also serves those waiting, once it is accepted.
        let mut turn = None;
        let mut typed = GivenSecrets::new();
        if !source.store.to_ask(&saved).is_empty() {
            turn = Some(self.questions.turn.lock().await);
            let kinds = source.store.to_ask(&saved);
            typed = self.questions.ask(kinds, &saved.profile.config.name).await;
        }
        let opened = source
            .open(&saved, typed.clone(), &self.sessions, opener)
            .await;
        let Err(error) = opened else {
            return opened;
        };
        let refused = error.driver_error();
        let Some(refused) = refused.and_then(|error| error.refused_certificate.as_deref()) else {
            return Err(error);
        };
        if turn.is_none() {
            turn = Some(self.questions.turn.lock().await);
        }
        let config = &mut saved.profile.config;
        // Those that waited meanwhile find it trusted.
        let now = source.current().profile.config.trusted_certificate;
        if now.as_ref() != Some(&refused.pem) && !self.questions.trusts(config, refused).await {
            return Err(error);
        }
        config.trusted_certificate = Some(refused.pem.clone());
        let opened = source.open(&saved, typed, &self.sessions, opener).await;
        drop(turn);
        opened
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
        let _turn = self.questions.turn.lock().await;
        Ok(self.questions.ask(kinds, &saved.profile.config.name).await)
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
    /// The source with its secrets kept as the file says now, which the settings change
    /// too, and the certificate trusted since for the same server.
    pub(super) fn current(&self) -> SavedProfile {
        let mut saved = self.saved.clone();
        if let Ok(now) = self.store.load(&saved.profile.config.name) {
            for kind in SecretKind::ALL {
                if let Some(kept) = now.secret(kind) {
                    saved.set_storage(kind, kept.storage);
                }
            }
            let (config, now) = (&mut saved.profile.config, now.profile.config);
            if is_same_server(config, &now) {
                config.trusted_certificate = now.trusted_certificate;
            }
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
