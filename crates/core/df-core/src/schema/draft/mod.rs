//! A table as it is being designed, a new one or one of the server: what the user has
//! typed so far, complete or not. Keys and indexes name their columns by id, so renaming a
//! column keeps them.

mod diff;
mod identity;
mod load;
mod parts;
mod script;
#[cfg(test)]
mod tests;

pub use diff::Status;
pub(crate) use identity::read as read_identity;
pub use parts::{
    ColumnId, DraftCheck, DraftColumn, DraftForeignKey, DraftIndex, DraftKey, DraftPair, OnServer,
    Part,
};
pub use script::{Field, Problem};

use std::sync::Arc;

use load::Loaded;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDraft {
    pub schema: String,
    pub name: String,
    pub comment: String,
    pub columns: Vec<DraftColumn>,
    pub keys: Vec<DraftKey>,
    pub foreign_keys: Vec<DraftForeignKey>,
    pub indexes: Vec<DraftIndex>,
    pub checks: Vec<DraftCheck>,
    next_column: ColumnId,
    /// Set on a table of the server: what it was when it was read.
    loaded: Option<Arc<Loaded>>,
}

/// Runs `body` with `list` bound to the list of `part`.
macro_rules! with_list {
    ($draft:expr, $part:expr, $list:ident => $body:expr) => {
        match $part {
            Part::Column => {
                let $list = &mut $draft.columns;
                $body
            }
            Part::Key => {
                let $list = &mut $draft.keys;
                $body
            }
            Part::ForeignKey => {
                let $list = &mut $draft.foreign_keys;
                $body
            }
            Part::Index => {
                let $list = &mut $draft.indexes;
                $body
            }
            Part::Check => {
                let $list = &mut $draft.checks;
                $body
            }
        }
    };
}

impl TableDraft {
    /// A new table in `schema`, with one column to fill in.
    pub fn new(schema: &str) -> Self {
        let mut draft = Self {
            schema: schema.to_owned(),
            ..Self::default()
        };
        draft.add(Part::Column);
        draft
    }

    pub fn len(&self, part: Part) -> usize {
        match part {
            Part::Column => self.columns.len(),
            Part::Key => self.keys.len(),
            Part::ForeignKey => self.foreign_keys.len(),
            Part::Index => self.indexes.len(),
            Part::Check => self.checks.len(),
        }
    }

    /// Adds an empty one at the end and returns its position. The first key is the
    /// primary key; a foreign key starts in the table's own schema, with a pair to fill in.
    pub fn add(&mut self, part: Part) -> usize {
        match part {
            Part::Column => {
                let id = self.new_column_id();
                self.columns.push(DraftColumn {
                    id,
                    ..DraftColumn::default()
                });
            }
            Part::Key => {
                let primary = !self.keys.iter().any(|key| key.primary);
                self.keys.push(DraftKey {
                    primary,
                    ..DraftKey::default()
                });
            }
            Part::ForeignKey => self.foreign_keys.push(DraftForeignKey {
                ref_schema: self.schema.clone(),
                pairs: vec![DraftPair::default()],
                ..DraftForeignKey::default()
            }),
            Part::Index => self.indexes.push(DraftIndex::default()),
            Part::Check => self.checks.push(DraftCheck::default()),
        }
        self.len(part) - 1
    }

    fn new_column_id(&mut self) -> ColumnId {
        self.next_column += 1;
        self.next_column
    }

    pub fn remove(&mut self, part: Part, position: usize) {
        if position >= self.len(part) {
            return;
        }
        let column = (part == Part::Column).then(|| self.columns[position].id);
        with_list!(self, part, list => drop(list.remove(position)));
        if let Some(id) = column {
            self.forget_column(id);
        }
    }

    /// Takes the column out of every key and index. An empty primary key is no key, and
    /// one of the server goes too when it is left without columns, or cannot be written
    /// again with fewer.
    fn forget_column(&mut self, id: ColumnId) {
        self.set_in_primary_key(id, false);
        self.keys
            .retain_mut(|key| without(&mut key.columns, &id, |of| of, &key.server));
        self.foreign_keys
            .retain_mut(|key| without(&mut key.pairs, &Some(id), |pair| &pair.column, &key.server));
        self.indexes.retain_mut(|index| {
            !index.uses.contains(&id) && without(&mut index.columns, &id, |of| of, &index.server)
        });
    }

