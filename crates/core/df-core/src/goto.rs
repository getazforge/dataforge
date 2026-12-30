//! "Go to database object": finds objects by part of their name among those the
//! explorers of the open connections have already listed. Searching never reaches a
//! server (EXP-009).

use std::sync::Arc;

use df_driver_api::SchemaObjects;
use serde::{Deserialize, Serialize};

/// Where PostgreSQL and SQL Server look for a name without a schema.
const DEFAULT_SCHEMAS: [&str; 2] = ["public", "dbo"];

/// What a found object is, which is also the folder of the tree that holds it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    Schema,
    Table,
    /// Partitions sit under their parent table in the tree.
    Partition {
        parent: String,
    },
    View,
    MaterializedView,
    Routine,
}

/// The path that selects an object's node in the tree. A schema's `name` is its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectPath {
    /// The label the caller gave the connection that holds the object.
    pub connection: Arc<str>,
    pub schema: String,
    pub kind: ObjectKind,
    pub name: String,
}

/// The listed objects, prepared once so that each keystroke is a single scan.
#[derive(Debug)]
pub struct ObjectIndex {
    /// Shorter names first, then alphabetical: the order of equally good matches.
    /// Those that still tie keep the order of their connections.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    /// The name in lower case, so that searching does not convert it again.
    key: String,
    path: ObjectPath,
}

impl Entry {
    fn new(connection: &Arc<str>, schema: &str, kind: ObjectKind, name: &str) -> Self {
        Self {
            key: name.to_lowercase(),
            path: ObjectPath {
                connection: Arc::clone(connection),
                schema: schema.to_owned(),
                kind,
                name: name.to_owned(),
            },
        }
    }

    fn rank(&self) -> (usize, &str, &str, &str, &ObjectKind) {
        let path = &self.path;
        (
            self.key.chars().count(),
            &self.key,
            &path.name,
            &path.schema,
            &path.kind,
        )
    }
}

impl ObjectIndex {
    /// Indexes the schemas of each connection, usually its [`crate::Explorer::listed`].
    /// A connection is told apart by its label, which must be unique, such as the data
    /// source's name.
    pub fn new<'a, S>(connections: impl IntoIterator<Item = (&'a str, S)>) -> Self
    where
        S: IntoIterator<Item = (&'a str, &'a SchemaObjects)>,
    {
        let mut entries = Vec::new();
        for (connection, schemas) in connections {
            let connection = Arc::from(connection);
            for (schema, objects) in schemas {
                add_schema(&mut entries, &connection, schema, objects);
            }
        }
        // A stable sort, so that ties keep the order the connections came in.
        entries.sort_by(|a, b| a.rank().cmp(&b.rank()));
        // Overloaded routines are listed once per signature but are one name in the tree.
        entries.dedup_by(|a, b| a.path == b.path);
        Self { entries }
    }

    /// At most `limit` objects whose name contains `query`, ignoring case: names that
    /// start with it come first. An empty query finds nothing.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&ObjectPath> {
        if query.is_empty() {
            return Vec::new();
        }
        let query = query.to_lowercase();
        let mut prefixed = Vec::new();
        let mut containing = Vec::new();
        for entry in &self.entries {
            if prefixed.len() == limit {
                break;
            }
            if entry.key.starts_with(&query) {
                prefixed.push(&entry.path);
            } else if containing.len() < limit && entry.key.contains(&query) {
                containing.push(&entry.path);
            }
        }
        let room = limit - prefixed.len();
        prefixed.extend(containing.into_iter().take(room));
        prefixed
    }

    /// The object of `connection` called `name`, in `schema` if one is given. Without one
    /// an engine's default schema wins, and the same case wins over another: the schema's
    /// first, then the name's.
    pub fn named(&self, connection: &str, schema: Option<&str>, name: &str) -> Option<&ObjectPath> {
        let key = name.to_lowercase();
        let schema_key = schema.map(str::to_lowercase);
        self.entries
            .iter()
            .filter(|entry| entry.key == key)
            .map(|entry| &entry.path)
            .filter(|path| *path.connection == *connection)
            .filter(|path| {
                let key = schema_key.as_ref();
                key.is_none_or(|key| path.schema.to_lowercase() == *key)
            })
            .min_by_key(|path| {
                let default = DEFAULT_SCHEMAS.contains(&path.schema.as_str());
                let other_schema = schema.is_some_and(|schema| path.schema != schema);
                (other_schema, path.name != name, !default)
            })
    }
}

