//! What the explorer tree shows: the data source and its database with the schemas, then
//! a schema's tables, views and routines when it is expanded, and a table's columns, keys
//! and indexes when that is, as the core's `Explorer` lists them.

mod build;
mod details;
mod node;
mod shown;

use std::collections::{BTreeSet, HashMap, HashSet};

use df_driver_api::{SchemaObjects, TableDetails};
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

pub use details::{Part, PartKind};
pub use node::{Connection, Kind, Node};

/// Separates the parts of a node id; it cannot appear in a name typed by a user.
const SEP: char = '\u{1f}';

/// The id of the data source's node.
const SOURCE: &str = "source";

/// The id of the database's node.
const DATABASE: &str = "database";

#[derive(Debug, Default)]
pub struct TreeModel {
    /// The data source's name; without one the schemas are the roots.
    source: Option<SharedString>,
    /// The database that holds the schemas, when the engine has that level.
    database: Option<SharedString>,
    /// What the engine calls its tables, when it is not that.
    tables_name: Option<&'static str>,
    /// Why there is nothing to list, when there is no data source.
    unavailable: Option<SharedString>,
    /// `None` until the server answers.
    schemas: Option<Result<Vec<Schema>, String>>,
    /// The schemas left out of the tree, listed or not.
    hidden: BTreeSet<String>,
    expanded: HashSet<SharedString>,
    /// The nodes that stand for a database object; groups and placeholders are not here.
    nodes: HashMap<SharedString, Node>,
    /// The nodes that stand for a column, key or index.
    parts: HashMap<SharedString, Part>,
    /// In lower case. Only what has it in its name, and what holds that, is shown.
    filter: String,
}

#[derive(Debug)]
struct Schema {
    name: String,
    /// `None` until the schema is first expanded and listed.
    objects: Option<Result<SchemaObjects, String>>,
    /// Whether the server was asked for its objects.
    asked: bool,
    /// The tables and views that were expanded, by name.
    relations: HashMap<String, Relation>,
}

#[derive(Debug, Default)]
struct Relation {
    /// `None` until the server answers.
    details: Option<Result<TableDetails, String>>,
    /// Whether the server was asked for them since the schema was last listed.
    asked: bool,
}

/// What an expanded node needs from the server.
#[derive(Debug, PartialEq, Eq)]
pub enum Unlisted {
    Schema(String),
    Table { schema: String, table: String },
}

impl TreeModel {
    /// The tree of the data source `name`, open.
    pub fn of(name: &str, database: Option<&str>) -> Self {
        Self {
            source: Some(name.to_owned().into()),
            database: database.map(|name| name.to_owned().into()),
            expanded: HashSet::from([SOURCE.into(), DATABASE.into()]),
            ..Self::default()
        }
    }

    /// A tree that only says why it lists nothing.
    pub fn unavailable(why: &str) -> Self {
        Self {
            unavailable: Some(why.to_owned().into()),
            ..Self::default()
        }
    }

    /// Names the group of a schema's tables as the engine calls them.
    pub fn call_tables(&mut self, name: &'static str) {
        self.tables_name = Some(name);
    }

    /// Replaces the schema list; a schema that is still there keeps what it holds.
    pub fn set_schemas(&mut self, schemas: Result<Vec<String>, String>) {
        let mut listed = match self.schemas.take() {
            Some(Ok(schemas)) => schemas,
            _ => Vec::new(),
        };
        self.schemas = Some(schemas.map(|names| {
            names
                .into_iter()
                .map(
                    |name| match listed.iter().position(|schema| schema.name == name) {
                        Some(ix) => listed.swap_remove(ix),
                        None => Schema {
                            name,
                            objects: None,
                            asked: false,
                            relations: HashMap::new(),
                        },
                    },
                )
                .collect()
        }));
    }

    /// Replaces the schema's objects. What the open tables hold may have changed too, so
    /// it is asked for again, and shown as it was until then.
    pub fn set_objects(&mut self, schema: &str, objects: Result<SchemaObjects, String>) {
        let expanded = &self.expanded;
        if let Some(Ok(schemas)) = &mut self.schemas
            && let Some(node) = schemas.iter_mut().find(|s| s.name == schema)
        {
            node.objects = Some(objects);
            node.asked = true;
            node.relations
                .retain(|name, _| expanded.contains(&relation_id(schema, name)));
            for relation in node.relations.values_mut() {
                relation.asked = false;
            }
        }
    }

    pub fn set_details(
        &mut self,
        schema: &str,
        table: &str,
        details: Result<TableDetails, String>,
    ) {
        // One that is gone was dropped from the tree while it was being read.
        if let Some(Ok(schemas)) = &mut self.schemas
            && let Some(node) = schemas.iter_mut().find(|s| s.name == schema)
            && let Some(relation) = node.relations.get_mut(table)
        {
            relation.details = Some(details);
        }
    }

