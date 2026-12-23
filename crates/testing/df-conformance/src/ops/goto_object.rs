//! `goto_object`: list every schema in the explorer, then find an object by part of
//! its name.

use std::time::Instant;

use df_core::{CoreError, Explorer, ObjectIndex, ObjectKind, ObjectPath};
use df_driver_api::{SchemaObjects, TableEntry};

use super::{Check, OpOutcome, OpResult, Params, open_session, report_checks};
use crate::case::Case;
use crate::env::Env;

/// How many results count as "among the first".
const FIRST_RESULTS: usize = 5;
/// Results the finder shows at once.
const SHOWN_RESULTS: usize = 50;
/// The data source the explorer is connected to.
const DATA_SOURCE: &str = "pg-a";
/// The index size of the latency limit.
const TIMED_OBJECTS: usize = 100_000;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["query"])?;
    let query = params.str("query")?;
    let mut explorer = Explorer::new(open_session(env, None).await?);
    for schema in explorer.schemas().await? {
        explorer.schema(&schema).await?;
    }
    let mut sent = explorer.take_sent();

    let index = ObjectIndex::new([(DATA_SOURCE, explorer.listed())]);
    let found = index.search(query, SHOWN_RESULTS);
    let first = &found[..found.len().min(FIRST_RESULTS)];
    let searched = explorer.take_sent();

    let categories = ObjectPath {
        connection: DATA_SOURCE.into(),
        schema: "catalog".to_owned(),
        kind: ObjectKind::Table,
        name: "categories".to_owned(),
    };
    // Enter selects the node its path names: it must be one the tree already holds.
    let in_tree = in_tree(&mut explorer, &categories).await?;
    let resent = explorer.take_sent();
    let report = report_checks(case, |line| {
        (line == "catalog.categories is among the first results and Enter selects it in the tree")
            .then(|| {
                Check::new(
                    first.contains(&&categories)
                        && in_tree
                        && searched.is_empty()
                        && resent.is_empty(),
                    format!(
                        "first results: {first:?}; node in the tree: {in_tree}; statements \
                         sent by the search: {searched:?}, to select: {resent:?}"
                    ),
                )
            })
    });
    sent.extend(searched);
    sent.extend(resent);
    Ok(OpOutcome {
        sent,
        report,
        measured: [("search_ms_max_for_100k_objects".to_owned(), search_ms())].into(),
        ..OpOutcome::default()
    })
}

async fn in_tree(explorer: &mut Explorer, table: &ObjectPath) -> Result<bool, CoreError> {
    let objects = explorer.schema(&table.schema).await?;
    Ok(objects.tables.iter().any(|t| t.name == table.name))
}

/// Milliseconds of the slowest search over 100 000 synthetic names: one the index can
/// stop early, and two that scan all of it. Building the index is not timed.
fn search_ms() -> f64 {
    let objects = SchemaObjects {
        // One of the objects is the schema itself.
        tables: (1..TIMED_OBJECTS)
            .map(|i| TableEntry {
                name: format!("synthetic_table_{i:06}"),
                ..TableEntry::default()
            })
            .collect(),
        ..SchemaObjects::default()
    };
    let index = ObjectIndex::new([("synthetic", [("synthetic", &objects)])]);
    ["syn", "099999", "no_such_name"]
        .into_iter()
        .map(|query| {
            let started = Instant::now();
            std::hint::black_box(index.search(query, SHOWN_RESULTS));
            started.elapsed().as_secs_f64() * 1000.0
        })
        .fold(0.0, f64::max)
}
