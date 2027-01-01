//! What is checked on each engine.

use df_core::connection::{AiAccess, PasswordStorage};
use df_driver_api::Engine;
use serde_json::json;

use crate::checks::checks;
use crate::client::Client;
use crate::data::{create_data, drop_data};
use crate::sources::{Direct, config_home, profile, save};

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
        sources_the_assistant_edits(&mut client, &home).await;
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
    let server = |more: serde_json::Value| {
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
    let verified = df_driver_api::SslMode::VerifyFull { root_cert: None };
    assert_eq!(added.profile.config.ssl_mode, verified);

    let redis = profile("cache", Engine::Redis, 6379, "0");
    save(home, redis, PasswordStorage::Keychain, AiAccess::ReadOnly);
    let error = client
        .call("list_objects", json!({"source": "cache"}))
        .await
        .unwrap_err();
    assert_eq!(error, "Redis is not supported yet");
}

/// `shop`, which ends without AI access.
#[cfg(target_os = "linux")]
async fn sources_the_assistant_edits(client: &mut Client, home: &std::path::Path) {
    const SECRET: &str = "Audit_pass1!";
    let before = crate::sources::saved(home, "shop");
    for refused in [
        json!({"source": "shop", "password": SECRET}),
        json!({"source": "shop", "url": format!("sqlite://ann:{SECRET}@db")}),
        json!({"source": "shop", "properties": {"password": SECRET}}),
        json!({"source": "shop", "database": format!("file:shop?key={SECRET}")}),
        json!({"source": "shop", "ai_access": "read_only"}),
        json!({"source": "shop", "read_only": false}),
        json!({"source": "shop", "environment": "development"}),
        json!({"source": "shop", "tls_mode": "require"}),
    ] {
        let answer = client.call("edit_source", refused.clone()).await;
        assert!(answer.is_err(), "{refused}");
        assert!(!answer.unwrap_err().contains(SECRET), "{refused}");
    }
    assert_eq!(crate::sources::saved(home, "shop"), before);

    let edit = json!({"source": "shop", "name": "store", "properties": {"busy_timeout": "100"}});
    let edited = client.call("edit_source", edit).await.unwrap();
    assert_eq!(
        edited,
        json!({"name": "store", "changed": ["name", "properties"], "ai_access": "read_only"})
    );
    let read = json!({"source": "store", "sql": "select 1"});
    let rows = client.call("query", read.clone()).await.unwrap();
    assert_eq!(rows["rows"], json!([["1"]]));

    let edit = json!({"source": "store", "database": "other.sqlite"});
    let edited = client.call("edit_source", edit).await.unwrap();
    assert_eq!(
        edited,
        json!({"name": "store", "changed": ["database"], "ai_access": "off"})
    );
    let refused = client.call("query", read).await.unwrap_err();
    assert_eq!(refused, "no data source called `store` has AI access");
}
