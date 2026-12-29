//! Cancelling a running statement. See `driver.rs` for the variables these tests need.

use std::time::{Duration, Instant};

use df_driver_api::{ErrorKind, Session};

use super::driver::one;
use crate::support::session;

#[tokio::test]
async fn cancel_stops_the_statement_and_keeps_the_session() {
    let Some(mut s) = session().await else { return };
    let canceller = s.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let err = s.execute("select sleep(10)", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}

/// The server ignores a `KILL QUERY` that finds the session between preparing and executing.
#[tokio::test]
async fn cancel_between_preparing_and_executing_is_not_lost() {
    let Some(mut s) = session().await else { return };
    let canceller = s.canceller();
    let started = Instant::now();
    {
        let mut statement = s.execute("select sleep(10)", 1);
        // Sends the preparation; its answer waits unread until the cancel is done.
        assert!(futures_util::poll!(statement.as_mut()).is_pending());
        canceller.cancel().await.unwrap();
        assert_eq!(statement.await.unwrap_err().kind, ErrorKind::Cancelled);
    }
    {
        // Another text, as the client keeps the statements it prepared.
        let mut scan = s.scan("select sleep(11)");
        assert!(futures_util::poll!(scan.as_mut()).is_pending());
        canceller.cancel().await.unwrap();
        assert_eq!(scan.await.err().unwrap().kind, ErrorKind::Cancelled);
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(one(&mut s, "select 1").await.as_deref(), Some("1"));
}