fn add_schema(
    entries: &mut Vec<Entry>,
    connection: &Arc<str>,
    schema: &str,
    objects: &SchemaObjects,
) {
    let entry = |kind, name: &str| Entry::new(connection, schema, kind, name);
    entries.push(entry(ObjectKind::Schema, schema));
    for table in &objects.tables {
        entries.push(entry(ObjectKind::Table, &table.name));
        entries.extend(table.partitions.iter().map(|partition| {
            let kind = ObjectKind::Partition {
                parent: table.name.clone(),
            };
            entry(kind, partition)
        }));
    }
    let named = [
        (ObjectKind::View, &objects.views),
        (ObjectKind::MaterializedView, &objects.materialized_views),
    ];
    for (kind, names) in named {
        entries.extend(names.iter().map(|name| entry(kind.clone(), name)));
    }
    let routines = objects.routines.iter();
    entries.extend(routines.map(|routine| entry(ObjectKind::Routine, &routine.name)));
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use df_driver_api::{RoutineEntry, RoutineKind, TableEntry};

    use super::*;

    fn index() -> ObjectIndex {
        let table = |name: &str, partitions: &[&str]| TableEntry {
            name: name.to_owned(),
            partitions: partitions.iter().map(|p| (*p).to_owned()).collect(),
            partitioned: !partitions.is_empty(),
        };
        let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        let catalog = SchemaObjects {
            tables: vec![
                table("subcategories", &[]),
                table("categories", &[]),
                table("Category", &[]),
                table("events", &["events_2026"]),
            ],
            views: names(&["category_tree"]),
            materialized_views: names(&["sales_by_category"]),
            routines: ["integer", "text"]
                .map(|arguments| RoutineEntry {
                    name: "categorize".to_owned(),
                    kind: RoutineKind::Function,
                    arguments: arguments.to_owned(),
                })
                .into(),
        };
        let archive = SchemaObjects {
            tables: vec![table("categories", &[])],
            ..SchemaObjects::default()
        };
        ObjectIndex::new([("shop", [("catalog", &catalog), ("archive", &archive)])])
    }

    fn tables(names: impl IntoIterator<Item = String>) -> SchemaObjects {
        SchemaObjects {
            tables: names
                .into_iter()
                .map(|name| TableEntry {
                    name,
                    ..TableEntry::default()
                })
                .collect(),
            ..SchemaObjects::default()
        }
    }

    fn label(path: &ObjectPath) -> String {
        let ObjectPath {
            schema, kind, name, ..
        } = path;
        match kind {
            ObjectKind::Schema => format!("schema {name}"),
            ObjectKind::Table => format!("table {schema}.{name}"),
            ObjectKind::Partition { parent } => format!("partition {schema}.{parent}.{name}"),
            ObjectKind::View => format!("view {schema}.{name}"),
            ObjectKind::MaterializedView => format!("matview {schema}.{name}"),
            ObjectKind::Routine => format!("routine {schema}.{name}"),
        }
    }

    #[test]
    fn search_ranks_matches() {
        let cases: &[(&str, &str, usize, &[&str])] = &[
            (
                "prefixes before substrings, then length, name and schema",
                "categ",
                20,
                &[
                    "table catalog.Category",
                    "table archive.categories",
                    "table catalog.categories",
                    "routine catalog.categorize",
                    "view catalog.category_tree",
                    "table catalog.subcategories",
                    "matview catalog.sales_by_category",
                ],
            ),
            (
                "case is ignored in the query and in the name",
                "CATEGORY",
                2,
                &["table catalog.Category", "view catalog.category_tree"],
            ),
            (
                "the limit keeps the best matches",
                "categ",
                2,
                &["table catalog.Category", "table archive.categories"],
            ),
            (
                "a partition carries its parent",
                "_2026",
                20,
                &["partition catalog.events.events_2026"],
            ),
            ("a schema is an object", "arch", 20, &["schema archive"]),
            ("no match", "invoice", 20, &[]),
            ("empty query", "", 20, &[]),
            ("no room", "categ", 0, &[]),
        ];
        let index = index();
        for (case, query, limit, expected) in cases {
            let found: Vec<String> = index.search(query, *limit).into_iter().map(label).collect();
            assert_eq!(found, *expected, "{case}");
        }
    }

    #[test]
    fn search_spans_connections() {
        let named = |names: &[&str]| tables(names.iter().map(|n| (*n).to_owned()));
        let prod = named(&["orders", "purchase_orders"]);
        let dev = named(&["orders", "orders_archive", "users"]);
        let empty = SchemaObjects::default();
        // Not in alphabetical order, so that ties show the order given here.
        let index = ObjectIndex::new([
            ("prod", [("sales", &prod)]),
            ("dev", [("sales", &dev)]),
            ("new", [("sales", &empty)]),
        ]);

        let cases: &[(&str, &str, usize, &[&str])] = &[
            (
                "the same table in two connections, in the order given",
                "orders",
                2,
                &["prod: table sales.orders", "dev: table sales.orders"],
            ),
            (
                "a prefix match beats a shorter list's substring match",
                "ord",
                20,
                &[
                    "prod: table sales.orders",
                    "dev: table sales.orders",
                    "dev: table sales.orders_archive",
                    "prod: table sales.purchase_orders",
                ],
            ),
            (
                "the limit cuts across connections",
                "ord",
                3,
                &[
                    "prod: table sales.orders",
                    "dev: table sales.orders",
                    "dev: table sales.orders_archive",
                ],
            ),
            (
                "a schema of the same name stays one per connection",
                "sales",
                20,
                &[
                    "prod: schema sales",
                    "dev: schema sales",
                    "new: schema sales",
                ],
            ),
            ("empty query", "", 20, &[]),
        ];
        for (case, query, limit, expected) in cases {
            let found: Vec<String> = index
                .search(query, *limit)
                .into_iter()
                .map(|path| format!("{}: {}", path.connection, label(path)))
                .collect();
            assert_eq!(found, *expected, "{case}");
        }
    }

    /// The bound of EXP-009, over five connections of 20 000 objects each.
    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "the bound is for the release build, which conformance case EXP-009 runs"
    )]
    fn search_of_100k_objects_in_five_connections_is_fast() {
        // One of each connection's objects is the schema itself.
        let objects = tables((1..20_000).map(|i| format!("synthetic_table_{i:05}")));
        let labels = ["c1", "c2", "c3", "c4", "c5"];
        let index = ObjectIndex::new(labels.map(|label| (label, [("synthetic", &objects)])));
        assert_eq!(index.entries.len(), 100_000);

        // One query the index can stop early, and two that scan all of it.
        for query in ["syn", "19999", "no_such_name"] {
            let started = Instant::now();
            std::hint::black_box(index.search(query, 50));
            let taken = started.elapsed();
            assert!(taken < Duration::from_millis(30), "{query}: {taken:?}");
        }
    }
}
