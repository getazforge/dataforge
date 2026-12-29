use std::collections::HashSet;
use std::time::Duration;

use df_driver_api::{DriverError, KeyContent, KeyValue, StreamEntry};
use redis::{FromRedisValue, Value};

use super::type_of;
use crate::{RedisSession, error};

/// The most that is read of a string, which can hold 512 MB.
const MAX_STRING_BYTES: usize = 1 << 20;

/// `PTTL` of a key that is not there. It is `-1` for one that does not expire.
const GONE: i64 = -2;

pub(crate) async fn read(
    session: &mut RedisSession,
    key: &[u8],
    max_items: usize,
) -> Result<Option<KeyValue>, DriverError> {
    let Some(kind) = type_of(session.run(&[b"TYPE", key]).await?)? else {
        return Ok(None);
    };
    let (content, has_more) = content(session, key, kind, max_items).await?;
    let left: i64 = decode("PTTL", session.run(&[b"PTTL", key]).await?)?;
    if left == GONE {
        return Ok(None);
    }
    Ok(Some(KeyValue {
        content,
        expires_in: u64::try_from(left).ok().map(Duration::from_millis),
        has_more,
    }))
}

/// The value, and whether the key holds more than `max` of its elements. Each range asks
/// for one more element than is returned, which tells.
async fn content(
    session: &mut RedisSession,
    key: &[u8],
    kind: String,
    max: usize,
) -> Result<(KeyContent, bool), DriverError> {
    let last = max.to_string();
    let last = last.as_bytes();
    Ok(match kind.as_str() {
        "string" => {
            let end = MAX_STRING_BYTES.to_string();
            let reply = session
                .run(&[b"GETRANGE", key, b"0", end.as_bytes()])
                .await?;
            let (text, cut) = cut_text(decode("GETRANGE", reply)?);
            (KeyContent::String(text), cut)
        }
        "hash" => {
            let (fields, more) = collect::<2>(session, "HSCAN", key, max).await?;
            let fields = fields.into_iter().map(<(_, _)>::from).collect();
            (KeyContent::Hash(fields), more)
        }
        "set" => {
            let (members, more) = collect::<1>(session, "SSCAN", key, max).await?;
            let members = members.into_iter().map(|[member]| member).collect();
            (KeyContent::Set(members), more)
        }
        "list" => {
            let reply = session.run(&[b"LRANGE", key, b"0", last]).await?;
            let (items, more) = cut(decode("LRANGE", reply)?, max);
            (KeyContent::List(items), more)
        }
        "zset" => {
            let words = [b"ZRANGE", key, b"0", last, b"WITHSCORES"];
            let (members, more) = cut(decode("ZRANGE", session.run(&words).await?)?, max);
            (KeyContent::SortedSet(members), more)
        }
        "stream" => {
            let count = (max + 1).to_string();
            let words = [b"XRANGE", key, b"-", b"+", b"COUNT", count.as_bytes()];
            let entries = decode("XRANGE", session.run(&words).await?)?;
            let (entries, more) = cut::<(String, _)>(entries, max);
            let entries = entries.into_iter();
            let entries = entries.map(|(id, fields)| StreamEntry { id, fields });
            (KeyContent::Stream(entries.collect()), more)
        }
        _ => (KeyContent::Other(kind), false),
    })
}

/// Reads a hash or a set, which have no ranges, with its scan `command`: never the whole
/// of a large one. Its elements are `N` parts each, and are known by the first: the scan
/// can return one twice.
async fn collect<const N: usize>(
    session: &mut RedisSession,
    command: &str,
    key: &[u8],
    max: usize,
) -> Result<(Vec<[Vec<u8>; N]>, bool), DriverError> {
    let (scan, count) = (command.as_bytes(), max.to_string());
    let mut cursor = 0;
    let mut seen = HashSet::new();
    let mut elements = Vec::new();
    loop {
        let from = cursor.to_string();
        let words = [scan, key, from.as_bytes(), b"COUNT", count.as_bytes()];
        let (next, parts): (u64, Vec<Vec<u8>>) = decode(command, session.run(&words).await?)?;
        let mut parts = parts.into_iter();
        while parts.len() >= N {
            let element: [_; N] = std::array::from_fn(|_| parts.next().unwrap_or_default());
            if seen.insert(element[0].clone()) {
                elements.push(element);
            }
        }
        cursor = next;
        if cursor == 0 || elements.len() > max {
            let (elements, more) = cut(elements, max);
            return Ok((elements, more || cursor != 0));
        }
    }
}

fn cut<T>(mut items: Vec<T>, max: usize) -> (Vec<T>, bool) {
    let more = items.len() > max;
    items.truncate(max);
    (items, more)
}

/// Text is not cut inside a character, which would make it look binary.
fn cut_text(text: Vec<u8>) -> (Vec<u8>, bool) {
    let (mut text, more) = cut(text, MAX_STRING_BYTES);
    if more
        && let Err(err) = std::str::from_utf8(&text)
        && err.error_len().is_none()
    {
        text.truncate(err.valid_up_to());
    }
    (text, more)
}

fn decode<T: FromRedisValue>(command: &str, reply: Value) -> Result<T, DriverError> {
    redis::from_redis_value(reply).map_err(|_| error::unexpected(command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_characters() {
        let mut text = vec![b'a'; MAX_STRING_BYTES - 1];
        text.extend("ñ".as_bytes());
        let (kept, more) = cut_text(text);
        assert!(more);
        assert_eq!(kept.len(), MAX_STRING_BYTES - 1);
        let (kept, more) = cut_text(vec![0xff; 3]);
        assert_eq!((kept.len(), more), (3, false));
    }
}
