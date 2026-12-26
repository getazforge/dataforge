//! What the explorer tree shows: schema names first, then a schema's tables, views
//! and routines when it is expanded, as the core's `Explorer` lists them.

use std::collections::{HashMap, HashSet};

use df_core::{ObjectKind, ObjectPath};
use df_driver_api::SchemaObjects;
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

/// Separates the parts of a node id; it cannot appear in a name typed by a user.
const SEP: char = '\u{1f}';

#[derive(Debug, Default)]
pub struct TreeModel {
    /// Why there is nothing to list, when there is no data source.
    unavailable: Option<SharedString>,
    /// `None` until the server answers.
    schemas: Option<Result<Vec<Schema>, String>>,
    expanded: HashSet<SharedString>,
    /// The nodes that stand for a database object; groups and placeholders are not here.
    nodes: HashMap<SharedString, Node>,
}

/// The database object behind a tree node. A schema's `schema` is its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: ObjectKind,
    pub schema: String,
    pub name: String,
}

impl Node {
    /// Whether the object holds rows to show in the grid.
    pub fn opens(&self) -> bool {
        matches!(
            self.kind,
            ObjectKind::Table
                | ObjectKind::Partition { .. }
                | ObjectKind::View
                | ObjectKind::MaterializedView
        )
    }
}

impl From<&ObjectPath> for Node {
    fn from(path: &ObjectPath) -> Self {
        Self {
            kind: path.kind.clone(),
            schema: path.schema.clone(),
            name: path.name.clone(),
        }
    }
}

#[derive(Debug)]
struct Schema {
    name: String,
    /// `None` until the schema is first expanded and listed.
    objects: Option<Result<SchemaObjects, String>>,
}

impl TreeModel {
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
        let mut path = path_to(&items, &|id| self.nodes.get(id) == Some(node))?;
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

    pub fn items(&mut self) -> Vec<TreeItem> {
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
            .map(|schema| {
                let id = Self::schema_id(&schema.name);
                let node = Node {
                    kind: ObjectKind::Schema,
                    schema: schema.name.clone(),
                    name: schema.name.clone(),
                };
                nodes.insert(id.clone(), node);
                let children = schema_children(schema, &mut nodes);
                self.restore(TreeItem::new(id, schema.name.clone()).children(children))
            })
            .collect();
        self.nodes = nodes;
        items
    }

