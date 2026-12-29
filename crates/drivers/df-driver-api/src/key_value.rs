//! What a store of keys offers besides [`Session`](crate::Session): its keys are listed by
//! pattern, not by schema, and each holds a value of its own type instead of rows.
//!
//! Keys, fields and values are bytes: a store keeps whatever a client wrote, and only the
//! bytes themselves name a key for certain.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;

use crate::DriverError;

/// `database` is one of the names [`Session::list_schemas`](crate::Session::list_schemas)
/// returns.
#[async_trait]
pub trait KeyValueStore: Send {
    /// About `count` keys that match the glob `pattern`, from `cursor` on; `0` starts. A
    /// page can hold fewer, even none, and still not be the last. A key that is there from
    /// the first page to the last is in at least one of them, and may be in two.
    async fn scan_keys(
        &mut self,
        database: &str,
        pattern: &str,
        cursor: u64,
        count: usize,
    ) -> Result<KeyPage, DriverError>;

    /// The value of `key`, up to `max_items` of its elements; `None` when there is no such
    /// key.
    async fn read_key(
        &mut self,
        database: &str,
        key: &[u8],
        max_items: usize,
    ) -> Result<Option<KeyValue>, DriverError>;

    /// Sets a field of the hash `key` that still holds `edit.old`. False, with nothing
    /// written, when it does not.
    async fn set_hash_field(
        &mut self,
        database: &str,
        key: &[u8],
        edit: &HashFieldEdit,
    ) -> Result<bool, DriverError>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyPage {
    pub keys: Vec<KeyEntry>,
    /// Where the next page starts; `None` after the last one.
    pub next: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEntry {
    pub key: Vec<u8>,
    pub kind: KeyKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyKind {
    String,
    Hash,
    List,
    Set,
    SortedSet,
    Stream,
    /// A module's type, by the server's name for it.
    Other(String),
}

impl fmt::Display for KeyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::String => "string",
            Self::Hash => "hash",
            Self::List => "list",
            Self::Set => "set",
            Self::SortedSet => "sorted set",
            Self::Stream => "stream",
            Self::Other(name) => name,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyValue {
    pub content: KeyContent,
    /// How long until the key expires; `None` when it does not.
    pub expires_in: Option<Duration>,
    /// The key holds more than was read.
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyContent {
    String(Vec<u8>),
    /// Fields and their values.
    Hash(Vec<(Vec<u8>, Vec<u8>)>),
    List(Vec<Vec<u8>>),
    Set(Vec<Vec<u8>>),
    /// Members and their scores as the server prints them, by score.
    SortedSet(Vec<(Vec<u8>, String)>),
    Stream(Vec<StreamEntry>),
    /// A module's type, whose value is not read.
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamEntry {
    pub id: String,
    pub fields: Vec<(Vec<u8>, Vec<u8>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HashFieldEdit {
    pub field: Vec<u8>,
    /// The value the user saw.
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}
