use std::time::Duration;

use df_driver_api::{ErrorKind, Param, Session};
use df_driver_redis::connect;

use crate::support::{Keys, test_server};

#[tokio::test]
async fn says_what_the_server_is() {
    let Some(config) = test_server() else { return };
    let mut session = connect(&config, None).await.expect("connects");
    let info = session.server_info().await.expect("server info");
    assert!(["Redis", "Valkey"].contains(&info.product.as_str()));
    assert!(info.version.contains('.'), "{}", info.version);
}

#[tokio::test]
async fn a_login_the_server_does_not_know_is_refused() {
    let Some(mut config) = test_server() else {
        return;
    };
    config.user = Some("df_it_nobody".to_owned());
    for password in [Some("wrong"), None] {
        let err = connect(&config, password).await.expect_err("refused");
        assert_eq!(err.kind, ErrorKind::Server);
        assert_eq!(err.code.as_deref(), Some("WRONGPASS"));
    }
}

#[tokio::test]
async fn logs_in_with_a_user_and_with_a_password_alone() {
    let Some(mut keys) = Keys::new("login").await else {
        return;
    };
    let Some(mut config) = test_server() else {
        return;
    };
    keys.run("ACL SETUSER df_it_login reset on \">it's\" allkeys +@read +@connection")
        .await;
    config.user = Some("df_it_login".to_owned());
    let connected = connect(&config, Some("it's")).await;
    let listed = match connected {
        Ok(mut session) => session.list_schemas().await,
        Err(err) => Err(err),
    };
    keys.run("ACL DELUSER df_it_login").await;
    // The user may not ask which databases have keys, and still has its own.
    assert_eq!(listed, Ok(vec!["0".to_owned()]));

    // The server has no password for the user a lone one is for, and says so.
    config.user = None;
    let err = connect(&config, Some("p")).await.expect_err("refused");
    assert_eq!(err.kind, ErrorKind::Server);
    assert!(err.message.contains("without any password"), "{err}");
}

#[tokio::test]
async fn a_server_that_is_not_there_fails_as_a_connection() {
    let Some(mut config) = test_server() else {
        return;
    };
    config.port = 1;
    let err = connect(&config, None).await.expect_err("refused");
    assert_eq!(err.kind, ErrorKind::Connection);
}

#[tokio::test]
async fn replies_of_every_shape_are_rows() {
    let Some(mut keys) = Keys::new("replies").await else {
        return;
    };
    let key = keys.name("k");
    assert_eq!(keys.one("PING").await.as_deref(), Some("PONG"));
    let set = format!("SET {key} \"two words\\n\"");
    assert_eq!(keys.one(&set).await.as_deref(), Some("OK"));
    let get = format!("GET {key}");
    assert_eq!(keys.one(&get).await.as_deref(), Some("two words\n"));
    assert_eq!(
        keys.one(&format!("EXISTS {key}")).await.as_deref(),
        Some("1")
    );
    assert_eq!(keys.one(&format!("GET {key}:none")).await, None);
    let mget = format!("MGET {key} {key}:none");
    assert_eq!(keys.run(&mget).await, [Some("two words\n".into()), None]);
    let nested = keys.run("EVAL \"return {1,{'a',2}}\" 0").await;
    assert_eq!(nested, [Some("1".into()), Some("[\"a\",2]".into())]);
    assert!(
        keys.run(&format!("LRANGE {key}:none 0 -1"))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn an_error_keeps_the_servers_code_and_the_session() {
    let Some(mut keys) = Keys::new("errors").await else {
        return;
    };
    let key = keys.name("k");
    keys.run(&format!("SET {key} text")).await;
    let failed = |err: df_driver_api::DriverError| (err.kind, err.code.unwrap_or_default());
    let wrong = keys.session.execute(&format!("HGETALL {key}"), 10).await;
    assert_eq!(
        wrong.map_err(failed),
        Err((ErrorKind::Server, "WRONGTYPE".to_owned()))
    );
    let unknown = keys.session.execute("NOSUCHCOMMAND", 10).await;
    assert_eq!(
        unknown.map_err(failed),
        Err((ErrorKind::Server, "ERR".to_owned()))
    );
    // One failure among the replies of a transaction does not hide the others.
    keys.run("MULTI").await;
    keys.run(&format!("APPEND {key} !")).await;
    keys.run(&format!("INCR {key}")).await;
    let replies = keys.run("EXEC").await;
    assert_eq!(replies[0].as_deref(), Some("5"));
    let second = replies[1].as_deref().unwrap_or_default();
    assert!(second.starts_with("[ERR] "), "{second}");
}

#[tokio::test]
async fn what_is_not_one_command_is_refused_before_it_is_sent() {
    let Some(mut keys) = Keys::new("refused").await else {
        return;
    };
    keys.session.take_sent();
    let param = [Some(Param::Text("x".to_owned()))];
    let refused = [
        keys.session.execute("GET \"open", 1).await,
        keys.session.execute("SUBSCRIBE news", 1).await,
        keys.session.execute_with_params("GET a", &param, 1).await,
    ];
    for outcome in refused {
        assert_eq!(outcome.map_err(|e| e.kind), Err(ErrorKind::Unsupported));
    }
    assert!(keys.session.take_sent().is_empty());
}

#[tokio::test]
async fn stop_ends_a_blocked_command_and_keeps_the_session() {
    let Some(mut keys) = Keys::new("stop").await else {
        return;
    };
    let canceller = keys.session.canceller();
    let blpop = format!("BLPOP {} 30", keys.name("queue"));
    let (outcome, stopped) = tokio::join!(keys.session.execute(&blpop, 1), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        canceller.cancel().await
    });
    assert_eq!(stopped, Ok(()));
    assert_eq!(outcome.map_err(|e| e.kind), Err(ErrorKind::Cancelled));
    assert_eq!(keys.one("PING").await.as_deref(), Some("PONG"));
}

#[tokio::test]
async fn closing_ends_a_blocked_command_and_the_session() {
    let Some(mut keys) = Keys::new("close").await else {
        return;
    };
    let closer = keys.session.closer();
    let blpop = format!("BLPOP {} 30", keys.name("queue"));
    let (outcome, ()) = tokio::join!(keys.session.execute(&blpop, 1), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        closer.close().await;
    });
    assert_eq!(outcome.map_err(|e| e.kind), Err(ErrorKind::Connection));
    assert!(closer.is_closed());
    let after = keys.session.execute("PING", 1).await;
    assert_eq!(after.map_err(|e| e.kind), Err(ErrorKind::Connection));
}
