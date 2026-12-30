//! Builds the tree's items from what the model has listed.

use std::collections::HashMap;

use df_core::ObjectKind;
use df_driver_api::{RoutineEntry, SchemaObjects, TableEntry};
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use crate::backend::SourceKey;

use super::{
    DATABASE, Node, Part, SEP, SOURCE, Schema, TABLES, TreeModel, details, relation_id, schema_id,
};

/// The items of one build, and what those that stand for something stand for.
#[derive(Default)]
struct Builder {
    nodes: HashMap<SharedString, Node>,
    parts: HashMap<SharedString, Part>,
    tables_name: Option<&'static str>,
    source: SourceKey,
}

impl TreeModel {
    pub fn items(&mut self) -> Vec<TreeItem> {
        let mut builder = Builder {
            tables_name: self.tables_name,
            source: self.key,
            ..Builder::default()
        };
        let items = self.database_items(&mut builder);
        self.nodes = builder.nodes;
        self.parts = builder.parts;
        match &self.source {
            Some(name) => vec![self.container(SOURCE, name, items)],
            None => items,
        }
    }

    /// The database, or its schemas when the engine has no such level. Until the server
    /// answers, what there is to say instead.
    fn database_items(&self, builder: &mut Builder) -> Vec<TreeItem> {
        let schemas = match &self.schemas {
            None => return vec![TreeItem::new("loading", "connecting…")],
            Some(Err(err)) => return vec![TreeItem::new("error", format!("error: {err}"))],
            Some(Ok(_)) if self.lists_keys => return Vec::new(),
            Some(Ok(schemas)) => schemas,
        };
        let shown = schemas
            .iter()
            .filter(|schema| !self.hidden.contains(&schema.name));
        let items = shown
            .filter_map(|schema| {
                let open = self.shows_objects(&schema.name);
                builder.schema(schema, &self.filter, open)
            })
            .map(|item| self.restore(item))
            .collect();
        let items = match self.schema_counts() {
            Some((0, listed)) if listed > 0 => {
                vec![TreeItem::new("hidden", "all schemas hidden")]
            }
            _ => items,
        };
        match &self.database {
            Some(name) => vec![self.container(DATABASE, name, items)],
            None => items,
        }
    }