    /// What the open nodes need and the server was not asked for yet. The caller asks for
    /// it: it is not returned again.
    pub fn take_unlisted(&mut self) -> Vec<Unlisted> {
        let mut unlisted = Vec::new();
        for schema in self.schemas.iter_mut().flatten().flatten() {
            let name = &schema.name;
            if self.hidden.contains(name) {
                continue;
            }
            if !schema.asked && self.expanded.contains(&schema_id(name)) {
                schema.asked = true;
                unlisted.push(Unlisted::Schema(name.clone()));
            }
            let Some(Ok(objects)) = &schema.objects else {
                continue;
            };
            let open = |table: &&String| self.expanded.contains(&relation_id(name, table));
            for table in relations(objects).filter(open) {
                let relation = schema.relations.entry(table.clone()).or_default();
                if !std::mem::replace(&mut relation.asked, true) {
                    unlisted.push(Unlisted::Table {
                        schema: name.clone(),
                        table: table.clone(),
                    });
                }
            }
        }
        unlisted
    }

    pub fn connection(&self) -> Connection {
        match &self.schemas {
            _ if self.unavailable.is_some() => Connection::None,
            None => Connection::Opening,
            Some(Ok(_)) => Connection::Open,
            Some(Err(_)) => Connection::Failed,
        }
    }

    /// Shows what has `text` in its name, in any case; everything when it is blank.
    pub fn set_filter(&mut self, text: &str) {
        self.filter = text.trim().to_lowercase();
    }

    /// Leaves only the schemas in sight.
    pub fn collapse_all(&mut self) {
        self.expanded.retain(|id| id == SOURCE || id == DATABASE);
    }

    /// The schemas whose objects are listed.
    pub fn listed(&self) -> impl Iterator<Item = (&str, &SchemaObjects)> {
        let schemas = self.schemas.iter().flatten().flatten();
        schemas.filter_map(|schema| {
            let objects = schema.objects.as_ref()?.as_ref().ok()?;
            Some((schema.name.as_str(), objects))
        })
    }

    /// Records the ancestors of the object's node as expanded and returns its id; the
    /// first one for overloads, which share a name.
    pub fn reveal(&mut self, node: &Node) -> Option<SharedString> {
        let items = self.items();
        // By name, as `node` may lack the signature the tree's routines have.
        let named = |found: &Node| {
            (&found.kind, &found.schema, &found.name) == (&node.kind, &node.schema, &node.name)
        };
        let mut path = path_to(&items, &|id| self.nodes.get(id).is_some_and(named))?;
        let id = path.pop()?;
        self.expanded.extend(path);
        Some(id)
    }

    pub fn expand(&mut self, id: &SharedString) {
        self.expanded.insert(id.clone());
    }

    pub fn collapse(&mut self, id: &SharedString) {
        self.expanded.remove(id);
    }

    pub fn node(&self, id: &SharedString) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// What the node `id` of the tree stands for.
    pub fn kind(&self, id: &SharedString) -> Kind {
        if let Some(node) = self.nodes.get(id) {
            return Kind::Object(node.kind.clone());
        }
        if let Some(part) = self.parts.get(id) {
            return Kind::Part(part.clone());
        }
        match id.split(SEP).next() {
            Some(SOURCE) => Kind::Source,
            Some(DATABASE) => Kind::Database,
            Some("g" | "d") => Kind::Folder,
            Some("error" | "e") => Kind::Failed,
            _ => Kind::Waiting,
        }
    }
}

/// The ids from a root down to the first item that `wanted` accepts.
fn path_to(
    items: &[TreeItem],
    wanted: &impl Fn(&SharedString) -> bool,
) -> Option<Vec<SharedString>> {
    items.iter().find_map(|item| {
        if wanted(&item.id) {
            return Some(vec![item.id.clone()]);
        }
        let mut path = path_to(&item.children, wanted)?;
        path.insert(0, item.id.clone());
        Some(path)
    })
}

fn schema_id(schema: &str) -> SharedString {
    format!("s{SEP}{schema}").into()
}

/// Relations share a schema's namespace, so their names alone tell them apart.
fn relation_id(schema: &str, name: &str) -> SharedString {
    format!("t{SEP}{schema}{SEP}{name}").into()
}

/// The tables, partitions and views of a schema.
fn relations(objects: &SchemaObjects) -> impl Iterator<Item = &String> {
    let tables = objects.tables.iter();
    tables
        .flat_map(|table| std::iter::once(&table.name).chain(&table.partitions))
        .chain(&objects.views)
        .chain(&objects.materialized_views)
}

#[cfg(test)]
mod tests;
