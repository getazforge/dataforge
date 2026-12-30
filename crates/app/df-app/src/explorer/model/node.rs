//! What the tree's nodes stand for.

use df_core::{ObjectKind, ObjectPath};
use df_driver_api::RoutineEntry;

use super::Part;
use crate::backend::SourceKey;

/// What a node stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Source,
    Database,
    /// Of a schema's objects, or of data sources.
    Folder,
    Bookmarks,
    Object(ObjectKind),
    Part(Part),
    /// Says that there is nothing, or nothing yet.
    Waiting,
    /// Says why there is nothing.
    Failed,
}

impl Kind {
    pub fn counts_children(&self) -> bool {
        matches!(self, Self::Folder | Self::Bookmarks)
    }

    /// Whether the node holds rows to show in the grid.
    pub fn opens(&self) -> bool {
        matches!(self, Self::Object(kind) if has_rows(kind))
    }
}

/// The database object behind a tree node. A schema's `schema` is its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub source: SourceKey,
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

    /// Its path in the index of what is listed.
    pub fn path(&self) -> ObjectPath {
        ObjectPath {
            connection: self.source.to_string().into(),
            schema: self.schema.clone(),
            kind: self.kind.clone(),
            name: self.name.clone(),
        }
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
            // The explorer labels each connection with its source's key.
            source: SourceKey::read(&path.connection).unwrap_or_default(),
            kind: path.kind.clone(),
            schema: path.schema.clone(),
            name: path.name.clone(),
            routine: None,
        }
    }
}
