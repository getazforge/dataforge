//! Dates and timestamps at the edges of what PostgreSQL holds.

use super::driver::{rows, run, session};

/// Years `jiff` cannot hold (past 9999) and years before 1 AD, each selected beside the
/// text the server itself prints for it.
#[tokio::test]
async fn far_and_bc_dates_read_as_the_server_prints_them() {
    let Some(mut s) = session().await else { return };
    // The grid shows timestamptz in UTC.
    run(&mut s, "set time zone 'UTC'").await;
    let mut wrong = Vec::new();
    for literal in [
        "date '9999-12-31'",
        "date '10000-01-01'",
        "date '5874897-12-31'",
        "date '0001-01-01'",
        "date '0001-12-31 BC'",
        "date '0001-02-29 BC'",
        "date '0044-03-15 BC'",
        "date '4713-01-01 BC'",
        "date '4714-11-24 BC'",
        "timestamp '10000-01-01 12:00'",
        "timestamp '294276-12-31 23:59:59.999999'",
        "timestamp '0044-03-15 12:00 BC'",
        "timestamp '4714-11-24 00:00 BC'",
        "timestamp '1999-12-31 23:59:59.5'",
        "timestamptz '10000-01-01 12:00+00'",
        "timestamptz '294276-12-31 23:59:59.999999+00'",
        "timestamptz '0044-03-15 12:00 BC'",
        "timestamptz '0001-12-31 23:59:59.000001+00 BC'",
    ] {
        let sql = format!("select {literal}, ({literal})::text");
        let row = rows(run(&mut s, &sql).await).remove(0);
        if row[0] != row[1] {
            wrong.push((literal, row));
        }
    }
    assert!(
        wrong.is_empty(),
        "shown vs printed by the server: {wrong:#?}"
    );
}
