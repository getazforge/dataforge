use std::collections::BTreeSet;
use std::time::Duration;

use df_driver_api::{
    DriverError, HashFieldEdit, KeyContent, KeyKind, KeyValue, KeyValueStore, Session,
};

use crate::support::Keys;

fn bytes(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

async fn read(keys: &mut Keys, key: &str, max: usize) -> Option<KeyValue> {
    let read = keys.session.read_key("0", key.as_bytes(), max).await;
    read.expect("the key is read")
}

#[tokio::test]
async fn pages_find_every_key_of_a_pattern_and_only_those() {
    let Some(mut keys) = Keys::new("scan").await else {
        return;
    };
    let prefix = keys.name("");
    let fill = "for i = 1, 2500 do redis.call('SET', ARGV[1] .. i, i) end";
    keys.run(&format!("EVAL \"{fill}\" 0 {prefix}")).await;
    let pattern = format!("{prefix}*");
    let (mut found, mut cursor, mut pages) = (BTreeSet::new(), 0, 0);
    loop {
        let page = keys.session.scan_keys("0", &pattern, cursor, 500).await;
        let page = page.expect("a page");
        assert!(page.keys.len() < 2500, "a page is a part of the keys");
        for entry in page.keys {
            assert_eq!(entry.kind, KeyKind::String);
            assert!(entry.key.starts_with(prefix.as_bytes()));
            found.insert(entry.key);
        }
        pages += 1;
        match page.next {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(found.len(), 2500);
    assert!(pages > 1);
    let sent = keys.session.take_sent();
    assert!(!sent.iter().any(|command| command.starts_with("KEYS")));
}

#[tokio::test]
async fn each_type_is_read_whole_or_cut() {
    let Some(mut keys) = Keys::new("types").await else {
        return;
    };
    let k = keys.name("");
    for command in [
        format!("SET {k}string \"a\\xff\""),
        format!("HSET {k}hash f1 v1 f2 v2 f3 v3"),
        format!("RPUSH {k}list a b c"),
        format!("SADD {k}set x y z"),
        format!("ZADD {k}zset 1.5 a 2 b 3 c"),
        format!("XADD {k}stream 1-0 a 1 b 2"),
        format!("XADD {k}stream 2-0 c 3"),
        format!("XADD {k}stream 3-0 d 4"),
    ] {
        keys.run(&command).await;
    }
    let page = keys.session.scan_keys("0", &format!("{k}*"), 0, 100).await;
    let kinds: BTreeSet<String> = page
        .expect("a page")
        .keys
        .iter()
        .map(|entry| entry.kind.to_string())
        .collect();
    let expected = ["hash", "list", "set", "sorted set", "stream", "string"];
    assert_eq!(kinds.iter().collect::<Vec<_>>(), expected.each_ref());

    for (name, elements) in [
        ("hash", 3),
        ("list", 3),
        ("set", 3),
        ("zset", 3),
        ("stream", 3),
    ] {
        for (max, len, more) in [(2, 2, true), (3, elements, false)] {
            let value = read(&mut keys, &format!("{k}{name}"), max).await;
            let value = value.expect("the key is there");
            let read = match &value.content {
                KeyContent::Hash(fields) => fields.len(),
                KeyContent::List(items) | KeyContent::Set(items) => items.len(),
                KeyContent::SortedSet(members) => members.len(),
                KeyContent::Stream(entries) => entries.len(),
                other => panic!("{name} was read as {other:?}"),
            };
            assert_eq!((read, value.has_more), (len, more), "{name} up to {max}");
        }
    }
    let content = async |keys: &mut Keys, name: &str| {
        let value = read(keys, &format!("{k}{name}"), 10).await;
        value.expect("the key is there").content
    };
    let string = content(&mut keys, "string").await;
    assert_eq!(string, KeyContent::String(b"a\xff".to_vec()));
    let KeyContent::SortedSet(members) = content(&mut keys, "zset").await else {
        panic!("a sorted set");
    };
    assert_eq!(members[0], (bytes("a"), "1.5".to_owned()));
    let KeyContent::Stream(entries) = content(&mut keys, "stream").await else {
        panic!("a stream");
    };
    assert_eq!(entries[0].id, "1-0");
    assert_eq!(entries[0].fields[1], (bytes("b"), bytes("2")));
}

#[tokio::test]
async fn a_large_hash_is_read_in_part() {
    let Some(mut keys) = Keys::new("large").await else {
        return;
    };
    let key = keys.name("hash");
    let fill = "for i = 1, 20000 do redis.call('HSET', KEYS[1], 'f' .. i, i) end";
    keys.run(&format!("EVAL \"{fill}\" 1 {key}")).await;
    keys.session.take_sent();
    let value = read(&mut keys, &key, 500).await.expect("the hash");
    let KeyContent::Hash(fields) = value.content else {
        panic!("a hash");
    };
    assert_eq!((fields.len(), value.has_more), (500, true));
    let sent = keys.session.take_sent();
    assert!(!sent.iter().any(|command| command.starts_with("HGETALL")));
}

#[tokio::test]
async fn says_when_a_key_expires_or_is_not_there() {
    let Some(mut keys) = Keys::new("expiry").await else {
        return;
    };
    let key = keys.name("k");
    assert_eq!(read(&mut keys, &key, 10).await, None);
    keys.run(&format!("SET {key} v")).await;
    let value = read(&mut keys, &key, 10).await.expect("the key");
    assert_eq!(value.expires_in, None);
    keys.run(&format!("EXPIRE {key} 100")).await;
    let left = read(&mut keys, &key, 10).await.expect("the key").expires_in;
    let left = left.expect("it expires");
    assert!(left <= Duration::from_secs(100) && left > Duration::from_secs(50));
}

#[tokio::test]
async fn a_field_is_saved_only_over_the_value_that_was_read() {
    let Some(mut keys) = Keys::new("edit").await else {
        return;
    };
    let key = keys.name("hash");
    keys.run(&format!("HSET {key} name before qty 5")).await;
    let edit = |old: &str, new: &str| HashFieldEdit {
        field: bytes("name"),
        old: bytes(old),
        new: bytes(new),
    };
    let get = format!("HGET {key} name");
    keys.session.take_sent();
    let first = edit("before", "two words");
    let saved = keys.session.set_hash_field("0", key.as_bytes(), &first);
    assert_eq!(saved.await, Ok(true));
    let hset = format!("HSET {key} name \"two words\"");
    assert!(keys.session.take_sent().contains(&hset));
    assert_eq!(keys.one(&get).await.as_deref(), Some("two words"));

    // Another client changed it, or deleted the field, since it was read.
    let stale = keys.session.set_hash_field("0", key.as_bytes(), &first);
    assert_eq!(stale.await, Ok(false));
    keys.run(&format!("HDEL {key} name")).await;
    let gone = edit("two words", "after");
    let gone = keys.session.set_hash_field("0", key.as_bytes(), &gone);
    assert_eq!(gone.await, Ok(false));
    assert_eq!(keys.one(&get).await, None);

    // No transaction is left open by any of them.
    assert_eq!(keys.one("PING").await.as_deref(), Some("PONG"));
}

#[tokio::test]
async fn a_field_of_another_type_of_key_is_the_servers_error() {
    let Some(mut keys) = Keys::new("wrongtype").await else {
        return;
    };
    let key = keys.name("k");
    keys.run(&format!("SET {key} v")).await;
    let edit = HashFieldEdit {
        field: bytes("f"),
        old: bytes("a"),
        new: bytes("b"),
    };
    let refused = keys.session.set_hash_field("0", key.as_bytes(), &edit);
    let code = |err: DriverError| err.code.unwrap_or_default();
    assert_eq!(refused.await.map_err(code), Err("WRONGTYPE".to_owned()));
    assert_eq!(keys.one("PING").await.as_deref(), Some("PONG"));
}

/// Database 9 holds nothing but this test's key.
#[tokio::test]
async fn databases_with_keys_are_listed_and_browsed_apart() {
    let Some(mut keys) = Keys::new("databases").await else {
        return;
    };
    let key = keys.name("k");
    keys.run("SELECT 9").await;
    keys.run(&format!("SET {key} nine EX 60")).await;
    let listed = keys.session.list_schemas().await.expect("the databases");
    assert!(listed.contains(&"0".to_owned()) && listed.contains(&"9".to_owned()));
    let nine = keys.session.read_key("9", key.as_bytes(), 1).await;
    // The user's own `SELECT` does not mislead what is browsed.
    keys.run("SELECT 9").await;
    let zero = read(&mut keys, &key, 1).await;
    keys.run("SELECT 9").await;
    keys.run(&format!("DEL {key}")).await;
    keys.run("SELECT 0").await;
    let nine = nine.expect("the key is read").expect("the key is there");
    assert_eq!(nine.content, KeyContent::String(bytes("nine")));
    assert_eq!(zero, None);
}
