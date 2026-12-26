//! Problems in a SQL text that can be seen before running it, judged from the metadata
//! the explorer has already loaded. A false mark is worse than a missed one, so a name
//! that cannot be resolved for certain is not reported.

use std::ops::Range;

use df_driver_api::SchemaObjects;
use df_sql::references::table_references;

use crate::Explorer;

/// The byte ranges of the table names that do not exist. Only `schema.table` with a
/// loaded schema is judged: a bare name depends on the search path.
pub fn unknown_tables(text: &str, explorer: &Explorer) -> Vec<Range<usize>> {
    unknown_in(text, |schema| explorer.cached_schema(schema))
}

fn unknown_in<'a>(
    text: &str,
    objects_of: impl Fn(&str) -> Option<&'a SchemaObjects>,
) -> Vec<Range<usize>> {
    table_references(text)
        .into_iter()
        .filter(|reference| {
            reference
                .schema
                .as_ref()
                .and_then(|schema| objects_of(&schema.name))
                .is_some_and(|objects| !has_relation(objects, &reference.table.name))
        })
        .map(|reference| reference.table.span)
        .collect()
}

/// Whether the schema has something that can be read under `name`.
fn has_relation(objects: &SchemaObjects, name: &str) -> bool {
    objects
        .tables
        .iter()
        .any(|table| table.name == name || table.partitions.iter().any(|p| p == name))
        || objects
            .views
            .iter()
            .chain(&objects.materialized_views)
            .any(|view| view == name)
}

#[cfg(test)]
mod tests {
    use df_driver_api::{RoutineEntry, RoutineKind, TableEntry};

    use super::*;

    #[test]
    fn marks_only_names_known_to_be_missing() {
        let catalog = SchemaObjects {
            tables: vec![TableEntry {
                name: "events".into(),
                partitions: vec!["events_2026".into()],
                partitioned: true,
            }],
            views: vec!["recent".into()],
            materialized_views: vec!["totals".into()],
            routines: vec![RoutineEntry {
                name: "audit".into(),
                kind: RoutineKind::Function,
                arguments: String::new(),
            }],
        };
        let cases: &[(&str, &[&str])] = &[
            ("select * from catalog.nope", &["nope"]),
            ("select * from catalog.\"Events\"", &["\"Events\""]),
            ("select * from catalog.audit", &["audit"]),
            (
                "select * from catalog.a join catalog.events on true; delete from catalog.b",
                &["a", "b"],
            ),
            ("select * from CATALOG.Events", &[]),
            ("select * from catalog.events_2026", &[]),
            (
                "select * from catalog.recent join catalog.totals on true",
                &[],
            ),
            ("select * from nope", &[]),
            ("select * from elsewhere.nope", &[]),
        ];
        for (text, expected) in cases {
            let marked: Vec<&str> =
                unknown_in(text, |schema| (schema == "catalog").then_some(&catalog))
                    .into_iter()
                    .map(|range| &text[range])
                    .collect();
            assert_eq!(marked, *expected, "{text}");
        }
    }
}
