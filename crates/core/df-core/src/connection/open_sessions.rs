use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use df_driver_api::{Closer, Session};
use forge_secrets::SecretStore;

use super::{ConnectionProfile, open_session};
use crate::CoreError;

/// The sessions DataForge holds open, so that they can be listed and ended from one
/// place. Tabs and the explorer open their sessions here.
#[derive(Debug, Default)]
pub struct OpenSessions {
    registry: Mutex<Registry>,
}

#[derive(Debug, Default)]
struct Registry {
    opened: u64,
    /// In opening order; closed sessions stay until the next open or listing.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    info: SessionInfo,
    closer: Arc<dyn Closer>,
}

impl Registry {
    fn forget_closed(&mut self) {
        self.entries.retain(|entry| !entry.closer.is_closed());
    }
}

/// Names one session among those of an [`OpenSessions`]; never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(u64);

/// A live session, as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: SessionId,
    pub data_source: String,
    /// The tab or explorer the session serves, as named by whoever opened it.
    pub owner: String,
}

impl OpenSessions {
    pub async fn open(
        &self,
        profile: &ConnectionProfile,
        secrets: &dyn SecretStore,
        owner: &str,
    ) -> Result<Box<dyn Session>, CoreError> {
        let session = open_session(profile, secrets).await?;
        self.register(&profile.config.name, owner, session.closer());
        Ok(session)
    }

    /// The live sessions, oldest first.
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut registry = self.registry();
        registry.forget_closed();
        registry
            .entries
            .iter()
            .map(|entry| entry.info.clone())
            .collect()
    }

    /// Ends one session; nothing happens if it is gone already. Whoever owns it keeps
    /// what it holds; only the connection is gone.
    pub async fn close(&self, id: SessionId) {
        self.close_where(|info| info.id == id).await;
    }

    /// Ends every session of the data source.
    pub async fn disconnect(&self, data_source: &str) {
        self.close_where(|info| info.data_source == data_source)
            .await;
    }

    pub async fn close_all(&self) {
        self.close_where(|_| true).await;
    }

    fn register(&self, data_source: &str, owner: &str, closer: Arc<dyn Closer>) {
        let mut registry = self.registry();
        // Sessions of tabs closed since are gone already.
        registry.forget_closed();
        registry.opened += 1;
        let info = SessionInfo {
            id: SessionId(registry.opened),
            data_source: data_source.to_owned(),
            owner: owner.to_owned(),
        };
        registry.entries.push(Entry { info, closer });
    }

    async fn close_where(&self, matches: impl Fn(&SessionInfo) -> bool) {
        // Collected first: the lock is not held while closing.
        let closers: Vec<_> = self
            .registry()
            .entries
            .iter()
            .filter(|entry| matches(&entry.info))
            .map(|entry| Arc::clone(&entry.closer))
            .collect();
        for closer in closers {
            closer.close().await;
        }
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        // Every change leaves the registry consistent, so a poisoned lock is usable.
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;

    use super::*;

    #[derive(Debug, Default)]
    struct FakeCloser(AtomicBool);

    #[async_trait]
    impl Closer for FakeCloser {
        async fn close(&self) {
            self.0.store(true, Ordering::Relaxed);
        }

        fn is_closed(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    fn owners(sessions: &OpenSessions) -> Vec<String> {
        sessions.list().into_iter().map(|info| info.owner).collect()
    }

    #[tokio::test]
    async fn closes_one_a_data_source_or_all() {
        let sessions = OpenSessions::default();
        let lost = Arc::new(FakeCloser::default());
        sessions.register("a", "console 1", Arc::new(FakeCloser::default()));
        sessions.register("a", "console 2", lost.clone());
        sessions.register("b", "explorer", Arc::new(FakeCloser::default()));
        sessions.register("c", "table", Arc::new(FakeCloser::default()));

        lost.close().await;
        assert_eq!(owners(&sessions), ["console 1", "explorer", "table"]);

        sessions.close(sessions.list()[0].id).await;
        assert_eq!(owners(&sessions), ["explorer", "table"]);

        sessions.disconnect("b").await;
        assert_eq!(owners(&sessions), ["table"]);

        sessions.close_all().await;
        assert!(sessions.list().is_empty());
    }
}
