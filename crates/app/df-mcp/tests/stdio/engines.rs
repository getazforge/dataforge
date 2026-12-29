//! What is checked on each engine.

use df_core::connection::{AiAccess, PasswordStorage};
use df_driver_api::Engine;
use serde_json::{Value, json};

use crate::client::Client;
use crate::data::{TABLE, create_data, drop_data};
use crate::sources::{Direct, config_home, profile, save};
use crate::writes::{refused_by_the_server, writes};

const ROWS: &str = "select count(*) from mcp_it_items";

#[derive(Clone, Copy)]
pub struct ServerEngine {
    engine: Engine,
    name: &'static str,
    /// The start of the variables `_PORT`, `_USER` and `_PASSWORD`.
    variables: &'static str,
    /// The login that reads, and the one that sets the data up.
    user: &'static str,
    setup_user: &'static str,
    schema: &'static str,
    /// A read that takes far longer than a second; it holds `mcp-slow`.
    slow: &'static str,
    /// How many statements holding `mcp-slow` the server is running, but this one.
    running: &'static str,
}

pub const SERVERS: [ServerEngine; 4] = [
    ServerEngine {
        engine: Engine::Postgres,
        name: "pg",
        variables: "DF_TEST_PG",
        user: "audit",
        setup_user: "audit",
        schema: "public",
        slow: "select pg_sleep(30), 'mcp-slow'",
        running: "select count(*) from pg_stat_activity where state = 'active' \
                  and query like '%mcp-slow%' and pid <> pg_backend_pid()",
    },
    ServerEngine {
        engine: Engine::MySql,
        name: "mysql",
        variables: "DF_TEST_MYSQL",
        user: "audit",
        setup_user: "root",
        schema: "shop",
        slow: "select sleep(30), 'mcp-slow'",
        running: "select count(*) from information_schema.processlist \
                  where info like '%mcp-slow%' and id <> connection_id()",
    },
    ServerEngine {
        engine: Engine::MariaDb,
        name: "mariadb",
        variables: "DF_TEST_MARIADB",
        user: "audit",
        setup_user: "root",
        schema: "shop",
        slow: "select sleep(30), 'mcp-slow'",
        running: "select count(*) from information_schema.processlist \
                  where info like '%mcp-slow%' and id <> connection_id()",
    },
    ServerEngine {
        engine: Engine::SqlServer,
        name: "mssql",
        variables: "DF_TEST_MSSQL",
        user: "sa",
        setup_user: "sa",
        schema: "dbo",
        slow: "select max(checksum(a.name, b.name, c.name)), 'mcp-slow' from sys.all_objects a \
               cross join sys.all_columns b cross join sys.all_objects c",
        running: "select count(*) from sys.dm_exec_requests r \
                  cross apply sys.dm_exec_sql_text(r.sql_handle) t \
                  where t.text like '%mcp-slow%' and r.session_id <> @@spid",
    },
];

pub async fn sqlite() {
    #[cfg(target_os = "linux")]
    {
        let home = config_home("sqlite");
        let file = home.join("shop.sqlite");
        std::fs::write(&file, []).unwrap();
        let file = file.to_str().unwrap();
        let shop = profile("shop", Engine::Sqlite, 0, file);
        let mut direct = Direct::open(&shop, "").await;
        create_data(&mut direct, Engine::Sqlite).await;
        save(
            &home,
            shop.clone(),
            PasswordStorage::Keychain,
            AiAccess::ReadOnly,
        );
        let hidden = profile("hidden", Engine::Sqlite, 0, file);
        save(&home, hidden, PasswordStorage::Keychain, AiAccess::Off);

        let mut client = Client::binary(&home).await;
        checks(&mut client, &mut direct, "shop", Engine::Sqlite, "main").await;
        slow_read_stops(
            &mut client,
            "shop",
            "with recursive n(i) as (select 1 union all select i + 1 from n) \
             select count(*) from n",
        )
        .await;
        sources_the_assistant_adds(&mut client, &home, file).await;
        client.finish("Audit_pass1!").await;
        println!("sqlite: ok");
    }
}

