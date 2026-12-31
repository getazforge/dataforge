//! The keys of a key-value data source: a page of them, the value of one, and saving a
//! hash field.

use std::future::Future;

use df_core::{CoreError, KeyBrowser};
use df_driver_api::{ErrorKind, HashFieldEdit, KeyPage, KeyValue};

use super::{Backend, BrowseCommand, Core, Opener, get_or_open};

/// A key and the database it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyAt {
    pub database: String,
    pub key: Vec<u8>,
}

/// Which keys are asked for; `cursor` is `0`, or the last page's `next`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySearch {
    pub database: String,
    pub pattern: String,
    pub cursor: u64,
}

impl Backend {
    pub fn keys(&self, search: KeySearch) -> impl Future<Output = Result<KeyPage, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Keys(search, reply))
    }

    pub fn open_key(&self, at: KeyAt) -> impl Future<Output = Result<KeyValue, String>> + use<> {
        self.browse(move |reply| BrowseCommand::OpenKey(at, reply))
    }

    /// Saves a field of the hash at `at`, and reads the hash again.
    pub fn edit_field(
        &self,
        at: KeyAt,
        edit: HashFieldEdit,
    ) -> impl Future<Output = Result<KeyValue, String>> + use<> {
        self.browse(move |reply| BrowseCommand::EditField(at, edit, reply))
    }
}

impl Core {
    pub(super) async fn list_keys(&self, search: KeySearch) -> Result<KeyPage, CoreError> {
        let KeySearch {
            database,
            pattern,
            cursor,
        } = search;
        self.with_keys(async |keys| keys.keys(&database, &pattern, cursor).await)
            .await
    }

    pub(super) async fn open_key(&self, at: KeyAt) -> Result<KeyValue, CoreError> {
        self.with_keys(async |keys| keys.open(&at.database, &at.key).await)
            .await
    }

    pub(super) async fn edit_field(
        &self,
        at: KeyAt,
        edit: HashFieldEdit,
    ) -> Result<KeyValue, CoreError> {
        self.with_keys(async |keys| {
            keys.edit_field(&at.database, &at.key, &edit).await?;
            keys.open(&at.database, &at.key).await
        })
        .await
    }

    async fn with_keys<T>(
        &self,
        work: impl AsyncFnOnce(&mut KeyBrowser) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let mut slot = self.keys.lock().await;
        let open = async { Ok(KeyBrowser::new(self.session(Opener::Keys).await?)) };
        let keys = get_or_open(&mut slot, open).await?;
        let result = work(keys).await;
        // Nothing shows these commands, and a page of keys sends hundreds.
        keys.take_sent();
        // A server that closes idle clients must not leave the explorer without a session.
        if matches!(&result, Err(CoreError::Driver(error)) if error.kind == ErrorKind::Connection) {
            *slot = None;
        }
        result
    }
}
