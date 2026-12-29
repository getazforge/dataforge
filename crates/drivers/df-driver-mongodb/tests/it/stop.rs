use std::time::{Duration, Instant};

use df_driver_api::{DriverError, ErrorKind, Session};
use df_driver_mongodb::{MongoSession, connect};
use mongodb::bson::doc;

use crate::support::{Fixture, running};

const SLOW: &str = "{$where: 'sleep(200) || true'}";

/// A collection on which [`SLOW`] takes a minute.
async fn slow(test: &str) -> Option<Fixture> {
    let fixture = Fixture::new(test).await?;
    let documents = (0..300).map(|n| doc! {"_id": n, "n": n});
    let inserted = fixture.collection().insert_many(documents).await;
    inserted.expect("inserted");
    Some(fixture)
}

async fn assert_idle(fixture: &mut Fixture) {
    assert_eq!(running(fixture).await, 0, "the server still runs it");
    let set = fixture.rows("find({_id: 1})").await;
    assert_eq!(set.rows.len(), 1, "the session still works");
}

#[tokio::test]
async fn stop_ends_a_slow_statement_on_the_server_and_keeps_the_session() {
    let Some(mut fixture) = slow("stop").await else {
        return;
    };
    let canceller = fixture.session.canceller();
    let update = format!("updateOne({SLOW_NONE}, {{$set: {{n: 0}}}})");
    for calls in [
        format!("find({SLOW})"),
        format!("find({SLOW}).count()"),
        format!("distinct('n', {SLOW})"),
        update,
        SLOW_AGGREGATE.to_owned(),
    ] {
        let started = Instant::now();
        let (outcome, stopped) = tokio::join!(fixture.run(&calls, 1000), async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            canceller.cancel().await
        });
        assert_eq!(stopped, Ok(()), "{calls}");
        let outcome = outcome.map_err(|e| e.kind);
        assert_eq!(outcome, Err(ErrorKind::Cancelled), "{calls}");
        assert!(started.elapsed() < Duration::from_secs(5), "{calls}");
        assert_idle(&mut fixture).await;
    }
}

const SLOW_NONE: &str = "{$where: 'sleep(200) && false'}";
const SLOW_AGGREGATE: &str = "aggregate([{$project: {x: {$function: \
     {body: 'function() { sleep(200); return 1; }', args: [], lang: 'js'}}}}])";

#[tokio::test]
async fn a_stop_right_after_the_start_is_not_lost() {
    let Some(mut fixture) = slow("stop_early").await else {
        return;
    };
    let canceller = fixture.session.canceller();
    let calls = format!("find({SLOW})");
    for wait in [0, 1, 2, 5, 10] {
        let started = Instant::now();
        let (outcome, stopped) = tokio::join!(fixture.run(&calls, 1000), async {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            canceller.cancel().await
        });
        assert_eq!(stopped, Ok(()));
        let outcome = outcome.map_err(|e| e.kind);
        assert_eq!(outcome, Err(ErrorKind::Cancelled), "after {wait} ms");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_idle(&mut fixture).await;
    }
}

/// Each document is large, so the server sends them in several batches.
#[tokio::test]
async fn a_stop_while_more_is_fetched_ends_the_statement() {
    let Some(mut fixture) = Fixture::new("stop_fetch").await else {
        return;
    };
    let large = "x".repeat(4_000_000);
    let documents = (0..30).map(|n| doc! {"_id": n, "large": &large});
    let inserted = fixture.collection().insert_many(documents).await;
    inserted.expect("inserted");
    let canceller = fixture.session.canceller();
    let calls = "find({$where: 'sleep(100) || true'}, {large: 1})";
    // The first batch is full after four documents, so this falls in a later one.
    let (outcome, stopped) = tokio::join!(fixture.run(calls, 1000), async {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        canceller.cancel().await
    });
    assert_eq!(stopped, Ok(()));
    assert_eq!(outcome.map_err(|e| e.kind), Err(ErrorKind::Cancelled));
    assert_idle(&mut fixture).await;
}

#[tokio::test]
async fn a_stop_with_nothing_running_does_not_touch_the_next_statement() {
    let Some(mut fixture) = Fixture::new("stop_idle").await else {
        return;
    };
    fixture.changed("insertOne({_id: 1})").await;
    assert_eq!(fixture.session.canceller().cancel().await, Ok(()));
    assert_eq!(fixture.rows("find()").await.rows.len(), 1);
}

#[tokio::test]
async fn closing_ends_a_slow_statement_and_the_session() {
    let Some(mut fixture) = slow("close").await else {
        return;
    };
    let closer = fixture.session.closer();
    assert!(!closer.is_closed());
    let started = Instant::now();
    let calls = format!("find({SLOW})");
    let (outcome, ()) = tokio::join!(fixture.run(&calls, 1000), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        closer.close().await;
    });
    let closed = |err: DriverError| (err.kind, err.message);
    let expected = Err((ErrorKind::Connection, "the session is closed".to_owned()));
    assert_eq!(outcome.map_err(closed), expected);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(closer.is_closed());
    let after = fixture.run("find()", 1).await;
    assert_eq!(after.map_err(closed), expected);
    // Twice is no harm, and there is nothing left to stop.
    closer.close().await;
    assert_eq!(fixture.session.canceller().cancel().await, Ok(()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(running(&fixture).await, 0, "the server still runs it");
}

/// Creates the user `df_it_limited`, who may only read and write the test's database.
async fn limited_session(fixture: &Fixture) -> Result<MongoSession, DriverError> {
    let role = doc! {"role": "readWrite", "db": &fixture.config.database};
    let create = doc! {"createUser": "df_it_limited", "pwd": "it's@/", "roles": [role]};
    let admin = fixture.database.client().database("admin");
    admin
        .run_command(create)
        .await
        .expect("the user is created");
    let mut config = fixture.config.clone();
    config.user = Some("df_it_limited".to_owned());
    connect(&config, Some("it's@/")).await
}

#[tokio::test]
async fn a_user_without_privileges_on_the_server_can_stop_too() {
    let Some(mut fixture) = slow("stop_limited").await else {
        return;
    };
    let admin = fixture.database.client().database("admin");
    let drop_user = || admin.run_command(doc! {"dropUser": "df_it_limited"});
    // What a run that was killed left behind.
    let _ = drop_user().await;
    let limited = limited_session(&fixture).await;
    let ended = match limited {
        Ok(session) => {
            fixture.session = session;
            let canceller = fixture.session.canceller();
            let calls = format!("find({SLOW})");
            let (outcome, stopped) = tokio::join!(fixture.run(&calls, 1000), async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                canceller.cancel().await
            });
            let listed = fixture.session.list_schemas().await;
            Ok((outcome.map_err(|e| e.kind), stopped, listed))
        }
        Err(err) => Err(err),
    };
    let left = running(&fixture).await;
    drop_user().await.expect("the user is dropped");
    let (outcome, stopped, listed) = ended.expect("connects");
    assert_eq!(outcome, Err(ErrorKind::Cancelled));
    assert_eq!(stopped, Ok(()));
    assert_eq!(left, 0, "the server still runs it");
    assert_eq!(listed, Ok(vec![fixture.config.database.clone()]));
}
