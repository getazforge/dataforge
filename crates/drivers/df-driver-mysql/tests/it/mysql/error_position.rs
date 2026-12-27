//! Where a statement the server cannot parse failed.

use crate::support::session;
use df_driver_api::Session;

#[tokio::test]
async fn a_syntax_error_has_the_character_it_failed_at() {
    let Some(mut s) = session().await else { return };
    for (sql, expected) in [
        ("select * fron t", Some(10)),
        ("select 'ñ' as a,\r\n  b c d\r\nfrom t", Some(25)),
        ("\n\nselect * fron t;", Some(12)),
        ("select * from", Some(14)),
        ("select * from df_it_no_such_table", None),
    ] {
        let error = s.execute(sql, 10).await.expect_err(sql);
        assert_eq!(error.position, expected, "{sql:?}: {error}");
    }
}

/// The server quotes only the start of a long rest, and can cut a character in two.
#[tokio::test]
async fn a_long_statement_is_located_from_a_cut_quote() {
    let Some(mut s) = session().await else { return };
    let sql = format!("select 1 a b '{}'", "é".repeat(100));
    let error = s.execute(&sql, 10).await.expect_err("does not parse");
    assert_eq!(error.position, Some(12), "{error}");
}
