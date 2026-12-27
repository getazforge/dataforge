//! Where a statement the server cannot parse failed.

use crate::support::session;
use df_driver_api::{Param, Session};

#[tokio::test]
async fn a_syntax_error_has_the_character_it_failed_at() {
    let Some(mut s) = session().await else { return };
    for (sql, expected) in [
        ("select * fron t", Some(10)),
        ("select 'ñ' as a,\r\n  b c d\r\nfrom t", Some(25)),
        ("select 1\nFROM t\nWHERE ORDER", Some(23)),
        ("select * from df_it_no_such_table", None),
    ] {
        let error = s.execute(sql, 10).await.expect_err(sql);
        assert_eq!(error.position, expected, "{sql:?}: {error}");
    }
}

/// The position is in the statement as given, not as rewritten to bind its values.
#[tokio::test]
async fn a_statement_with_values_is_located_in_its_own_text() {
    let Some(mut s) = session().await else { return };
    let values = [Some(Param::Text("a".to_owned()))];
    let sql = "select ?\nfrom where";
    let error = s
        .execute_with_params(sql, &values, 10)
        .await
        .expect_err(sql);
    assert_eq!(error.position, Some(15), "{error}");
}
