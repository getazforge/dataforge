//! Testing a data source, searching, DDL and the pages of a result.

use df_driver_api::Engine;
use serde_json::{Value, json};

use crate::client::Client;
use crate::data::TABLE;

pub async fn checks(client: &mut Client, source: &str, engine: Engine, schema: &str) {
    testing(client, source, engine).await;
    searching(client, source, schema).await;
    ddl(client, source, engine, schema).await;
    paging(client, source, engine).await;
}

async fn testing(client: &mut Client, source: &str, engine: Engine) {
    let tested = client.call("test_source", json!({"source": source})).await;
    let tested = tested.unwrap();
    assert_eq!(tested["product"], engine.to_string(), "{tested}");
    assert!(!tested["version"].as_str().unwrap().is_empty(), "{tested}");
    let encrypted = match engine {
        Engine::Sqlite => Value::Null,
        // The profile's mode is `disable`.
        _ => Value::Bool(false),
    };
    assert_eq!(tested["encrypted"], encrypted, "{tested}");
}

async fn searching(client: &mut Client, source: &str, schema: &str) {
    let search = json!({"source": source, "pattern": "MCP*item"});
    let found = client.call("search_objects", search).await.unwrap();
    let table = json!({"schema": schema, "kind": "table", "name": TABLE});
    assert_eq!(found["items"], json!([table]), "{found}");

    let search = json!({"source": source, "pattern": "mcp_it_", "kind": "view"});
    let found = client.call("search_objects", search).await.unwrap();
    assert_eq!(found["items"][0]["name"], "mcp_it_view", "{found}");
    assert_eq!(found["total"], 1, "{found}");

    let search = json!({"source": source, "pattern": "mcp_it_", "limit": 1});
    let found = client.call("search_objects", search).await.unwrap();
    assert_eq!(found["next_offset"], 1, "{found}");
}

async fn ddl(client: &mut Client, source: &str, engine: Engine, schema: &str) {
    let postgres = engine == Engine::Postgres;
    for (kind, name, written) in [
        ("table", TABLE, postgres || engine.speaks_mysql()),
        ("view", "mcp_it_view", true),
        ("index", "mcp_it_items_name_key", postgres),
        ("function", "mcp_it_write", postgres),
        (
            "sequence",
            "mcp_it_seq",
            postgres || engine == Engine::MariaDb,
        ),
    ] {
        let asked = json!({"source": source, "kind": kind, "schema": schema, "name": name});
        let answer = client.call("object_ddl", asked).await;
        assert_eq!(answer.is_ok(), written, "{source}: {kind}: {answer:?}");
        if let Ok(answer) = answer {
            let ddl = answer["ddl"].as_str().unwrap().to_lowercase();
            assert!(ddl.contains("create ") && ddl.contains(name), "{ddl}");
            assert_eq!(answer["cut"], false);
        }
    }
    let asked = json!({"source": source, "kind": "view", "schema": schema, "name": "mcp_it_no"});
    let missing = client.call("object_ddl", asked).await.unwrap_err();
    assert!(missing.contains("was not found"), "{missing}");
}

async fn paging(client: &mut Client, source: &str, engine: Engine) {
    let sql = "select id from mcp_it_items order by id";
    let two = json!({"source": source, "sql": sql, "max_rows": 2});
    let first = client.call("query", two.clone()).await.unwrap();
    assert_eq!(first["rows"], json!([["1"], ["2"]]));
    let cursor = json!({"cursor": first["cursor"]});
    let last = client.call("next_page", cursor.clone()).await.unwrap();
    assert_eq!(last["rows"], json!([["3"]]), "{last}");
    assert_eq!(last["more_rows"], false);
    assert_eq!(last.get("cursor"), None, "{last}");
    let gone = client.call("next_page", cursor).await.unwrap_err();
    assert!(gone.contains("run the query again"), "{gone}");

    // More values than an answer holds: each row is given once, in some page.
    let large = "select a.note, b.id, c.id, d.id, e.id from mcp_it_items a, mcp_it_items b, \
                 mcp_it_items c, mcp_it_items d, mcp_it_items e where a.id = 1";
    let large = json!({"source": source, "sql": large, "max_rows": 1000});
    let mut page = client.call("query", large).await.unwrap();
    let mut seen = std::collections::HashSet::new();
    loop {
        for row in page["rows"].as_array().unwrap() {
            assert!(seen.insert(row.as_array().unwrap()[1..].to_vec()), "{row}");
        }
        let Some(cursor) = page.get("cursor") else {
            break;
        };
        let next = json!({"cursor": cursor});
        page = client.call("next_page", next).await.unwrap();
    }
    assert_eq!(seen.len(), 81, "{source}");

    let mut cursors = Vec::new();
    for _ in 0..5 {
        let page = client.call("query", two.clone()).await.unwrap();
        cursors.push(json!({"cursor": page["cursor"]}));
    }
    let oldest = client.call("next_page", cursors[0].clone()).await;
    assert!(oldest.unwrap_err().contains("run the query again"));
    // The rest are read to their end, or an open one would hold the table's lock.
    for cursor in &cursors[1..] {
        let page = client.call("next_page", cursor.clone()).await.unwrap();
        assert_eq!(page["rows"], json!([["3"]]));
    }

    // Not all of these say that they return rows before they run.
    if engine.speaks_mysql() {
        for sql in [
            "show tables",
            "show create table mcp_it_items",
            "show warnings",
            "show processlist",
            "describe mcp_it_items",
            "show grants",
        ] {
            let read = client
                .call("query", json!({"source": source, "sql": sql}))
                .await;
            assert!(read.is_ok(), "{source}: {sql}: {read:?}");
        }
    }
}
