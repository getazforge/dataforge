//! A schema seen as a diagram: one node per table or view, one edge per foreign key. The
//! diagram is a view: changing it never changes the database.

mod arrange;
#[cfg(test)]
mod arrange_tests;
mod described;
#[cfg(test)]
mod described_tests;
mod discard;
mod layout;
mod table_edit;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use df_driver_api::ColumnInfo;

pub use described::{Comments, Described};
pub use discard::{DiscardAnswer, DiscardPrompt, Loss};
pub use layout::{DiagramCloseOutcome, Note, Position};
pub use table_edit::TableEdit;

use crate::{CoreError, Explorer, ObjectKind};

#[derive(Debug)]
pub struct Diagram {
    schema: String,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    notes: Vec<Note>,
}

#[derive(Debug)]
pub struct Node {
    /// The name of the table or the view.
    pub table: String,
    pub kind: ObjectKind,
    /// Those of a table may come without the labels of an enum.
    pub columns: Vec<ColumnInfo>,
    /// The names of the primary key's columns; empty without one.
    pub primary_key: Vec<String>,
    pub comments: Comments,
    pub position: Position,
    opened_at: Position,
}

/// A foreign key from `table` to `referenced_table`.
#[derive(Debug, PartialEq, Eq)]
pub struct Edge {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
}

impl Node {
    fn new(described: Described, position: Position) -> Self {
        let primary_key = described.details.primary_key();
        Self {
            primary_key: primary_key.map_or_else(Vec::new, |key| key.columns.clone()),
            table: described.name,
            kind: described.kind,
            columns: described.details.columns,
            comments: described.comments,
            position,
            opened_at: position,
        }
    }

    /// The columns of a view are those of its query.
    pub fn offers(&self, action: NodeAction) -> bool {
        match action {
            NodeAction::RemoveFromDiagram => true,
            NodeAction::NewColumn => self.kind == ObjectKind::Table,
        }
    }
}

/// What the user can do with a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeAction {
    RemoveFromDiagram,
    NewColumn,
}

impl NodeAction {
    pub const ALL: [Self; 2] = [Self::RemoveFromDiagram, Self::NewColumn];

    pub fn label(self) -> &'static str {
        match self {
            Self::RemoveFromDiagram => "Remove from diagram",
            Self::NewColumn => "New column…",
        }
    }
}

impl Diagram {
    /// Describes every table and view of the schema. The tables are read at once; a view, and
    /// a table whose definition does not say all that its card shows, on its own.
    pub async fn load(explorer: &mut Explorer, schema: &str) -> Result<Self, CoreError> {
        let objects = explorer.schema(schema).await?;
        let of_kind = |names: &[String], kind: ObjectKind| -> Vec<_> {
            let names = names.iter().cloned();
            names.map(|name| (name, kind.clone())).collect()
        };
        let tables: Vec<_> = objects.tables.iter().map(|it| it.name.clone()).collect();
        let names = [
            of_kind(&tables, ObjectKind::Table),
            of_kind(&objects.views, ObjectKind::View),
            of_kind(&objects.materialized_views, ObjectKind::MaterializedView),
        ]
        .concat();
        // One definition that cannot be read fails them all: each card then reads its own.
        let definitions = explorer.definitions(schema).await.unwrap_or_default();
        let mut definitions: HashMap<_, _> = definitions.into_iter().collect();
        let mut tables = Vec::with_capacity(names.len());
        for (name, kind) in names {
            let definition = definitions.remove(&name);
            let details = match definition.as_ref().and_then(described::shown) {
                Some(details) => details,
                None => explorer.table(schema, &name).await?.clone(),
            };
            let comments = match definition {
                Some(definition) => definition.into(),
                None => Comments::read(explorer, schema, &name).await,
            };
            tables.push(Described {
                name,
                kind,
                details,
                comments,
            });
        }
        Ok(Self::from_tables(schema, tables))
    }

    /// A foreign key to a table that is not among `tables` has no edge.
    pub fn from_tables(schema: &str, tables: Vec<Described>) -> Self {
        let edges = tables
            .iter()
            .flat_map(|table| {
                table
                    .details
                    .foreign_keys
                    .iter()
                    .filter(|key| {
                        key.referenced_schema == schema
                            && tables.iter().any(|it| it.name == key.referenced_table)
                    })
                    .map(|key| Edge {
                        name: key.name.clone(),
                        table: table.name.clone(),
                        columns: key.columns.clone(),
                        referenced_table: key.referenced_table.clone(),
                        referenced_columns: key.referenced_columns.clone(),
                    })
            })
            .collect();
        // A grid about as wide as it is tall.
        let width = tables.len().isqrt() + usize::from(tables.len().isqrt().pow(2) < tables.len());
        let nodes = tables
            .into_iter()
            .enumerate()
            .map(|(index, table)| {
                let position = Position {
                    column: index % width,
                    row: index / width,
                };
                Node::new(table, position)
            })
            .collect();
        Self {
            schema: schema.to_owned(),
            nodes,
            edges,
            notes: Vec::new(),
        }
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// Takes the table and its edges out of the view; the other nodes stay where they are.
    pub fn remove(&mut self, table: &str) {
        self.nodes.retain(|node| node.table != table);
        self.edges
            .retain(|edge| edge.table != table && edge.referenced_table != table);
    }

    /// Shows a table as it is now, where it was. Its edges stay as they were read.
    pub fn update(&mut self, described: Described) {
        let mut nodes = self.nodes.iter_mut();
        if let Some(node) = nodes.find(|node| node.table == described.name) {
            *node = Node {
                opened_at: node.opened_at,
                ..Node::new(described, node.position)
            };
        }
    }

    /// The table editor for a node, with one new column pending. `None` when the diagram
    /// has no such table.
    pub fn new_column(&self, table: &str) -> Option<TableEdit> {
        let mut nodes = self.nodes.iter();
        let node = nodes.find(|node| node.table == table && node.offers(NodeAction::NewColumn))?;
        Some(TableEdit::with_new_column(&self.schema, node))
    }
}
