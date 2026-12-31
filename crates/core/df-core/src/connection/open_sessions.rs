use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use df_driver_api::{Closer, Session};
use forge_secrets::SecretStore;
use tokio::sync::Notify;

use super::holding::HoldingSession;
use super::{ConnectionProfile, open_session};
use crate::CoreError;

/// The sessions DataForge holds open, so that they can be listed and ended from one
/// place. Tabs and the explorer open their sessions here, and say in `O` what for.
#[derive(Debug)]
pub struct OpenSessions<O> {
    shared: Arc<Shared<O>>,
}

#[derive(Debug)]
struct Shared<O> {
    registry: Mutex<Registry<O>>,
    changed: Arc<Notify>,
}

#[derive(Debug)]
struct Registry<O> {
    opened: u64,
    /// In opening order; those whose connection was lost stay until the next open or
    /// listing.
    entries: Vec<Entry<O>>,
}

#[derive(Debug)]
struct Entry<O> {
    info: SessionInfo<O>,
    closer: Arc<dyn Closer>,
}

impl<O> Registry<O> {
    fn forget_closed(&mut self) {
        self.entries.retain(|entry| !entry.closer.is_closed());
    }
}

impl<O> Shared<O> {
    fn registry(&self) -> MutexGuard<'_, Registry<O>> {
        // Every change leaves the registry consistent, so a poisoned lock is usable.
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Held by a session, to take it off the list when it is dropped.
#[derive(Debug)]
struct Listed<O> {
    id: SessionId,
    shared: Arc<Shared<O>>,
}

impl<O> Drop for Listed<O> {
    fn drop(&mut self) {
        let mut registry = self.shared.registry();
        registry.entries.retain(|entry| entry.info.id != self.id);
        drop(registry);
        self.shared.changed.notify_one();
    }
}

/// Names one session among those of an [`OpenSessions`]; never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(u64);

/// A live session, as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo<O> {
    pub id: SessionId,
    pub data_source: String,
    /// The tab or explorer the session serves, as named by whoever opened it.
    pub owner: O,
    pub opened: SystemTime,
}

impl<O> Default for OpenSessions<O> {
    fn default() -> Self {
        Self::telling(Arc::default())
    }
}

impl<O> OpenSessions<O> {
    /// Tells `changed` of each session opened or ended here. One whose connection is lost
    /// is told of when its owner drops it.
    pub fn telling(changed: Arc<Notify>) -> Self {
        let registry = Mutex::new(Registry {
            opened: 0,
            entries: Vec::new(),
        });
        Self {
            shared: Arc::new(Shared { registry, changed }),
        }
    }
}

impl<O: Clone + fmt::Debug + Send + 'static> OpenSessions<O> {
    pub async fn open(
        &self,
        profile: &ConnectionProfile,
        secrets: &dyn SecretStore,
        owner: O,
    ) -> Result<Box<dyn Session>, CoreError> {
        let session = open_session(profile, secrets).await?;
        let listed = self.register(&profile.config.name, owner, session.closer());
        Ok(Box::new(HoldingSession::new(session, listed)))
    }

    /// The live sessions, oldest first.
    pub fn list(&self) -> Vec<SessionInfo<O>> {
        let mut registry = self.shared.registry();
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

    fn register(&self, data_source: &str, owner: O, closer: Arc<dyn Closer>) -> Listed<O> {
        let mut registry = self.shared.registry();
        registry.forget_closed();
        registry.opened += 1;
        let id = SessionId(registry.opened);
        let info = SessionInfo {
            id,
            data_source: data_source.to_owned(),
            owner,
            opened: SystemTime::now(),
        };
        registry.entries.push(Entry { info, closer });
        drop(registry);
        self.shared.changed.notify_one();
        Listed {
            id,
            shared: self.shared.clone(),
        }
    }

    async fn close_where(&self, matches: impl Fn(&SessionInfo<O>) -> bool) {
        // Collected first: the lock is not held while closing.
        let closers: Vec<_> = self
            .shared
            .registry()
            .entries
            .iter()
            .filter(|entry| matches(&entry.info))
            .map(|entry| Arc::clone(&entry.closer))
            .collect();
        for closer in closers {
            closer.close().await;
            self.shared.changed.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;
    use tokio::time::{Duration, timeout};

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

    fn owners(sessions: &OpenSessions<&'static str>) -> Vec<&'static str> {
        sessions.list().into_iter().map(|info| info.owner).collect()
    }

    #[tokio::test]
    async fn closes_one_a_data_source_or_all() {
        let sessions = OpenSessions::default();
        let lost = Arc::new(FakeCloser::default());
        let _held = [
            sessions.register("a", "console 1", Arc::new(FakeCloser::default())),
            sessions.register("a", "console 2", lost.clone()),
            sessions.register("b", "explorer", Arc::new(FakeCloser::default())),
            sessions.register("c", "table", Arc::new(FakeCloser::default())),
        ];

        lost.close().await;
        assert_eq!(owners(&sessions), ["console 1", "explorer", "table"]);

        sessions.close(sessions.list()[0].id).await;
        assert_eq!(owners(&sessions), ["explorer", "table"]);

        sessions.disconnect("b").await;
        assert_eq!(owners(&sessions), ["table"]);

        sessions.close_all().await;
        assert!(sessions.list().is_empty());
    }

    #[tokio::test]
    async fn tells_of_each_session_opened_closed_or_dropped() {
        let changed = Arc::new(Notify::new());
        let sessions = OpenSessions::telling(changed.clone());
        let told = async || {
            let told = timeout(Duration::from_millis(20), changed.notified()).await;
            told.is_ok()
        };
        assert!(!told().await);

        let one = sessions.register("a", "one", Arc::new(FakeCloser::default()));
        assert!(told().await);
        let _two = sessions.register("a", "two", Arc::new(FakeCloser::default()));
        assert!(told().await);

        drop(one);
        assert!(told().await);
        assert_eq!(owners(&sessions), ["two"]);

        sessions.close_all().await;
        assert!(told().await);
        assert!(!told().await);
    }
}
