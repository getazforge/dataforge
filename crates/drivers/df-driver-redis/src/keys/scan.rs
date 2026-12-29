use df_driver_api::{DriverError, KeyEntry, KeyKind, KeyPage};

use super::type_of;
use crate::{RedisSession, error};

/// How many times the server is asked for one page. A pattern that matches little is
/// looked for in a part of the keys at a time, and the user asks for the next.
const MAX_ROUNDS: usize = 20;

/// Keys the server looks at per round, whatever the page: few enough that it goes on
/// serving other clients.
const ROUND_KEYS: usize = 1000;

pub(crate) async fn scan(
    session: &mut RedisSession,
    pattern: &str,
    cursor: u64,
    count: usize,
) -> Result<KeyPage, DriverError> {
    // Without a pattern every key looked at is one of the page.
    let round = match pattern {
        "*" => count.clamp(1, ROUND_KEYS),
        _ => ROUND_KEYS,
    }
    .to_string();
    let mut cursor = cursor;
    let mut names: Vec<Vec<u8>> = Vec::new();
    for _ in 0..MAX_ROUNDS {
        let from = cursor.to_string();
        let reply = session
            .run(&["SCAN", &from, "MATCH", pattern, "COUNT", &round])
            .await?;
        let (next, found): (u64, Vec<Vec<u8>>) =
            redis::from_redis_value(reply).map_err(|_| error::unexpected("SCAN"))?;
        cursor = next;
        names.extend(found);
        if cursor == 0 || names.len() >= count {
            break;
        }
    }
    Ok(KeyPage {
        keys: with_types(session, names).await?,
        next: (cursor != 0).then_some(cursor),
    })
}

/// Leaves out the keys that are gone by the time their type is asked for.
async fn with_types(
    session: &mut RedisSession,
    names: Vec<Vec<u8>>,
) -> Result<Vec<KeyEntry>, DriverError> {
    let commands: Vec<[&[u8]; 2]> = names.iter().map(|name| [b"TYPE" as &[u8], name]).collect();
    let replies = session.run_all(&commands).await?;
    let mut keys = Vec::with_capacity(names.len());
    for (key, reply) in names.into_iter().zip(replies) {
        if let Some(name) = type_of(reply)? {
            keys.push(KeyEntry {
                key,
                kind: kind(name),
            });
        }
    }
    Ok(keys)
}

fn kind(name: String) -> KeyKind {
    match name.as_str() {
        "string" => KeyKind::String,
        "hash" => KeyKind::Hash,
        "list" => KeyKind::List,
        "set" => KeyKind::Set,
        "zset" => KeyKind::SortedSet,
        "stream" => KeyKind::Stream,
        _ => KeyKind::Other(name),
    }
}
