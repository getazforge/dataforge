//! A schema seen as a diagram: one node per table, one edge per foreign key. The diagram
//! is a view: changing it never changes the database.

mod discard;
mod layout;
mod table_edit;
#[cfg(test)]
mod tests;

use df_driver_api::{ColumnInfo, TableDetails};

pub use discard::{DiscardAnswer, DiscardPrompt, Loss};
pub use layout::{DiagramCloseOutcome, Note, Position};
pub use table_edit::TableEdit;

use crate::{CoreError, Explorer};

#[derive(Debug)]
pub struct Diagram {
    schema: String,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    notes: Vec<Note>,
}

#[derive(Debug)]
pub struct Node {
    pub table: String,
    pub columns: Vec<ColumnInfo>,
    /// The names of the primary key's columns; empty without one.
    pub primary_key: Vec<String>,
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
    /// Describes every table of the schema, one at a time.
    pub async fn load(explorer: &mut Explorer, schema: &str) -> Result<Self, CoreError> {
        let names: Vec<String> = explorer
            .schema(schema)
            .await?
            .tables
            .iter()
            .map(|table| table.name.clone())
            .collect();
        let mut tables = Vec::with_capacity(names.len());
        for name in names {
            let details = explorer.table(schema, &name).await?.clone();
            tables.push((name, details));
        }
        Ok(Self::from_tables(schema, tables))
    }

    /// A foreign key to a table that is not among `tables` has no edge.
    pub fn from_tables(schema: &str, tables: Vec<(String, TableDetails)>) -> Self {
        let edges = tables
            .iter()
            .flat_map(|(table, details)| {
                details
                    .foreign_keys
                    .iter()
                    .filter(|key| {
                        key.referenced_schema == schema
                            && tables.iter().any(|(name, _)| *name == key.referenced_table)
                    })
                    .map(|key| Edge {
                        name: key.name.clone(),
                        table: table.clone(),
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
            .map(|(index, (table, details))| {
                let position = Position {
                    column: index % width,
                    row: index / width,
                };
                let primary_key = details.primary_key().map(|key| key.columns.clone());
                Node {
                    table,
                    primary_key: primary_key.unwrap_or_default(),
                    columns: details.columns,
                    position,
                    opened_at: position,
                }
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

    /// The table editor for a node, with one new column pending. `None` when the diagram
    /// has no such node.
    pub fn new_column(&self, table: &str) -> Option<TableEdit> {
        let node = self.nodes.iter().find(|node| node.table == table)?;
        Some(TableEdit::with_new_column(&self.schema, node))
    }
}
