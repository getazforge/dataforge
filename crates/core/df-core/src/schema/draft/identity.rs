//! The identity of a draft's columns: whether one can have it, and what changes it.

use df_driver_api::{ColumnDefault, ColumnDefinition, Engine};
use df_sql::Dialect;
use df_sql::ddl::{Identity, Index, TableDesign, sqlite};

use super::{ColumnId, DraftColumn, DraftIndex, DraftKey, Field, TableDraft};
use crate::schema::TableChange;

/// The identity of a column of the server.
pub(crate) fn read(found: &ColumnDefinition) -> Option<Identity> {
    let ColumnDefault::Identity { always } = found.default else {
        return None;
    };
    let mut identity = Identity {
        always,
        ..Identity::default()
    };
    if let Some(options) = &found.identity {
        identity.start = options.start.to_string();
        identity.step = options.step.to_string();
        if let Some((minimum, maximum)) = options.bounds {
            identity.minimum = minimum.to_string();
            identity.maximum = maximum.to_string();
        }
    }
    Some(identity)
}

/// The numbers of the column's identity that are not numbers, and a step that goes nowhere.
pub(super) fn wrong_numbers(column: &DraftColumn) -> impl Iterator<Item = Field> {
    let numbers = column.identity.iter().flat_map(|identity| {
        [
            (Field::Start, &identity.start),
            (Field::Step, &identity.step),
            (Field::Minimum, &identity.minimum),
            (Field::Maximum, &identity.maximum),
        ]
    });
    numbers.filter_map(|(field, text)| {
        let wrong = match text.parse::<i128>() {
            Ok(number) => number == 0 && field == Field::Step,
            Err(_) => !text.is_empty(),
        };
        wrong.then_some(field)
    })
}

