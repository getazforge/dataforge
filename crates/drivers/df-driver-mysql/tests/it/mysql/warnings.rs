//! A statement's warnings as the session's notices. They run when `DF_TEST_MYSQL_PORT` is
//! set, with the variables of the driver's tests.

use crate::support::{run, session};
use df_driver_api::{ExecOutcome, Session};

pub(super) const CAST: &str = "select cast('abc' as signed)";
pub(super) const TRUNCATED: &str = "Warning 1292: Truncated incorrect INTEGER value: 'abc'";

#[tokio::test]
async fn a_warning_is_a_notice_once() {
    let Some(mut s) = session().await else { return };
    let ExecOutcome::Rows(set) = run(&mut s, CAST).await else {
        panic!("no rows");
    };
    assert_eq!(set.rows, [[Some("0".to_owned())]]);
    assert_eq!(s.take_notices(), [TRUNCATED]);
    assert!(s.take_notices().is_empty());
    assert_eq!(s.take_sent(), [CAST, "show warnings"]);
}

#[tokio::test]
async fn each_warning_of_each_statement_is_kept_in_order() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "select cast('abc' as signed), cast('de' as signed)").await;
    // A command, with a note instead of a warning.
    run(&mut s, "drop table if exists df_it_never_created").await;
    let notices = s.take_notices();
    assert_eq!(notices.len(), 3, "{notices:?}");
    assert_eq!(notices[0], TRUNCATED);
    assert_eq!(
        notices[1],
        "Warning 1292: Truncated incorrect INTEGER value: 'de'"
    );
    assert!(
        notices[2].starts_with("Note 1051: Unknown table"),
        "{notices:?}"
    );
}

#[tokio::test]
async fn no_warning_means_no_notice_and_nothing_else_is_sent() {
    let Some(mut s) = session().await else { return };
    run(&mut s, "select 1").await;
    assert!(s.take_notices().is_empty());
    assert_eq!(s.take_sent(), ["select 1"]);
}

#[tokio::test]
async fn a_failed_statement_queues_nothing() {
    let Some(mut s) = session().await else { return };
    assert!(s.execute("select * from df_it_missing", 100).await.is_err());
    assert!(s.take_notices().is_empty());
}
