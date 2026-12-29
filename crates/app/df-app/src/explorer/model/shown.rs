//! Which schemas the tree shows, and what is around one of its nodes.

use std::collections::BTreeSet;

use df_core::ObjectKind;
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use super::{DATABASE, Kind, Node, SEP, SOURCE, TreeModel, relation_id, schema_id};

impl TreeModel {
    pub fn hidden(&self) -> &BTreeSet<String> {
        &self.hidden
    }

    /// Leaves these schemas out of the tree. What they hold is kept for when they return.
    pub fn set_hidden(&mut self, hidden: BTreeSet<String>) {
        self.hidden = hidden;
    }

    /// Every schema the server listed, shown or not.
    pub fn schema_names(&self) -> impl Iterator<Item = &str> {
        let schemas = self.schemas.iter().flatten().flatten();
        schemas.map(|schema| schema.name.as_str())
    }

    pub fn shown_schemas(&self) -> impl Iterator<Item = &str> {
        self.schema_names()
            .filter(|name| !self.hidden.contains(*name))
    }

    /// How many schemas are shown, and of how many; `None` until they are listed.
    pub fn schema_counts(&self) -> Option<(usize, usize)> {
        let listed = self.schemas.as_ref()?.as_ref().ok()?;
        Some((self.shown_schemas().count(), listed.len()))
    }

    /// Whether the schemas are right under the node `id`.
    pub fn holds_schemas(&self, id: &SharedString) -> bool {
        *id == match &self.database {
            Some(_) => DATABASE,
            None => SOURCE,
        }
    }

    /// Opens every node whose children are listed, and none that would have to be.
    pub fn expand_all(&mut self) {
        // What a closed schema holds is not among the items.
        let listed: Vec<_> = self.listed().map(|(schema, _)| schema_id(schema)).collect();
        self.expanded.extend(listed);
        let items = self.items();
        self.expand_listed(&items);
    }

    fn expand_listed(&mut self, items: &[TreeItem]) {
        for item in items {
            let is_listed = |child: &TreeItem| {
                // A table shows its partitions before the rest is listed.
                let partitions = item.id.starts_with('t') && child.id.starts_with('g');
                !partitions && !matches!(self.kind(&child.id), Kind::Waiting | Kind::Failed)
            };
            if item.children.first().is_some_and(is_listed) {
                self.expanded.insert(item.id.clone());
            }
            self.expand_listed(&item.children);
        }
    }

    /// The schema the node `id` is, or is in.
    pub fn schema_of(&self, id: &SharedString) -> Option<&str> {
        let schema = id.split(SEP).nth(1)?;
        self.schema_names().find(|name| *name == schema)
    }

    /// The table the node `id` is, or is a part of.
    pub fn table_of(&self, id: &SharedString) -> Option<&Node> {
        let mut path = id.split(SEP);
        // The other nodes have something else than a table's name in its place.
        if !matches!(path.next()?, "t" | "d" | "p" | "e") {
            return None;
        }
        let node = self.nodes.get(&relation_id(path.next()?, path.next()?))?;
        let is_table = matches!(node.kind, ObjectKind::Table | ObjectKind::Partition { .. });
        is_table.then_some(node)
    }

    /// The table or view `name`, if its schema's objects are listed.
    pub fn relation(&self, schema: &str, name: &str) -> Option<Node> {
        let (_, objects) = self.listed().find(|(listed, _)| *listed == schema)?;
        let has = |names: &[String]| names.iter().any(|listed| listed == name);
        let partitioned = |parent: &str| ObjectKind::Partition {
            parent: parent.to_owned(),
        };
        let table = objects.tables.iter().find_map(|table| {
            if table.name == name {
                Some(ObjectKind::Table)
            } else {
                has(&table.partitions).then(|| partitioned(&table.name))
            }
        });
        let view = || has(&objects.views).then_some(ObjectKind::View);
        let materialized =
            || has(&objects.materialized_views).then_some(ObjectKind::MaterializedView);
        Some(Node {
            source: self.key,
            kind: table.or_else(view).or_else(materialized)?,
            schema: schema.to_owned(),
            name: name.to_owned(),
            routine: None,
        })
    }
}
