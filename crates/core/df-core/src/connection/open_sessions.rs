use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use df_driver_api::{Closer, Session};
use forge_secrets::SecretStore;

use super::{ConnectionProfile, open_session};
use crate::CoreError;

type ByDataSource = HashMap<String, Vec<Arc<dyn Closer>>>;

/// The sessions DataForge holds open, by data source, so that disconnecting one ends
/// them all. Tabs and the explorer open their sessions here.
#[derive(Debug, Default)]
pub struct OpenSessions {
    by_data_source: Mutex<ByDataSource>,
}

impl OpenSessions {
    pub async fn open(
        &self,
        profile: &ConnectionProfile,
        secrets: &dyn SecretStore,
    ) -> Result<Box<dyn Session>, CoreError> {
        let session = open_session(profile, secrets).await?;
        let mut sources = self.sources();
        let closers = sources.entry(profile.config.name.clone()).or_default();
        // Sessions of tabs closed since are gone already.
        closers.retain(|closer| !closer.is_closed());
        closers.push(session.closer());
        Ok(session)
    }

    /// Ends every session of the data source. Whoever owns one keeps what it holds;
    /// only the connection is gone.
    pub async fn disconnect(&self, data_source: &str) {
        let closers = self.sources().remove(data_source).unwrap_or_default();
        for closer in closers {
            closer.close().await;
        }
    }

    fn sources(&self) -> MutexGuard<'_, ByDataSource> {
        // Every change is a single map or vector operation, so a poisoned lock holds a
        // consistent value.
        self.by_data_source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
