//! The plain `redis` client: one command line at a time, each reply line a row.

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use df_sql::command_line;
use redis::Value;
use redis::aio::MultiplexedConnection;

use super::TextRows;

pub(super) type Client = MultiplexedConnection;

pub(super) async fn connect(profile: &ConnectionProfile) -> Result<Client> {
    let config = &profile.config;
    let client = redis::Client::open((config.host.as_str(), config.port))?;
    Ok(client.get_multiplexed_async_connection().await?)
}

pub(super) async fn rows(client: &Client, line: &str) -> Result<TextRows> {
    let mut command = redis::Cmd::new();
    for word in command_line::words(line)? {
        command.arg(word);
    }
    // A handle on the same connection, which takes `&mut self` to send.
    let reply = command.query_async(&mut client.clone()).await?;
    match reply {
        Value::Array(items) => items
            .into_iter()
            .map(|item| Ok(vec![text(item)?]))
            .collect(),
        single => Ok(vec![vec![text(single)?]]),
    }
}

fn text(value: Value) -> Result<Option<String>> {
    Ok(match value {
        Value::Nil => None,
        Value::Int(number) => Some(number.to_string()),
        Value::BulkString(bytes) => Some(String::from_utf8(bytes)?),
        Value::SimpleString(text) => Some(text),
        Value::Okay => Some("OK".to_owned()),
        other => bail!("a state query cannot compare {other:?}"),
    })
}
