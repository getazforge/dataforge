//! What the tree's nodes stand for.

use df_core::{ObjectKind, ObjectPath};
use df_driver_api::RoutineEntry;

use super::Part;

/// What a node stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Source,
    Database,
    Folder,
    Object(ObjectKind),
    Part(Part),
    /// Says that there is nothing, or nothing yet.
    Waiting,
    /// Says why there is nothing.
    Failed,
}

impl Kind {
    pub fn counts_children(&self) -> bool {
        matches!(self, Self::Folder)
    }

    /// Whether the node holds rows to show in the grid.
    pub fn opens(&self) -> bool {
        matches!(self, Self::Object(kind) if has_rows(kind))
    }
}

/// How far the data source has got with its first answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    /// There is no data source.
    None,
    Opening,
    Open,
    Failed,
}

/// The database object behind a tree node. A schema's `schema` is its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: ObjectKind,
    pub schema: String,
    pub name: String,
    /// A routine's catalog entry, which tells its overloads apart. Only the tree knows
    /// it: a node found by name has none.
    pub routine: Option<RoutineEntry>,
}

impl Node {
    /// Whether the object holds rows to show in the grid.
    pub fn opens(&self) -> bool {
        has_rows(&self.kind)
    }
}

fn has_rows(kind: &ObjectKind) -> bool {
    match kind {
        ObjectKind::Table
        | ObjectKind::Partition { .. }
        | ObjectKind::View
        | ObjectKind::MaterializedView => true,
        ObjectKind::Schema | ObjectKind::Routine => false,
    }
}

impl From<&ObjectPath> for Node {
    fn from(path: &ObjectPath) -> Self {
        Self {
            kind: path.kind.clone(),
            schema: path.schema.clone(),
            name: path.name.clone(),
            routine: None,
        }
    }
}
