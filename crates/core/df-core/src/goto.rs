//! "Go to database object": finds objects by part of their name among those the
//! explorer has already listed. Searching never reaches the server (EXP-009).

use df_driver_api::SchemaObjects;

/// What a found object is, which is also the folder of the tree that holds it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    pub schema: String,
    pub kind: ObjectKind,
    pub name: String,
}

/// The listed objects, prepared once so that each keystroke is a single scan.
#[derive(Debug)]
pub struct ObjectIndex {
    /// Shorter names first, then alphabetical: the order of equally good matches.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    /// The name in lower case, so that searching does not convert it again.
    key: String,
    path: ObjectPath,
}

impl Entry {
    fn new(schema: &str, kind: ObjectKind, name: &str) -> Self {
        Self {
            key: name.to_lowercase(),
            path: ObjectPath {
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
    /// Indexes each schema and its objects, usually [`crate::Explorer::listed`].
    pub fn new<'a>(schemas: impl IntoIterator<Item = (&'a str, &'a SchemaObjects)>) -> Self {
        let mut entries = Vec::new();
        for (schema, objects) in schemas {
            add_schema(&mut entries, schema, objects);
        }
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
}

fn add_schema(entries: &mut Vec<Entry>, schema: &str, objects: &SchemaObjects) {
    entries.push(Entry::new(schema, ObjectKind::Schema, schema));
    for table in &objects.tables {
        entries.push(Entry::new(schema, ObjectKind::Table, &table.name));
        entries.extend(table.partitions.iter().map(|partition| {
            let kind = ObjectKind::Partition {
                parent: table.name.clone(),
            };
            Entry::new(schema, kind, partition)
        }));
    }
    let named = [
        (ObjectKind::View, &objects.views),
        (ObjectKind::MaterializedView, &objects.materialized_views),
        (ObjectKind::Routine, &objects.routines),
    ];
    for (kind, names) in named {
        entries.extend(
            names
                .iter()
                .map(|name| Entry::new(schema, kind.clone(), name)),
        );
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::TableEntry;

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
            routines: names(&["categorize", "categorize"]),
        };
        let archive = SchemaObjects {
            tables: vec![table("categories", &[])],
            ..SchemaObjects::default()
        };
        ObjectIndex::new([("catalog", &catalog), ("archive", &archive)])
    }

    fn label(path: &ObjectPath) -> String {
        let ObjectPath { schema, kind, name } = path;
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
}
