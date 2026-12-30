use df_driver_api::{ErrorKind, Param, Session};
use df_driver_mongodb::connect;

use crate::support::{Fixture, open, password, test_server};

#[tokio::test]
async fn says_what_the_server_is() {
    let Some(config) = test_server() else { return };
    let mut session = open(&config).await;
    let info = session.server_info().await.expect("server info");
    assert_eq!(info.product, "MongoDB");
    assert!(info.version.contains('.'), "{}", info.version);
    assert_eq!(session.take_sent(), ["db.adminCommand({buildInfo: 1})"]);
}

#[tokio::test]
async fn a_wrong_login_is_refused_without_repeating_it() {
    let Some(mut config) = test_server() else {
        return;
    };
    if config.user.is_none() {
        eprintln!("DF_TEST_MONGO_USER is not set; skipping");
        return;
    }
    for password in [Some("not-the-secret"), None] {
        let err = connect(&config, password).await.expect_err("refused");
        assert_eq!(err.kind, ErrorKind::Server, "{err}");
        assert!(err.message.contains("login failed"), "{err}");
        assert!(!err.message.contains("Kind:"), "{err}");
        assert!(!format!("{err:?}").contains("not-the-secret"));
    }
    config.user = None;
    let err = connect(&config, None).await.expect_err("refused");
    assert_eq!(
        (err.kind, err.code.as_deref()),
        (ErrorKind::Server, Some("13"))
    );
}

#[tokio::test]
async fn debug_output_has_no_password() {
    let Some(config) = test_server() else { return };
    let session = open(&config).await;
    if let Some(password) = password() {
        assert!(!format!("{session:?}").contains(&password));
        assert!(!format!("{:?}", session.canceller()).contains(&password));
    }
}

#[tokio::test]
async fn a_server_that_is_not_there_fails_at_once_as_a_connection() {
    let Some(mut config) = test_server() else {
        return;
    };
    config.port = 1;
    let started = std::time::Instant::now();
    let err = connect(&config, None).await.expect_err("refused");
    assert_eq!(err.kind, ErrorKind::Connection, "{err}");
    assert!(err.message.contains("refused"), "{err}");
    assert!(started.elapsed().as_secs() < 5);
}

#[tokio::test]
async fn an_error_keeps_the_servers_code_and_the_session() {
    let Some(mut fixture) = Fixture::new("errors").await else {
        return;
    };
    let failed = |err: df_driver_api::DriverError| (err.kind, err.code.unwrap_or_default());
    let unknown = fixture.run("find({$nope: 1})", 10).await;
    let bad_value = (ErrorKind::Server, "2".to_owned());
    assert_eq!(unknown.map_err(failed), Err(bad_value));
    assert_eq!(fixture.changed("insertOne({_id: 1})").await, 1);
    let twice = fixture.run("insertOne({_id: 1})", 10).await;
    let duplicate = (ErrorKind::Server, "11000".to_owned());
    assert_eq!(twice.map_err(failed), Err(duplicate));
    assert_eq!(fixture.rows("find()").await.rows.len(), 1);
}

#[tokio::test]
async fn what_is_not_supported_is_refused_before_it_is_sent() {
    let Some(mut fixture) = Fixture::new("refused").await else {
        return;
    };
    let param = [Some(Param::Text("x".to_owned()))];
    let other = fixture.sql("mapReduce()");
    let find = fixture.sql("find()");
    let session = &mut fixture.session;
    let refused = session.execute(&other, 1).await.expect_err("refused");
    assert_eq!(refused.kind, ErrorKind::Unsupported);
    assert_eq!(refused.position, Some("db.df_it_refused.m".len() as u32));
    let bound = session.execute_with_params(&find, &param, 1).await;
    assert_eq!(bound.map_err(|e| e.kind), Err(ErrorKind::Unsupported));
    let scanned = session.scan(&find).await.err().map(|e| e.kind);
    assert_eq!(scanned, Some(ErrorKind::Unsupported));
    assert!(session.take_sent().is_empty());
}

#[tokio::test]
async fn a_read_only_session_reads_and_does_not_write() {
    let Some(mut fixture) = Fixture::new("read_only").await else {
        return;
    };
    fixture.changed("insertOne({_id: 1})").await;
    fixture.config.read_only = true;
    fixture.session = open(&fixture.config).await;
    for calls in [
        "insertOne({_id: 2})",
        "updateOne({_id: 1}, {$set: {a: 1}})",
        "deleteOne({_id: 1})",
        "deleteMany({})",
        "createIndex({a: 1})",
        "drop()",
        "aggregate([{$out: 'df_it_read_only__out'}])",
    ] {
        let err = fixture.run(calls, 1).await.expect_err("refused");
        assert_eq!(err.kind, ErrorKind::Server);
        assert!(err.message.contains("read-only"), "{err}");
    }
    assert!(fixture.session.take_sent().is_empty());
    let rows = fixture.rows("find()").await.rows;
    assert_eq!(rows, [vec![Some("1".to_owned())]]);
}