pub async fn server(server: ServerEngine) {
    let variable = |what: &str| std::env::var(format!("{}_{what}", server.variables));
    let Ok(port) = variable("PORT") else {
        println!(
            "{}: {}_PORT is not set; skipped",
            server.name, server.variables
        );
        return;
    };
    let port = port.parse().unwrap();
    let user = variable("USER").unwrap_or_else(|_| server.user.to_owned());
    let password = variable("PASSWORD").unwrap_or_else(|_| "Audit_pass1!".to_owned());

    let mut shop = profile(server.name, server.engine, port, "shop");
    shop.config.user = Some(server.setup_user.to_owned());
    let mut direct = Direct::open(&shop, &password).await;
    create_data(&mut direct, server.engine).await;
    shop.config.user = Some(user);

    let home = config_home(server.name);
    let named = |name: &str| {
        let mut other = shop.clone();
        other.config.name = name.to_owned();
        other
    };
    save(
        &home,
        shop.clone(),
        PasswordStorage::Keychain,
        AiAccess::ReadOnly,
    );
    save(
        &home,
        named("hidden"),
        PasswordStorage::Keychain,
        AiAccess::Off,
    );
    save(
        &home,
        named("asked"),
        PasswordStorage::Never,
        AiAccess::ReadOnly,
    );

    let mut client = Client::in_memory(&home.join("dataforge"), &password).await;
    let asked = client
        .call("query", json!({"source": "asked", "sql": "select 1"}))
        .await;
    assert!(asked.unwrap_err().contains("in the keychain"));
    checks(
        &mut client,
        &mut direct,
        server.name,
        server.engine,
        server.schema,
    )
    .await;
    slow_read_stops(&mut client, server.name, server.slow).await;
    // The server is given a moment to take the statement off its list.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(direct.value(server.running).await, "0", "still running");
    client.finish(&password).await;
    drop_data(&mut direct, server.engine).await;
    println!("{}: ok", server.name);
}

/// Listing, describing, reading, the limits and every refusal.
async fn checks(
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
            ("list_objects", json!({"source": name})),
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

async fn slow_read_stops(client: &mut Client, source: &str, sql: &str) {
    let asked = json!({"source": source, "sql": sql, "timeout_seconds": 1});
    let started = std::time::Instant::now();
    let error = client.call("query", asked).await.unwrap_err();
    assert_eq!(error, "stopped after 1 seconds", "{source}");
    assert!(
        started.elapsed().as_secs() < 8,
        "{source}: {:?}",
        started.elapsed()
    );
}

#[cfg(target_os = "linux")]
async fn sources_the_assistant_adds(client: &mut Client, home: &std::path::Path, file: &str) {
    const SECRET: &str = "Audit_pass1!";
    let server = |more: Value| {
        let mut arguments = json!({"engine": "postgres", "host": "db.example", "database": "shop"});
        for (key, value) in more.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };
    for refused in [
        json!({"password": SECRET}),
        json!({"url": format!("postgres://ann:{SECRET}@db/shop")}),
        json!({"host": format!("ann:{SECRET}@db")}),
        json!({"database": format!("postgres://ann:{SECRET}@db/shop")}),
        json!({"database": format!("shop password={SECRET}")}),
        json!({"user": format!("ann:{SECRET}")}),
        json!({"user": format!("ann password={SECRET}")}),
        json!({"name": format!("mysql://ann:{SECRET}@db")}),
    ] {
        // Its own words may quote the argument back, so they are not kept as heard.
        let answer = client.call("add_source", server(refused.clone())).await;
        assert!(answer.is_err(), "{refused}");
        assert!(!answer.unwrap_err().contains(SECRET), "{refused}");
    }

    let added = client
        .call("add_source", server(json!({"user": "audit"})))
        .await
        .unwrap();
    assert_eq!(
        added,
        json!({"added": "shop@db.example", "ai_access": "off"})
    );
    let second = client
        .call("add_source", json!({"engine": "sqlite", "database": file}))
        .await
        .unwrap();
    assert_eq!(second["added"], "shop [2]");

    let listed = client.call("list_sources", json!({})).await.unwrap();
    assert_eq!(listed["sources"].as_array().unwrap().len(), 1, "{listed}");
    let read = json!({"source": "shop [2]", "sql": "select 1"});
    assert!(
        client
            .call("query", read)
            .await
            .unwrap_err()
            .contains("AI access")
    );
    let added = crate::sources::saved(home, "shop@db.example");
    assert_eq!(added.ai_access, AiAccess::Off);
    assert_eq!(added.profile.password, None);

    let redis = profile("cache", Engine::Redis, 6379, "0");
    save(home, redis, PasswordStorage::Keychain, AiAccess::ReadOnly);
    let error = client
        .call("list_objects", json!({"source": "cache"}))
        .await
        .unwrap_err();
    assert_eq!(error, "Redis is not supported yet");
}
