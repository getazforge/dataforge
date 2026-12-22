use df_driver_api::{ConnectionConfig, Engine, SslMode};

use super::{MARKER, copy_data_source, draft_from_clipboard};

fn config(engine: Engine, user: Option<&str>) -> ConnectionConfig {
    ConnectionConfig {
        name: "pg-a".to_owned(),
        engine,
        host: "127.0.0.1".to_owned(),
        port: 55432,
        database: "shop".to_owned(),
        user: user.map(str::to_owned),
        read_only: false,
        ssl_mode: SslMode::Disable,
    }
}

#[test]
fn a_copy_pastes_back_as_the_same_data_source() {
    let users = [None, Some("audit"), Some("ann@corp:ro /?#% josé")];
    for engine in [Engine::Postgres, Engine::MySql, Engine::MariaDb] {
        for user in users {
            for read_only in [false, true] {
                let config = ConnectionConfig {
                    read_only,
                    ssl_mode: SslMode::Disable,
                    ..config(engine, user)
                };
                let text = copy_data_source(&config).expect("the engine has a URL");
                let draft = draft_from_clipboard(&text, &[]).expect("the copy is recognised");
                assert_eq!(draft.name, config.name, "{text}");
                assert_eq!(draft.read_only, read_only, "{text}");
                assert_eq!(draft.fields.engine.engine(), engine, "{text}");
                assert_eq!(draft.fields.host, config.host, "{text}");
                assert_eq!(draft.fields.port, config.port, "{text}");
                assert_eq!(draft.fields.database, config.database, "{text}");
                assert_eq!(draft.fields.user, config.user, "{text}");
            }
        }
    }
}

#[test]
fn writes_one_line_per_member() {
    assert_eq!(
        copy_data_source(&config(Engine::Postgres, Some("audit"))).as_deref(),
        Some(
            "# DataForge data source\nname: pg-a\nengine: PostgreSQL\n\
             url: postgres://audit@127.0.0.1:55432/shop\nread-only: false\n"
        )
    );
}

#[test]
fn engines_without_a_url_are_not_copied() {
    for engine in [
        Engine::Sqlite,
        Engine::SqlServer,
        Engine::MongoDb,
        Engine::Redis,
    ] {
        assert_eq!(copy_data_source(&config(engine, None)), None, "{engine}");
    }
}

#[test]
fn a_line_break_in_the_name_stays_on_its_line() {
    let config = ConnectionConfig {
        name: "a\r\nurl: x".to_owned(),
        ..config(Engine::Postgres, None)
    };
    let text = copy_data_source(&config).expect("the engine has a URL");
    let name = draft_from_clipboard(&text, &[]).map(|draft| draft.name);
    assert_eq!(name.as_deref(), Some("a  url: x"));
}

#[test]
fn a_pasted_copy_takes_the_first_free_suffix() {
    let text = copy_data_source(&config(Engine::Postgres, None)).expect("the engine has a URL");
    let table: [(&[&str], &str); 5] = [
        (&[], "pg-a"),
        (&["pg-b", "pg-a [2]"], "pg-a"),
        (&["pg-a"], "pg-a [2]"),
        (&["pg-a", "pg-a [2]"], "pg-a [3]"),
        (&["pg-a [3]", "pg-a"], "pg-a [2]"),
    ];
    for (taken, expected) in table {
        let name = draft_from_clipboard(&text, taken).map(|draft| draft.name);
        assert_eq!(name.as_deref(), Some(expected), "{taken:?}");
    }
}

#[test]
fn offers_a_draft_for_a_url() {
    let draft = draft_from_clipboard("jdbc:mysql://127.0.0.1:53306/shop", &[]);
    assert_eq!(
        draft.map(|draft| draft.name).as_deref(),
        Some("shop@127.0.0.1")
    );
}

#[test]
fn accepts_windows_line_endings() {
    let text = copy_data_source(&config(Engine::Postgres, None)).expect("the engine has a URL");
    assert!(draft_from_clipboard(&text.replace('\n', "\r\n"), &[]).is_some());
}

#[test]
fn offers_nothing_for_other_text() {
    let copy =
        copy_data_source(&config(Engine::Postgres, Some("audit"))).expect("the engine has a URL");
    let almost = [
        copy.replace(MARKER, "# DataForge data sources"),
        copy.replace(MARKER, "#DataSourceSettings#"),
        format!("\n{copy}"),
        format!("{copy}password: x\n"),
        format!("{copy}{copy}"),
        copy.replace("name: pg-a", "name: "),
        copy.replace("name: pg-a\n", ""),
        copy.replace("engine: PostgreSQL", "engine: MySQL"),
        copy.replace("engine: ", "engine="),
        copy.replace("audit@", "audit:x@"),
        copy.replace("url: postgres://", "url: http://"),
        copy.replace("read-only: false", "read-only: no"),
        copy.replace("read-only: false\n", ""),
    ];
    let other = [
        "",
        MARKER,
        "shop",
        "select * from shop",
        "https://example.test",
    ];
    for text in almost.iter().map(String::as_str).chain(other) {
        assert_eq!(draft_from_clipboard(text, &[]), None, "{text}");
    }
}