    /// Adds a copy after `position` and returns where it is. A name that must be unique
    /// gets a suffix, and the copy of the primary key is a unique key.
    pub fn duplicate(&mut self, part: Part, position: usize) -> usize {
        if position >= self.len(part) {
            return position;
        }
        let at = position + 1;
        match part {
            Part::Column => {
                let mut copy = self.columns[position].clone();
                copy.id = self.new_column_id();
                copy.name = suffixed(&copy.name);
                // Most engines take one in a table.
                copy.identity = None;
                self.columns.insert(at, copy);
            }
            Part::Key => {
                let mut copy = self.keys[position].clone();
                copy.primary = false;
                copy.name = suffixed(&copy.name);
                copy.server = None;
                self.keys.insert(at, copy);
            }
            Part::ForeignKey => {
                let mut copy = self.foreign_keys[position].clone();
                copy.name = suffixed(&copy.name);
                copy.server = None;
                self.foreign_keys.insert(at, copy);
            }
            Part::Index => {
                let mut copy = self.indexes[position].clone();
                copy.name = suffixed(&copy.name);
                copy.server = None;
                copy.uses.clear();
                self.indexes.insert(at, copy);
            }
            Part::Check => {
                let mut copy = self.checks[position].clone();
                copy.server = None;
                self.checks.insert(at, copy);
            }
        }
        at
    }

    /// Swaps with the one before or after. `None` at the end of the list.
    pub fn shift(&mut self, part: Part, position: usize, down: bool) -> Option<usize> {
        let other = if down {
            position + 1
        } else {
            position.checked_sub(1)?
        };
        if position.max(other) >= self.len(part) {
            return None;
        }
        with_list!(self, part, list => list.swap(position, other));
        Some(other)
    }

    /// Whether nothing was typed in the column and nothing names it. It is not part of
    /// the table yet: typing a table leaves one behind the last column.
    pub fn is_unused(&self, column: &DraftColumn) -> bool {
        if self.original_column(column.id).is_some() {
            return false;
        }
        let typed = [
            &column.name,
            &column.data_type,
            &column.default,
            &column.comment,
        ];
        let keyed = self.keys.iter().map(|key| &key.columns);
        let mut keyed = keyed.chain(self.indexes.iter().map(|index| &index.columns));
        let mut pairs = self.foreign_keys.iter().flat_map(|key| &key.pairs);
        typed.iter().all(|text| text.trim().is_empty())
            && column.identity.is_none()
            && !keyed.any(|columns| columns.contains(&column.id))
            && !pairs.any(|pair| pair.column == Some(column.id))
    }

    pub fn column(&self, id: ColumnId) -> Option<&DraftColumn> {
        self.columns.iter().find(|column| column.id == id)
    }

    /// The names of `columns`, in their order.
    pub fn column_names(&self, columns: &[ColumnId]) -> Vec<String> {
        columns
            .iter()
            .filter_map(|&id| Some(self.column(id)?.name.clone()))
            .collect()
    }

    pub fn in_primary_key(&self, id: ColumnId) -> bool {
        self.keys
            .iter()
            .any(|key| key.primary && key.columns.contains(&id))
    }

    /// Puts the column in the primary key or takes it out, making or removing the key.
    /// The column goes before the first one of the key that is below it in the table.
    pub fn set_in_primary_key(&mut self, id: ColumnId, member: bool) {
        if member == self.in_primary_key(id) {
            return;
        }
        let order: Vec<ColumnId> = self.columns.iter().map(|column| column.id).collect();
        let row = |of: ColumnId| order.iter().position(|&id| id == of);
        let found = self.keys.iter().position(|key| key.primary);
        if member {
            let at = found.unwrap_or_else(|| {
                let key = DraftKey {
                    primary: true,
                    columns: Vec::new(),
                    ..self.dropped_primary_key().cloned().unwrap_or_default()
                };
                self.keys.insert(0, key);
                0
            });
            let columns = &mut self.keys[at].columns;
            let before = columns.iter().position(|&of| row(of) > row(id));
            columns.insert(before.unwrap_or(columns.len()), id);
        } else if let Some(at) = found {
            self.keys[at].columns.retain(|&of| of != id);
            if self.keys[at].columns.is_empty() {
                self.keys.remove(at);
            }
        }
    }

    /// Makes the key at `position` the primary key or a unique one.
    pub fn set_primary_key(&mut self, position: usize, primary: bool) {
        for (at, key) in self.keys.iter_mut().enumerate() {
            if at == position {
                key.primary = primary;
            } else if primary {
                key.primary = false;
            }
        }
    }

    /// The name of the index, made up when the user gave none.
    pub fn index_name(&self, index: &DraftIndex) -> String {
        if !index.name.trim().is_empty() {
            return index.name.clone();
        }
        let mut parts = vec![self.name.clone()];
        parts.extend(self.column_names(&index.columns));
        parts.push("idx".to_owned());
        parts.retain(|part| !part.is_empty());
        parts.join("_")
    }
}

/// Takes the column `id` out of `columns`, and says whether what they are of stays.
fn without<T, Id: PartialEq>(
    columns: &mut Vec<T>,
    id: &Id,
    id_of: impl Fn(&T) -> &Id,
    server: &Option<OnServer>,
) -> bool {
    let before = columns.len();
    columns.retain(|column| id_of(column) != id);
    columns.len() == before
        || server
            .as_ref()
            .is_none_or(|server| server.locked.is_none() && !columns.is_empty())
}

/// A blank name stays blank.
fn suffixed(name: &str) -> String {
    if name.trim().is_empty() {
        name.to_owned()
    } else {
        format!("{name}_2")
    }
}