    /// The data source or the database. A filter opens them, to show what it found, unless
    /// there is nothing to search.
    fn container(&self, id: &'static str, name: &SharedString, items: Vec<TreeItem>) -> TreeItem {
        let searched = !self.filter.is_empty() && matches!(self.schemas, Some(Ok(_)));
        let expanded = searched || self.expanded.contains(id);
        TreeItem::new(id, name.clone())
            .children(items)
            .expanded(expanded)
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

/// Whether `name` has `filter`, which is in lower case, in it.
fn has(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(filter)
}

/// What there is to say in place of the schema's objects.
fn waiting(schema: &str, text: &'static str) -> TreeItem {
    TreeItem::new(format!("p{SEP}{schema}"), text)
}

impl Builder {
    /// `None` when `filter` finds neither the schema nor anything in it. One that is not
    /// `open` has a placeholder for what it holds, which may be thousands of tables.
    fn schema(&mut self, schema: &Schema, filter: &str, open: bool) -> Option<TreeItem> {
        let name = &schema.name;
        // A schema found by its own name shows all it holds.
        let named = has(name, filter);
        let children = if open {
            self.schema_children(schema, if named { "" } else { filter })
        } else {
            vec![waiting(name, "loading…")]
        };
        if !named && children.is_empty() {
            return None;
        }
        let item = self.object(schema_id(name), schema, ObjectKind::Schema, name, None);
        Some(item.children(children))
    }

    /// The groups of the schema's objects that `filter` lets through; without a filter,
    /// or else what there is to say in their place.
    fn schema_children(&mut self, schema: &Schema, filter: &str) -> Vec<TreeItem> {
        let name = &schema.name;
        let objects = match &schema.objects {
            None | Some(Err(_)) if !filter.is_empty() => return Vec::new(),
            None => return vec![waiting(name, "loading…")],
            Some(Err(err)) => {
                let id = format!("e{SEP}{name}");
                return vec![TreeItem::new(id, format!("error: {err}"))];
            }
            Some(Ok(objects)) => objects,
        };
        let children: Vec<TreeItem> = self
            .groups(schema, objects, filter)
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(label, items)| {
                TreeItem::new(format!("g{SEP}{name}{SEP}{label}"), label).children(items)
            })
            .collect();
        if children.is_empty() && filter.is_empty() {
            vec![waiting(name, "(empty)")]
        } else {
            children
        }
    }

    fn groups(
        &mut self,
        schema: &Schema,
        objects: &SchemaObjects,
        filter: &str,
    ) -> [(&'static str, Vec<TreeItem>); 4] {
        let tables = objects
            .tables
            .iter()
            .filter_map(|table| self.table(schema, table, filter))
            .collect();
        let mut views = |views: &[String], kind: ObjectKind| {
            views
                .iter()
                .filter(|view| has(view, filter))
                .map(|view| self.relation(schema, kind.clone(), view, None))
                .collect()
        };
        let plain = views(&objects.views, ObjectKind::View);
        let materialized = views(&objects.materialized_views, ObjectKind::MaterializedView);
        // Overloads share a name, so a routine's id is its position.
        let routines = objects
            .routines
            .iter()
            .enumerate()
            .filter(|(_, routine)| has(&routine.name, filter))
            .map(|(ix, routine)| {
                let id = format!("r{SEP}{}{SEP}{ix}", schema.name).into();
                let kind = ObjectKind::Routine;
                self.object(id, schema, kind, &routine.name, Some(routine))
            })
            .collect();
        [
            (self.tables_name.unwrap_or(TABLES), tables),
            ("views", plain),
            ("materialized views", materialized),
            ("routines", routines),
        ]
    }

    /// `None` when `filter` finds neither the table nor a partition of it.
    fn table(&mut self, schema: &Schema, table: &TableEntry, filter: &str) -> Option<TreeItem> {
        let named = has(&table.name, filter);
        let partitions: Vec<TreeItem> = table
            .partitions
            .iter()
            .filter(|partition| named || has(partition, filter))
            .map(|partition| {
                let parent = table.name.clone();
                self.relation(schema, ObjectKind::Partition { parent }, partition, None)
            })
            .collect();
        if partitions.is_empty() && !named {
            return None;
        }
        let folder = (!partitions.is_empty()).then(|| {
            let id = format!("g{SEP}{}{SEP}{}{SEP}partitions", schema.name, table.name);
            TreeItem::new(id, "partitions").children(partitions)
        });
        Some(self.relation(schema, ObjectKind::Table, &table.name, folder))
    }

    /// A table, partition or view, which holds its columns, keys and indexes, and its
    /// `partitions` folder if it has one.
    fn relation(
        &mut self,
        schema: &Schema,
        kind: ObjectKind,
        name: &str,
        partitions: Option<TreeItem>,
    ) -> TreeItem {
        let relation = schema.relations.get(name);
        let listed = relation.and_then(|relation| relation.details.as_ref());
        let asked = relation.is_some_and(|relation| relation.asked);
        // A placeholder makes the relation a folder, which one with partitions already is.
        let mut children = if listed.is_some() || asked || partitions.is_none() {
            details::children(&schema.name, name, listed, &mut self.parts)
        } else {
            Vec::new()
        };
        children.extend(partitions);
        self.object(relation_id(&schema.name, name), schema, kind, name, None)
            .children(children)
    }

    fn object(
        &mut self,
        id: SharedString,
        schema: &Schema,
        kind: ObjectKind,
        name: &str,
        routine: Option<&RoutineEntry>,
    ) -> TreeItem {
        let node = Node {
            source: self.source,
            kind,
            schema: schema.name.clone(),
            name: name.to_owned(),
            routine: routine.cloned(),
        };
        self.nodes.insert(id.clone(), node);
        TreeItem::new(id, name.to_owned())
    }
}
