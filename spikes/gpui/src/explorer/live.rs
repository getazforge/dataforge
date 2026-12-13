//! The tree of the real database: schema names first, then a schema's tables, views
//! and routines when it is expanded, as the core's `Explorer` lists them.

use std::collections::{HashMap, HashSet};

use df_driver_api::SchemaObjects;
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

/// Separates the parts of a node id; it cannot appear in a name typed by a user.
const SEP: char = '\u{1f}';

#[derive(Debug, Default)]
pub struct LiveTree {
    /// `None` until the server answers.
    schemas: Option<Result<Vec<Schema>, String>>,
    expanded: HashSet<SharedString>,
    /// Nodes that open in the grid, with their schema and name.
    openable: HashMap<SharedString, (String, String)>,
}

#[derive(Debug)]
struct Schema {
    name: String,
    /// `None` until the schema is first expanded and listed.
    objects: Option<Result<SchemaObjects, String>>,
}

impl LiveTree {
    pub fn set_schemas(&mut self, schemas: Result<Vec<String>, String>) {
        self.schemas = Some(schemas.map(|names| {
            names
                .into_iter()
                .map(|name| Schema {
                    name,
                    objects: None,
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

    pub fn schema_names(&self) -> Vec<&str> {
        match &self.schemas {
            Some(Ok(schemas)) => schemas.iter().map(|s| s.name.as_str()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn is_listed(&self, schema: &str) -> bool {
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

    pub fn schema_id(schema: &str) -> SharedString {
        format!("s{SEP}{schema}").into()
    }

    pub fn openable(&self, id: &SharedString) -> Option<&(String, String)> {
        self.openable.get(id)
    }

    pub fn items(&mut self) -> Vec<TreeItem> {
        self.openable.clear();
        let schemas = match &self.schemas {
            None => return vec![TreeItem::new("loading", "connecting…")],
            Some(Err(err)) => return vec![TreeItem::new("error", format!("error: {err}"))],
            Some(Ok(schemas)) => schemas,
        };
        let mut openable = HashMap::new();
        let items = schemas
            .iter()
            .map(|schema| {
                let children = schema_children(schema, &mut openable);
                self.restore(
                    TreeItem::new(Self::schema_id(&schema.name), schema.name.clone())
                        .children(children),
                )
            })
            .collect();
        self.openable = openable;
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

fn schema_children(
    schema: &Schema,
    openable: &mut HashMap<SharedString, (String, String)>,
) -> Vec<TreeItem> {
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
    let mut open = |object: &str| {
        let id: SharedString = format!("t{SEP}{name}{SEP}{object}").into();
        openable.insert(id.clone(), (name.clone(), object.to_owned()));
        TreeItem::new(id, object.to_owned())
    };
    let mut tables = Vec::new();
    for table in &objects.tables {
        let partitions: Vec<TreeItem> = table.partitions.iter().map(|p| open(p)).collect();
        tables.push(open(&table.name).children(partitions));
    }
    let views: Vec<TreeItem> = objects.views.iter().map(|v| open(v)).collect();
    let matviews: Vec<TreeItem> = objects.materialized_views.iter().map(|v| open(v)).collect();
    let routines: Vec<TreeItem> = objects
        .routines
        .iter()
        .enumerate()
        .map(|(ix, r)| TreeItem::new(format!("r{SEP}{name}{SEP}{ix}"), r.clone()))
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
