//! The full-text search every engine but PostgreSQL, which has types of its own to try,
//! is checked with; the module of each runs it on a table.

use df_core::grid::full_text::TextQuery;
use df_driver_api::{Engine, Session};

/// The rows of a table `(id int, note <text>, raw <bytes>)`, to insert.
pub const ROWS: &str = "(id, note) values (100, 'Garden 10%'), (2, null), (3, 'garden')";

/// Searches the table, which has [`ROWS`].
pub async fn check(engine: Engine, session: &mut dyn Session, schema: &str, table: &str) {
    for (text, match_case, expected) in [
        ("GARDEN", false, vec!["note=Garden 10%", "note=garden"]),
        ("garden", true, vec!["note=garden"]),
        ("0%", true, vec!["note=Garden 10%"]),
        ("10", true, vec!["id=100"]),
        ("_", true, vec![]),
    ] {
        let query = TextQuery {
            text: text.into(),
            match_case,
        };
        let found = query.search(engine, session, schema, table).await;
        let found = found.expect("the server takes the search");
        let mut hits: Vec<_> = found
            .into_iter()
            .flat_map(|found| found.hits)
            .map(|hit| format!("{}={}", hit.column, hit.value))
            .collect();
        hits.sort();
        assert_eq!(hits, expected, "{engine} {text}");
    }
}
