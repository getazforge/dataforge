//! What the explorer tree shows: the data source with its schemas, then a schema's
//! tables, views and routines when it is expanded, as the core's `Explorer` lists them.

mod node;

use std::collections::{HashMap, HashSet};

use df_core::ObjectKind;
use df_driver_api::{RoutineEntry, SchemaObjects};
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

pub use node::{Connection, Kind, Node};

/// Separates the parts of a node id; it cannot appear in a name typed by a user.
const SEP: char = '\u{1f}';

/// The id of the data source's node.
const SOURCE: &str = "source";

#[derive(Debug, Default)]
pub struct TreeModel {
    /// The data source's name; without one the schemas are the roots.
    source: Option<SharedString>,
    /// Why there is nothing to list, when there is no data source.
    unavailable: Option<SharedString>,
    /// `None` until the server answers.
    schemas: Option<Result<Vec<Schema>, String>>,
    expanded: HashSet<SharedString>,
    /// The nodes that stand for a database object; groups and placeholders are not here.
    nodes: HashMap<SharedString, Node>,
    /// In lower case. Only what has it in its name, and what holds that, is shown.
    filter: String,
}

#[derive(Debug)]
struct Schema {
    name: String,
    /// `None` until the schema is first expanded and listed.
    objects: Option<Result<SchemaObjects, String>>,
}

