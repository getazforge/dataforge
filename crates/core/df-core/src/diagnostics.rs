//! Problems in a SQL text that can be seen before running it, judged from the metadata
//! the explorer has already loaded. A false mark is worse than a missed one, so a name
//! that cannot be resolved for certain is not reported.

use std::ops::Range;

use df_driver_api::SchemaObjects;
use df_sql::Dialect;
use df_sql::references::table_references_as;

use crate::Explorer;
use crate::completion::named;

/// A table name that its schema does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownTable {
    /// As the catalog has it.
    pub schema: String,
    /// Without its quotes, and folded as the engine does.
    pub name: String,
    /// Byte range of the table's name in the text, without the schema.
    pub span: Range<usize>,
}

/// The byte ranges of the table names that do not exist, as [`unknown_tables_in`]
/// finds them in the schemas the explorer has cached.
pub fn unknown_tables(dialect: Dialect, text: &str, explorer: &Explorer) -> Vec<Range<usize>> {
    let schemas: Vec<_> = explorer
        .listed()
        .map(|(name, objects)| (name, Some(objects)))
        .collect();
    unknown_tables_in(dialect, text, &schemas)
        .into_iter()
        .map(|unknown| unknown.span)
        .collect()
}

/// The table names that do not exist, in the order written. `schemas` has every
/// schema with what it holds, or `None` while that is not loaded, so that a loaded one whose
/// name differs only in case is not judged in its place. Only `schema.table` with a loaded
/// schema is judged: a bare name depends on the search path.
pub fn unknown_tables_in(
    dialect: Dialect,
    text: &str,
    schemas: &[(&str, Option<&SchemaObjects>)],
) -> Vec<UnknownTable> {
    table_references_as(dialect, text)
        .into_iter()
        .filter_map(|reference| {
            let written = reference.schema?.name;
            let (schema, objects) = named(dialect, schemas, |(name, _)| Some(name), &written)?;
            let table = reference.table;
            let missing = !has_relation(dialect, (*objects)?, &table.name);
            missing.then_some(UnknownTable {
                schema: (*schema).to_owned(),
                name: table.name,
                span: table.span,
            })
        })
        .collect()
}

/// Whether the schema has something that can be read under `name`.
fn has_relation(dialect: Dialect, objects: &SchemaObjects, name: &str) -> bool {
    let has = |names: &[String]| named(dialect, names, |listed| Some(listed), name).is_some();
    named(dialect, &objects.tables, |table| Some(&table.name), name).is_some()
        || objects.tables.iter().any(|table| has(&table.partitions))
        || has(&objects.views)
        || has(&objects.materialized_views)
}

#[cfg(test)]
mod tests {
    use df_driver_api::{RoutineEntry, RoutineKind, TableEntry};

    use super::*;

    /// The text of each name marked.
    fn marked<'t>(
        dialect: Dialect,
        text: &'t str,
        schemas: &[(&str, Option<&SchemaObjects>)],
    ) -> Vec<&'t str> {
        unknown_tables_in(dialect, text, schemas)
            .into_iter()
            .map(|unknown| &text[unknown.span])
            .collect()
    }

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
            let schemas = [("catalog", Some(&catalog))];
            assert_eq!(
                marked(Dialect::Postgres, text, &schemas),
                *expected,
                "{text}"
            );
        }

        // The names are the catalog's, whatever was typed; the range is the table's.
        let unknown = unknown_tables_in(
            Dialect::Postgres,
            "select * from CATALOG.Nope",
            &[("catalog", Some(&catalog))],
        );
        assert_eq!(
            unknown,
            [UnknownTable {
                schema: "catalog".into(),
                name: "nope".into(),
                span: 22..26,
            }]
        );
    }

    #[test]
    fn names_are_read_by_the_rules_of_the_engine() {
        let sales = SchemaObjects {
            tables: vec![TableEntry {
                name: "Order Lines".into(),
                ..TableEntry::default()
            }],
            views: vec!["Recent".into()],
            ..SchemaObjects::default()
        };
        // `sales` is another schema, not loaded, on a server that tells case apart.
        let twins = [("Sales", Some(&sales)), ("sales", None)];
        let alone = &twins[..1];
        let (mysql, mssql) = (Dialect::MySql, Dialect::SqlServer);
        let cases: &[(Dialect, &str, &[&str])] = &[
            (mysql, "select 1 from `Sales`.`Order Lines`", &[]),
            (
                mysql,
                "select 1 from SALES.`order LINES` join sales.recent",
                &[],
            ),
            (
                mysql,
                "select 1 # it's\n from `Sales`.`No Such`",
                &["`No Such`"],
            ),
            (mysql, "select 1 from SALES.Nope", &["Nope"]),
            (mssql, "select 1 from [Sales].[Order Lines]", &[]),
            (
                mssql,
                "select 1 from SALES.[order LINES] cross join sales.recent",
                &[],
            ),
            (mssql, "select 1 from [Sales].[No Such]", &["[No Such]"]),
            (mssql, "select 1 from SALES.Nope", &["Nope"]),
            (mssql, "select 1 from other.Sales.nope", &[]),
        ];
        for (dialect, text, expected) in cases {
            assert_eq!(marked(*dialect, text, alone), *expected, "{text}");
        }
        assert!(marked(mysql, "select 1 from sales.nope", &twins).is_empty());
        assert_eq!(marked(mysql, "select 1 from Sales.nope", &twins), ["nope"]);
    }
}
