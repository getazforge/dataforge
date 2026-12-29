//! Browsing a store of keys: its databases, the keys of one by pattern and page by page,
//! and the value of a key, where a hash field can be edited.

mod value;

use std::collections::HashSet;

use df_driver_api::{HashFieldEdit, KeyEntry, KeyPage, KeyValue, KeyValueStore, Session};
use df_sql::command_line::shown;

use crate::CoreError;

pub use value::{editable, rows};

/// Keys asked for per page.
const PAGE_KEYS: usize = 500;

/// Elements of a value read for the viewer, as rows of a result (P-04).
const VALUE_ITEMS: usize = 500;

#[derive(Debug)]
pub struct KeyBrowser {
    session: Box<dyn Session>,
}

impl KeyBrowser {
    /// `session` should be dedicated to browsing, separate from query tabs.
    pub fn new(session: Box<dyn Session>) -> Self {
        Self { session }
    }

    pub async fn databases(&mut self) -> Result<Vec<String>, CoreError> {
        Ok(self.session.list_schemas().await?)
    }

    /// A page of the keys that match the glob `pattern`, every key when it is blank.
    /// `cursor` is `0` first, and then the last page's `next`.
    pub async fn keys(
        &mut self,
        database: &str,
        pattern: &str,
        cursor: u64,
    ) -> Result<KeyPage, CoreError> {
        let pattern = match pattern.trim() {
            "" => "*",
            pattern => pattern,
        };
        let store = self.store()?;
        Ok(store
            .scan_keys(database, pattern, cursor, PAGE_KEYS)
            .await?)
    }

    pub async fn open(&mut self, database: &str, key: &[u8]) -> Result<KeyValue, CoreError> {
        let found = self.store()?.read_key(database, key, VALUE_ITEMS).await?;
        found.ok_or_else(|| CoreError::ObjectNotFound(format!("key {}", shown(key))))
    }

    /// Saves one field of the hash `key`, unless another client changed it since it was
    /// read.
    pub async fn edit_field(
        &mut self,
        database: &str,
        key: &[u8],
        edit: &HashFieldEdit,
    ) -> Result<(), CoreError> {
        match self.store()?.set_hash_field(database, key, edit).await? {
            true => Ok(()),
            false => Err(CoreError::FieldChanged(shown(&edit.field).into_owned())),
        }
    }

    /// Commands sent since the last call.
    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }

    fn store(&mut self) -> Result<&mut dyn KeyValueStore, CoreError> {
        self.session.key_value().ok_or(CoreError::NoKeys)
    }
}

/// The keys listed so far, each once: the server may return one in two pages.
#[derive(Debug, Default)]
pub struct KeyList {
    keys: Vec<KeyEntry>,
    seen: HashSet<Vec<u8>>,
    next: Option<u64>,
}

impl KeyList {
    pub fn add(&mut self, page: KeyPage) {
        self.next = page.next;
        for entry in page.keys {
            if self.seen.insert(entry.key.clone()) {
                self.keys.push(entry);
            }
        }
    }

    pub fn keys(&self) -> &[KeyEntry] {
        &self.keys
    }

    /// Where the next page starts; `None` when every key is listed.
    pub fn next(&self) -> Option<u64> {
        self.next
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::KeyKind;

    use super::*;
    use crate::test_session::Scripted;

    fn page(keys: &[&str], next: Option<u64>) -> KeyPage {
        let entry = |key: &&str| KeyEntry {
            key: key.as_bytes().to_vec(),
            kind: KeyKind::String,
        };
        KeyPage {
            keys: keys.iter().map(entry).collect(),
            next,
        }
    }

    #[test]
    fn a_key_returned_twice_is_listed_once() {
        let mut list = KeyList::default();
        list.add(page(&["b", "a"], Some(7)));
        assert_eq!(list.next(), Some(7));
        list.add(page(&["a", "c"], None));
        let keys: Vec<_> = list.keys().iter().map(|entry| shown(&entry.key)).collect();
        assert_eq!(keys, ["b", "a", "c"]);
        assert_eq!(list.next(), None);
    }

    #[tokio::test]
    async fn an_engine_with_tables_has_no_keys() {
        let mut browser = KeyBrowser::new(Box::new(Scripted::default()));
        let refused = browser.keys("0", "", 0).await;
        assert!(matches!(refused, Err(CoreError::NoKeys)));
    }
}