impl TreeModel {
    /// The tree of the data source `name`, open.
    pub fn of(name: &str) -> Self {
        Self {
            source: Some(name.to_owned().into()),
            expanded: HashSet::from([SOURCE.into()]),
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

    /// Replaces the schema list; a schema that is still there keeps its objects.
    pub fn set_schemas(&mut self, schemas: Result<Vec<String>, String>) {
        let mut listed = match self.schemas.take() {
            Some(Ok(schemas)) => schemas,
            _ => Vec::new(),
        };
        self.schemas = Some(schemas.map(|names| {
            names
                .into_iter()
                .map(|name| {
                    let objects = listed
                        .iter_mut()
                        .find(|schema| schema.name == name)
                        .and_then(|schema| schema.objects.take());
                    Schema { name, objects }
                })
                .collect()
        }));
    }

    pub fn set_objects(&mut self, schema: &str, objects: Result<SchemaObjects, String>) {
        if let Some(Ok(schemas)) = &mut self.schemas
            && let Some(node) = schemas.iter_mut().find(|s| s.name == schema)
        {
            node.objects = Some(objects);
        }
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
        self.expanded.retain(|id| id == SOURCE);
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

    fn is_listed(&self, schema: &str) -> bool {
        matches!(&self.schemas, Some(Ok(schemas))
            if schemas.iter().any(|s| s.name == schema && s.objects.is_some()))
    }

    /// Records an expanded node; returns the schema to list if it is one not listed yet.
    pub fn expand(&mut self, id: &SharedString) -> Option<String> {
        self.expanded.insert(id.clone());
        let schema = id.strip_prefix(&format!("s{SEP}"))?;
        (!self.is_listed(schema)).then(|| schema.to_owned())
    }

    pub fn collapse(&mut self, id: &SharedString) {
        self.expanded.remove(id);
    }

    fn schema_id(schema: &str) -> SharedString {
        format!("s{SEP}{schema}").into()
    }

    pub fn node(&self, id: &SharedString) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// What the node `id` of the tree stands for.
    pub fn kind(&self, id: &SharedString) -> Kind {
        if let Some(node) = self.nodes.get(id) {
            return Kind::Object(node.kind.clone());
        }
        if id == SOURCE {
            Kind::Source
        } else if id.starts_with(&format!("g{SEP}")) {
            Kind::Folder
        } else if id == "error" || id.starts_with(&format!("e{SEP}")) {
            Kind::Failed
        } else {
            Kind::Waiting
        }
    }

    pub fn items(&mut self) -> Vec<TreeItem> {
        let items = self.schema_items();
        match &self.source {
            Some(name) => {
                let source = TreeItem::new(SOURCE, name.clone()).children(items);
                vec![source.expanded(self.expanded.contains(SOURCE))]
            }
            None => items,
        }
    }

    fn schema_items(&mut self) -> Vec<TreeItem> {
        self.nodes.clear();
        if let Some(why) = &self.unavailable {
            return vec![TreeItem::new("unavailable", why.clone())];
        }
        let schemas = match &self.schemas {
            None => return vec![TreeItem::new("loading", "connecting…")],
            Some(Err(err)) => return vec![TreeItem::new("error", format!("error: {err}"))],
            Some(Ok(schemas)) => schemas,
        };
        let mut nodes = HashMap::new();
        let items = schemas
            .iter()
            .filter_map(|schema| {
                // A schema found by its own name shows all it holds.
                let named = has(&schema.name, &self.filter);
                let filter = if named { "" } else { &self.filter };
                let children = schema_children(schema, filter, &mut nodes);
                if !named && children.is_empty() {
                    return None;
                }
                let id = Self::schema_id(&schema.name);
                let node = Node {
                    kind: ObjectKind::Schema,
                    schema: schema.name.clone(),
                    name: schema.name.clone(),
                    routine: None,
                };
                nodes.insert(id.clone(), node);
                Some(self.restore(TreeItem::new(id, schema.name.clone()).children(children)))
            })
            .collect();
        self.nodes = nodes;
        items
    }

    /// Re-expands the nodes the user had open before the tree was rebuilt, and under a
    /// filter those that hold what it found.
    fn restore(&self, mut item: TreeItem) -> TreeItem {
        item.children = std::mem::take(&mut item.children)
            .into_iter()
            .map(|child| self.restore(child))
            .collect();
        let found = !self.filter.is_empty()
            && item
                .children
                .iter()
                .any(|child| matches!(child.id.chars().next(), Some('g' | 't' | 'r')));
        let expanded = found || self.expanded.contains(&item.id);
        item.expanded(expanded)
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

/// Whether `name` has `filter`, which is in lower case, in it.
fn has(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(filter)
}

/// The groups of the schema's objects that `filter` lets through; without a filter, or
/// else what there is to say in their place.
fn schema_children(
    schema: &Schema,
    filter: &str,
    nodes: &mut HashMap<SharedString, Node>,
) -> Vec<TreeItem> {
    let name = &schema.name;
    let objects = match &schema.objects {
        None | Some(Err(_)) if !filter.is_empty() => return Vec::new(),
        None => return vec![TreeItem::new(format!("p{SEP}{name}"), "loading…")],
        Some(Err(err)) => {
            return vec![TreeItem::new(
                format!("e{SEP}{name}"),
                format!("error: {err}"),
            )];
        }
        Some(Ok(objects)) => objects,
    };
    let mut item = |id: String, kind: ObjectKind, object: &str, routine: Option<&RoutineEntry>| {
        let id = SharedString::from(id);
        let node = Node {
            kind,
            schema: name.clone(),
            name: object.to_owned(),
            routine: routine.cloned(),
        };
        nodes.insert(id.clone(), node);
        TreeItem::new(id, object.to_owned())
    };
    // Relations share a schema's namespace, so their names alone tell them apart.
    let relation = |object: &str| format!("t{SEP}{name}{SEP}{object}");
    let mut tables = Vec::new();
    for table in &objects.tables {
        let partitions: Vec<TreeItem> = table
            .partitions
            .iter()
            .filter(|partition| has(partition, filter) || has(&table.name, filter))
            .map(|partition| {
                let parent = table.name.clone();
                item(
                    relation(partition),
                    ObjectKind::Partition { parent },
                    partition,
                    None,
                )
            })
            .collect();
        if partitions.is_empty() && !has(&table.name, filter) {
            continue;
        }
        let table = item(relation(&table.name), ObjectKind::Table, &table.name, None);
        tables.push(table.children(partitions));
    }
    let views: Vec<TreeItem> = objects
        .views
        .iter()
        .filter(|view| has(view, filter))
        .map(|view| item(relation(view), ObjectKind::View, view, None))
        .collect();
    let matviews: Vec<TreeItem> = objects
        .materialized_views
        .iter()
        .filter(|view| has(view, filter))
        .map(|view| item(relation(view), ObjectKind::MaterializedView, view, None))
        .collect();
    // Overloads share a name, so a routine's id is its position.
    let routines: Vec<TreeItem> = objects
        .routines
        .iter()
        .enumerate()
        .filter(|(_, routine)| has(&routine.name, filter))
        .map(|(ix, routine)| {
            item(
                format!("r{SEP}{name}{SEP}{ix}"),
                ObjectKind::Routine,
                &routine.name,
                Some(routine),
            )
        })
        .collect();
    let groups = [
        ("tables", tables),
        ("views", views),
        ("materialized views", matviews),
        ("routines", routines),
    ];
    let children: Vec<TreeItem> = groups
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(label, items)| {
            TreeItem::new(format!("g{SEP}{name}{SEP}{label}"), label).children(items)
        })
        .collect();
    if children.is_empty() && filter.is_empty() {
        vec![TreeItem::new(format!("p{SEP}{name}"), "(empty)")]
    } else {
        children
    }
}

#[cfg(test)]
mod tests;
