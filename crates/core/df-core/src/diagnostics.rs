//! Problems in a SQL text that can be seen before running it, judged from the metadata
//! the explorer has already loaded. A false mark is worse than a missed one, so a name
//! that cannot be resolved for certain is not reported.

use std::ops::Range;

use df_driver_api::SchemaObjects;
use df_sql::references::table_references;

use crate::Explorer;

/// A table name that its schema does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownTable {
    /// Both names as the catalog would store them.
    pub schema: String,
    pub name: String,
    /// Byte range of the table's name in the text, without the schema.
    pub span: Range<usize>,
}

/// The byte ranges of the table names that do not exist, as [`unknown_tables_in`]
/// finds them in the schemas the explorer has cached.
pub fn unknown_tables(text: &str, explorer: &Explorer) -> Vec<Range<usize>> {
    unknown_tables_in(text, |schema| explorer.cached_schema(schema))
        .into_iter()
        .map(|unknown| unknown.span)
        .collect()
}

/// The table names that do not exist, in the order written; `objects_of` gives what a
/// loaded schema holds. Only `schema.table` with a loaded schema is judged: a bare
/// name depends on the search path.
pub fn unknown_tables_in<'a>(
    text: &str,
    objects_of: impl Fn(&str) -> Option<&'a SchemaObjects>,
) -> Vec<UnknownTable> {
    table_references(text)
        .into_iter()
        .filter_map(|reference| {
            let schema = reference.schema?.name;
            let table = reference.table;
            let missing = !has_relation(objects_of(&schema)?, &table.name);
            missing.then_some(UnknownTable {
                schema,
                name: table.name,
                span: table.span,
            })
        })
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
                unknown_tables_in(text, |schema| (schema == "catalog").then_some(&catalog))
                    .into_iter()
                    .map(|unknown| &text[unknown.span])
                    .collect();
            assert_eq!(marked, *expected, "{text}");
        }

        // The names are the catalog's, whatever was typed; the range is the table's.
        let unknown = unknown_tables_in("select * from CATALOG.Nope", |_| Some(&catalog));
        assert_eq!(
            unknown,
            [UnknownTable {
                schema: "catalog".into(),
                name: "nope".into(),
                span: 22..26,
            }]
        );
    }
}
