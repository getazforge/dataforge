//! The driver of Redis, and of servers that speak its protocol, on `redis`, running
//! in-process on the core's Tokio runtime.
//!
//! A statement is a command line, and its reply is a one-column result. What has no
//! equivalent in a store of keys, such as describing a table, is refused; browsing keys
//! goes through [`KeyValueStore`].

mod connect;
mod databases;
mod dial;
mod error;
mod keys;
mod link;
mod reply;
mod server_info;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ErrorKind, ExecOutcome, HashFieldEdit, KeyPage, KeyValue,
    KeyValueStore, Param, RowStream, SchemaObjects, ServerInfo, Session, TableDetails,
};
use df_sql::command_line;
use redis::Value;

use link::Link;

pub use connect::{PROPERTIES, connect};

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub struct RedisSession {
    /// The connection, shared with the canceller and the closer.
    link: Arc<Link>,
    /// The database the session was opened on.
    home: String,
    /// The database now selected; `None` when a command of the user may have changed it.
    selected: Option<String>,
    sent: Vec<String>,
}

impl Drop for RedisSession {
    fn drop(&mut self) {
        self.link.disconnect();
    }
}

impl RedisSession {
    /// Sends one command of the driver's own.
    pub(crate) async fn run<W: AsRef<[u8]>>(&mut self, words: &[W]) -> Result<Value, DriverError> {
        self.sent.push(command_line::join(words));
        self.link.send(words).await
    }

    /// Sends commands together, so that they take one round trip; their replies in order.
    pub(crate) async fn run_all<W: AsRef<[u8]>, const N: usize>(
        &mut self,
        commands: &[[W; N]],
    ) -> Result<Vec<Value>, DriverError> {
        self.sent
            .extend(commands.iter().map(|c| command_line::join(c)));
        let sends = commands.iter().map(|command| self.link.send(command));
        futures_util::future::try_join_all(sends).await
    }

    pub(crate) async fn select(&mut self, database: &str) -> Result<(), DriverError> {
        if self.selected.as_deref() != Some(database) {
            self.run(&["SELECT", database]).await?;
            self.selected = Some(database.to_owned());
        }
        Ok(())
    }
}

#[async_trait]
impl Session for RedisSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        if !params.is_empty() {
            return Err(unsupported("parameters are not supported by Redis"));
        }
        let words = command_line::words(sql)
            .map_err(|err| DriverError::new(ErrorKind::Unsupported, err.to_string()))?;
        refuse_endless(&words)?;
        self.selected = None;
        self.sent.push(sql.to_owned());
        let value = self.link.send(&words).await?;
        Ok(ExecOutcome::Rows(reply::rows(value, max_rows)))
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(unsupported("a Redis reply cannot be read in batches"))
    }

    /// The databases that hold keys, and the one the session was opened on, by number.
    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        databases::list(self).await
    }

    async fn list_schema(&mut self, _schema: &str) -> Result<SchemaObjects, DriverError> {
        Err(unsupported("a Redis database has keys, not tables"))
    }

    async fn describe_table(
        &mut self,
        _schema: &str,
        _table: &str,
    ) -> Result<TableDetails, DriverError> {
        Err(unsupported("a Redis database has keys, not tables"))
    }

    fn key_value(&mut self) -> Option<&mut dyn KeyValueStore> {
        Some(self)
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.link.clone()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.link.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    /// Redis sends no messages beside its replies.
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

#[async_trait]
impl KeyValueStore for RedisSession {
    async fn scan_keys(
        &mut self,
        database: &str,
        pattern: &str,
        cursor: u64,
        count: usize,
    ) -> Result<KeyPage, DriverError> {
        self.select(database).await?;
        keys::scan(self, pattern, cursor, count).await
    }

    async fn read_key(
        &mut self,
        database: &str,
        key: &[u8],
        max_items: usize,
    ) -> Result<Option<KeyValue>, DriverError> {
        self.select(database).await?;
        keys::read(self, key, max_items).await
    }

    async fn set_hash_field(
        &mut self,
        database: &str,
        key: &[u8],
        edit: &HashFieldEdit,
    ) -> Result<bool, DriverError> {
        self.select(database).await?;
        keys::set_hash_field(self, key, edit).await
    }
}

fn unsupported(what: &str) -> DriverError {
    DriverError::new(ErrorKind::Unsupported, what)
}

/// Refuses the commands that turn the connection into a stream, or silence it: the
/// session would wait for a reply that never comes, or take a later message for one.
fn refuse_endless(words: &[Vec<u8>]) -> Result<(), DriverError> {
    let word = |at: usize| {
        let word = words.get(at).map(Vec::as_slice).unwrap_or_default();
        String::from_utf8_lossy(word).to_ascii_uppercase()
    };
    let command = word(0);
    let endless = match command.as_str() {
        "SUBSCRIBE" | "PSUBSCRIBE" | "SSUBSCRIBE" | "MONITOR" | "SYNC" | "PSYNC" => true,
        "CLIENT" => word(1) == "REPLY",
        _ => false,
    };
    match endless {
        true => Err(unsupported(&format!(
            "`{command}` has no single reply to show, so it was not sent"
        ))),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_without_a_reply_are_refused() {
        let refused = |line: &str| {
            let words = command_line::words(line).unwrap();
            refuse_endless(&words).is_err()
        };
        for line in ["monitor", "Subscribe news", "client reply off"] {
            assert!(refused(line), "{line}");
        }
        for line in ["PING", "CLIENT ID", "PUBLISH news x", "GET monitor"] {
            assert!(!refused(line), "{line}");
        }
    }
}
