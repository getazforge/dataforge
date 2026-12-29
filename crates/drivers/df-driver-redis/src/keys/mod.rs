//! Listing keys, reading the value of one and changing a hash field.

mod read;
mod scan;

use df_driver_api::{DriverError, HashFieldEdit};
use redis::Value;

use crate::{RedisSession, error};

pub(crate) use read::read;
pub(crate) use scan::scan;

/// Sets the field only while it holds what the user saw: `WATCH` makes `EXEC` do nothing
/// if the key changes after the field is compared.
pub(crate) async fn set_hash_field(
    session: &mut RedisSession,
    key: &[u8],
    edit: &HashFieldEdit,
) -> Result<bool, DriverError> {
    session.run(&[b"WATCH", key]).await?;
    let current = session.run(&[b"HGET", key, &edit.field]).await;
    if !matches!(&current, Ok(Value::BulkString(value)) if *value == edit.old) {
        session.run(&["UNWATCH"]).await?;
        return current.map(|_| false);
    }
    session.run(&["MULTI"]).await?;
    if let Err(refused) = session.run(&[b"HSET", key, &edit.field, &edit.new]).await {
        session.run(&["DISCARD"]).await?;
        return Err(refused);
    }
    match session.run(&["EXEC"]).await? {
        Value::Nil => Ok(false),
        Value::Array(replies) => match replies.first() {
            Some(Value::ServerError(err)) => Err(error::from_server(err)),
            _ => Ok(true),
        },
        _ => Err(error::unexpected("EXEC")),
    }
}

/// What the server calls the type of `key`; `None` when there is no such key.
fn type_of(reply: Value) -> Result<Option<String>, DriverError> {
    let name: String = redis::from_redis_value(reply).map_err(|_| error::unexpected("TYPE"))?;
    Ok((name != "none").then_some(name))
}