impl TableDraft {
    /// Why `column` cannot be given an identity or have its own changed; `None` when it can.
    pub fn identity_refusal(&self, engine: Engine, column: &DraftColumn) -> Option<&'static str> {
        if column.fixed_default {
            return Some("The server already generates this column");
        }
        match engine {
            Engine::SqlServer if self.original_column(column.id).is_some() => {
                Some("SQL Server cannot change the identity of an existing column")
            }
            Engine::Sqlite if self.is_existing() => {
                Some("SQLite cannot change autoincrement on an existing table")
            }
            Engine::Sqlite if !self.is_integer_key(column) => {
                Some("Only for an integer column that is the primary key")
            }
            _ => None,
        }
    }

    /// Makes the column at `position` an identity one, or an ordinary one again with what
    /// it had on the server. An identity column has no default and, but on SQLite, is
    /// never null.
    pub fn set_identity(&mut self, engine: Engine, position: usize, identity: Option<Identity>) {
        let Some(column) = self.columns.get(position) else {
            return;
        };
        let original = self.original_column(column.id).cloned();
        let column = &mut self.columns[position];
        if identity.is_some() {
            column.default.clear();
            column.not_null |= engine != Engine::Sqlite;
        } else if let Some(original) = original.filter(|original| original.identity.is_none()) {
            column.default = original.default;
            column.not_null = original.not_null;
        }
        column.identity = identity;
    }

    /// Whether the table is to have `column` as an identity one. On SQLite one that is no
    /// longer an integer key is not, whatever was chosen before.
    pub fn has_identity(&self, engine: Engine, column: &DraftColumn) -> bool {
        column.identity.is_some() && (engine != Engine::Sqlite || self.is_integer_key(column))
    }

    fn is_integer_key(&self, column: &DraftColumn) -> bool {
        column.data_type.trim().eq_ignore_ascii_case("integer")
            && self.is_whole_primary_key(column.id)
    }

    fn is_whole_primary_key(&self, id: ColumnId) -> bool {
        let mut keys = self.keys.iter();
        keys.any(|key| key.primary && key.columns == [id])
    }

    /// Of the columns that are kept without theirs, by the names they have on the server.
    /// MySQL refuses to drop the key that an `auto_increment` column leads, so there it also
    /// goes from a column that is removed or leads no key in the end.
    pub(super) fn dropped_identities(&self, before: &Self, dialect: Dialect) -> Vec<TableChange> {
        let loses_its_key = |id| {
            leads_one(id, &before.keys, &before.indexes)
                && !leads_one(id, &self.keys, &self.indexes)
        };
        let dropped = before.columns.iter().filter(|old| {
            old.identity.is_some()
                && match self.column(old.id) {
                    Some(now) if now.identity.is_none() => true,
                    Some(_) => dialect == Dialect::MySql && loses_its_key(old.id),
                    None => dialect == Dialect::MySql,
                }
        });
        let drop = |column: &DraftColumn| TableChange::DropIdentity {
            name: column.name.clone(),
        };
        dropped.map(drop).collect()
    }

    /// The index MySQL needs while the keys change, when an `auto_increment` column leads
    /// one before and after but none all along. Without the index the column would have to
    /// lose its `auto_increment` meanwhile, and the server would then number on from the
    /// highest value left, using those of deleted rows again. `old_keys` are the server's,
    /// renamed.
    pub(super) fn spare_index(
        &self,
        before: &Self,
        old_keys: &[DraftKey],
        dialect: Dialect,
    ) -> Option<Index> {
        if dialect != Dialect::MySql {
            return None;
        }
        let column = before.columns.iter().find(|old| {
            let keys = old_keys.iter().filter(|key| self.keys.contains(key));
            let indexes = before.indexes.iter();
            let indexes = indexes.filter(|index| self.indexes.contains(index));
            let now = self.column(old.id);
            old.identity.is_some()
                && now.is_some_and(|now| now.identity.is_some())
                && leads_one(old.id, &before.keys, &before.indexes)
                && leads_one(old.id, &self.keys, &self.indexes)
                && !leads_one(old.id, keys, indexes)
        })?;
        let mut name = "keeps_auto_increment".to_owned();
        let taken = |name: &str| {
            [before, self].into_iter().any(|table| {
                let keys = table.keys.iter().map(|key| key.name.clone());
                let indexes = table.indexes.iter().map(|index| table.index_name(index));
                keys.chain(indexes)
                    .any(|other| other.trim().eq_ignore_ascii_case(name))
            })
        };
        while taken(&name) {
            name.push('_');
        }
        Some(Index {
            name,
            columns: vec![column.name.clone()],
            unique: false,
        })
    }

    /// SQLite takes the primary key of an `autoincrement` column with the column.
    pub(super) fn declare_autoincrement(&self, design: &mut TableDesign) {
        let mut columns = self.columns.iter();
        let Some(found) = columns.find(|column| self.has_identity(Engine::Sqlite, column)) else {
            return;
        };
        let mut built = design.columns.iter_mut();
        if let Some(column) = built.find(|column| column.name == found.name) {
            let key = std::mem::take(&mut design.primary_key);
            let clause = sqlite::autoincrement_clause(&key.name);
            column.data_type = format!("{} {clause}", column.data_type);
        }
    }

    /// The new column that MySQL adds with its `auto_increment` and as the primary key,
    /// for the rows there are to get their numbers.
    pub(super) fn made_with_its_key(&self, before: &Self, dialect: Dialect) -> Option<ColumnId> {
        let made = self.columns.iter().find(|column| {
            dialect == Dialect::MySql
                && column.identity.is_some()
                && before.column(column.id).is_none()
                && self.is_whole_primary_key(column.id)
        });
        made.map(|column| column.id)
    }

    /// For the columns on the server by then, which have their types, keys and indexes: MySQL
    /// numbers the rows only in a column that leads one.
    pub(super) fn new_identities(&self, before: &Self, dialect: Dialect) -> Vec<TableChange> {
        let made = self.made_with_its_key(before, dialect);
        let change = |column: &DraftColumn| {
            let name = column.name.clone();
            let identity = column.identity.clone()?;
            match before.column(column.id) {
                Some(DraftColumn {
                    identity: Some(from),
                    ..
                }) => (*from != identity).then(|| TableChange::AlterIdentity {
                    name,
                    from: Box::new(from.clone()),
                    to: identity,
                }),
                Some(_) => Some(TableChange::AddIdentity { name, identity }),
                // Elsewhere a new column is added with it.
                None => (dialect == Dialect::MySql && made != Some(column.id))
                    .then_some(TableChange::AddIdentity { name, identity }),
            }
        };
        self.columns.iter().filter_map(change).collect()
    }
}

/// Whether the column is the first of a key or an index. An index that is not read whole
/// counts when it uses the column: the server knows.
fn leads_one<'d>(
    id: ColumnId,
    keys: impl IntoIterator<Item = &'d DraftKey>,
    indexes: impl IntoIterator<Item = &'d DraftIndex>,
) -> bool {
    let mut keys = keys.into_iter();
    let mut indexes = indexes.into_iter();
    keys.any(|key| key.columns.first() == Some(&id))
        || indexes.any(|index| index.columns.first() == Some(&id) || index.uses.contains(&id))
}

#[cfg(test)]
mod tests;