    /// Re-expands the nodes the user had open before the tree was rebuilt.
    fn restore(&self, mut item: TreeItem) -> TreeItem {
        item.children = std::mem::take(&mut item.children)
            .into_iter()
            .map(|child| self.restore(child))
            .collect();
        let expanded = self.expanded.contains(&item.id);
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

fn schema_children(schema: &Schema, nodes: &mut HashMap<SharedString, Node>) -> Vec<TreeItem> {
    let name = &schema.name;
    let objects = match &schema.objects {
        None => return vec![TreeItem::new(format!("p{SEP}{name}"), "loading…")],
        Some(Err(err)) => {
            return vec![TreeItem::new(
                format!("p{SEP}{name}"),
                format!("error: {err}"),
            )];
        }
        Some(Ok(objects)) => objects,
    };
    let mut item = |id: String, kind: ObjectKind, object: &str| {
        let id = SharedString::from(id);
        let node = Node {
            kind,
            schema: name.clone(),
            name: object.to_owned(),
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
            .map(|partition| {
                let parent = table.name.clone();
                item(
                    relation(partition),
                    ObjectKind::Partition { parent },
                    partition,
                )
            })
            .collect();
        let table = item(relation(&table.name), ObjectKind::Table, &table.name);
        tables.push(table.children(partitions));
    }
    let views: Vec<TreeItem> = objects
        .views
        .iter()
        .map(|view| item(relation(view), ObjectKind::View, view))
        .collect();
    let matviews: Vec<TreeItem> = objects
        .materialized_views
        .iter()
        .map(|view| item(relation(view), ObjectKind::MaterializedView, view))
        .collect();
    // Overloads share a name, so a routine's id is its position.
    let routines: Vec<TreeItem> = objects
        .routines
        .iter()
        .enumerate()
        .map(|(ix, routine)| {
            item(
                format!("r{SEP}{name}{SEP}{ix}"),
                ObjectKind::Routine,
                &routine.name,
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
            TreeItem::new(
                format!("g{SEP}{name}{SEP}{label}"),
                format!("{label} ({})", items.len()),
            )
            .children(items)
        })
        .collect();
    if children.is_empty() {
        vec![TreeItem::new(format!("p{SEP}{name}"), "(empty)")]
    } else {
        children
    }
}

#[cfg(test)]
mod tests {
    use df_core::ObjectKind;
    use df_driver_api::{RoutineEntry, RoutineKind, SchemaObjects, TableEntry};

    use gpui_kit::component::tree::TreeItem;

    use super::{Node, TreeModel};

    fn node(kind: ObjectKind, name: &str) -> Node {
        Node {
            kind,
            schema: "sales".into(),
            name: name.into(),
        }
    }

    fn labels(items: &[TreeItem]) -> Vec<&str> {
        items.iter().map(|item| item.label.as_ref()).collect()
    }

    fn objects() -> SchemaObjects {
        SchemaObjects {
            tables: vec![TableEntry {
                name: "orders".into(),
                partitions: vec!["orders_2026".into()],
                partitioned: true,
            }],
            views: vec!["open_orders".into()],
            materialized_views: Vec::new(),
            routines: Vec::new(),
        }
    }

    #[test]
    fn lists_a_schema_once_when_it_is_first_expanded() {
        let mut model = TreeModel::default();
        assert_eq!(labels(&model.items()), ["connecting…"]);
        model.set_schemas(Ok(vec!["sales".into()]));
        let id = model.items()[0].id.clone();
        assert_eq!(model.expand(&id).as_deref(), Some("sales"));
        model.set_objects("sales", Ok(objects()));
        assert_eq!(model.expand(&id), None);

        let items = model.items();
        assert!(items[0].is_expanded());
        let groups = &items[0].children;
        assert_eq!(labels(groups), ["tables (1)", "views (1)"]);
    }

    #[test]
    fn knows_the_object_behind_each_node() {
        let mut model = TreeModel::default();
        model.set_schemas(Ok(vec!["sales".into()]));
        model.set_objects(
            "sales",
            Ok(SchemaObjects {
                materialized_views: vec!["totals".into()],
                routines: ["integer", "text"]
                    .map(|arguments| RoutineEntry {
                        name: "add".into(),
                        kind: RoutineKind::Function,
                        arguments: arguments.into(),
                    })
                    .into(),
                ..objects()
            }),
        );

        let items = model.items();
        let schema = &items[0];
        let groups = &schema.children;
        let table = &groups[0].children[0];
        let object = |item: &TreeItem| model.node(&item.id).cloned();

        assert_eq!(object(schema), Some(node(ObjectKind::Schema, "sales")));
        assert_eq!(object(table), Some(node(ObjectKind::Table, "orders")));
        let partition = ObjectKind::Partition {
            parent: "orders".into(),
        };
        assert_eq!(
            object(&table.children[0]),
            Some(node(partition, "orders_2026"))
        );
        assert_eq!(
            object(&groups[1].children[0]),
            Some(node(ObjectKind::View, "open_orders"))
        );
        assert_eq!(
            object(&groups[2].children[0]),
            Some(node(ObjectKind::MaterializedView, "totals"))
        );
        // Both overloads are there, each as its own node.
        let routines = &groups[3].children;
        assert_ne!(routines[0].id, routines[1].id);
        for routine in routines {
            assert_eq!(object(routine), Some(node(ObjectKind::Routine, "add")));
        }
        // A group is not an object.
        assert_eq!(object(&groups[0]), None);
    }

    #[test]
    fn a_new_schema_list_keeps_what_was_listed() {
        let mut model = TreeModel::default();
        model.set_schemas(Ok(vec!["sales".into(), "old".into()]));
        model.set_objects("sales", Ok(objects()));

        model.set_schemas(Ok(vec!["new".into(), "sales".into()]));

        let items = model.items();
        assert_eq!(labels(&items), ["new", "sales"]);
        assert_eq!(labels(&items[0].children), ["loading…"]);
        assert_eq!(labels(&items[1].children), ["tables (1)", "views (1)"]);
    }

    #[test]
    fn shows_the_server_error() {
        let mut model = TreeModel::default();
        model.set_schemas(Err("refused".into()));
        assert_eq!(labels(&model.items()), ["error: refused"]);
    }
}
