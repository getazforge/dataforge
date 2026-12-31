//! What every engine answers the same way: listing, describing, reading and refusing.

use df_driver_api::Engine;
use serde_json::{Value, json};

use crate::client::Client;
use crate::data::TABLE;
use crate::sources::Direct;
use crate::writes::{refused_by_the_server, writes};

const ROWS: &str = "select count(*) from mcp_it_items";

/// Listing, describing, reading, the limits and every refusal.
pub async fn checks(
    client: &mut Client,
    direct: &mut Direct,
    source: &str,
    engine: Engine,
    schema: &str,
) {
    let listed = client.call("list_sources", json!({})).await.unwrap();
    let names: Vec<&str> = listed["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|source| source["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&source) && !names.contains(&"hidden"),
        "{names:?}"
    );

    off_sources_answer_nothing(client).await;
    listing_and_describing(client, source, schema).await;
    reading_within_limits(client, source).await;
    crate::more_tools::checks(client, source, engine, schema).await;

    for sql in writes(engine) {
        let asked = json!({"source": source, "sql": sql});
        let answer = client.call("query", asked.clone()).await;
        assert!(answer.is_err(), "{source}: took {sql}: {answer:?}");
        // A plan runs nothing, so the server may give one: the checks below hold it to that.
        let _ = client.call("explain_query", asked).await;
    }
    for (sql, words) in refused_by_the_server(engine) {
        let asked = json!({"source": source, "sql": sql});
        let error = client.call("query", asked).await.unwrap_err();
        assert!(error.contains(words), "{source}: {sql}: {error}");
    }
    assert_eq!(direct.value(ROWS).await, "3", "{source}: rows changed");
    let notes = "select count(*) from mcp_it_items where note = 'c'";
    assert_eq!(direct.value(notes).await, "1", "{source}: a row changed");
    // Fails if a write left the table behind, or added a column to the other.
    let columns = client
        .call(
            "describe_object",
            json!({"source": source, "schema": schema, "name": TABLE}),
        )
        .await
        .unwrap();
    assert_eq!(columns["columns"].as_array().unwrap().len(), 3);
    let tables = json!({"source": source, "schema": schema, "kind": "table", "limit": 500});
    let tables = client.call("list_objects", tables).await.unwrap();
    assert!(!tables.to_string().contains("mcp_it_new"), "{tables}");
}

async fn off_sources_answer_nothing(client: &mut Client) {
    for name in ["hidden", "no such"] {
        for (tool, arguments) in [
            ("query", json!({"source": name, "sql": "select 1"})),
            ("explain_query", json!({"source": name, "sql": "select 1"})),
            ("edit_source", json!({"source": name, "user": "ann"})),
            ("list_objects", json!({"source": name})),
            ("test_source", json!({"source": name})),
            ("search_objects", json!({"source": name, "pattern": "t"})),
            (
                "object_ddl",
                json!({"source": name, "kind": "table", "schema": "s", "name": "t"}),
            ),
            (
                "describe_object",
                json!({"source": name, "schema": "s", "name": "t"}),
            ),
        ] {
            let error = client.call(tool, arguments).await.unwrap_err();
            assert_eq!(
                error,
                format!("no data source called `{name}` has AI access")
            );
        }
    }
}

async fn listing_and_describing(client: &mut Client, source: &str, schema: &str) {
    let schemas = client
        .call("list_objects", json!({"source": source, "limit": 500}))
        .await
        .unwrap();
    let wanted = json!({"kind": "schema", "name": schema});
    assert!(
        schemas["items"].as_array().unwrap().contains(&wanted),
        "{schemas}"
    );

    let mut offset = 0;
    let mut names = Vec::new();
    loop {
        let asked = json!({"source": source, "schema": schema, "offset": offset, "limit": 1});
        let page = client.call("list_objects", asked).await.unwrap();
        let items = page["items"].as_array().unwrap();
        assert!(items.len() <= 1, "{page}");
        names.extend(items.iter().map(|item| item["name"].clone()));
        match page["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    for name in [TABLE, "mcp_it_view"] {
        assert!(names.contains(&Value::from(name)), "{names:?}");
    }

    let table = json!({"source": source, "schema": schema, "name": TABLE});
    let table = client.call("describe_object", table).await.unwrap();
    assert_eq!(table["columns"][0]["name"], "id");
    assert_eq!(table["columns"][0]["nullable"], false);
    let primary = table["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["primary"] == true);
    assert_eq!(primary.unwrap()["columns"], json!(["id"]), "{table}");
    assert!(!table["indexes"].as_array().unwrap().is_empty(), "{table}");
    let view = json!({"source": source, "schema": schema, "name": "mcp_it_view"});
    let view = client.call("describe_object", view).await.unwrap();
    assert_eq!(view["columns"][0]["name"], "id");
    let missing = json!({"source": source, "schema": schema, "name": "mcp_it_missing"});
    assert!(client.call("describe_object", missing).await.is_err());
}

async fn reading_within_limits(client: &mut Client, source: &str) {
    let sql = "select id, name from mcp_it_items order by id;";
    let read = client
        .call("query", json!({"source": source, "sql": sql}))
        .await
        .unwrap();
    assert_eq!(
        read["rows"],
        json!([["1", "one"], ["2", "two"], ["3", "three"]])
    );
    assert_eq!(read["columns"][1]["name"], "name");
    assert_eq!(read["more_rows"], false);
    assert_eq!(read["cut_values"], 0);

    let two = json!({"source": source, "sql": sql, "max_rows": 2});
    let two = client.call("query", two).await.unwrap();
    assert_eq!(two["rows"].as_array().unwrap().len(), 2);
    assert_eq!(two["more_rows"], true);

    let long = "select note from mcp_it_items where id = 1";
    let long = client
        .call("query", json!({"source": source, "sql": long}))
        .await
        .unwrap();
    assert_eq!(long["cut_values"], 1);
    assert_eq!(long["rows"][0][0].as_str().unwrap().len(), 4096);

    // 243 rows of a value cut to 4 KiB are far past one answer.
    let large = "select a.note from mcp_it_items a, mcp_it_items b, mcp_it_items c, \
                 mcp_it_items d, mcp_it_items e where a.id = 1";
    let large = json!({"source": source, "sql": large, "max_rows": 1000});
    let large = client.call("query", large).await.unwrap();
    assert_eq!(large["more_rows"], true);
    assert!(large.to_string().len() < 110 * 1024);
    assert!(!large["rows"].as_array().unwrap().is_empty());

    let plan = json!({"source": source, "sql": "select * from mcp_it_items where note = 'c'"});
    let plan = client.call("explain_query", plan).await.unwrap();
    assert!(
        plan["rows"]
            .to_string()
            .to_lowercase()
            .contains("mcp_it_items"),
        "{plan}"
    );
}
