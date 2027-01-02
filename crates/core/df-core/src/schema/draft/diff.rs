//! How a table of the server differs from the draft of it: what is new, changed or gone
//! in the tree, and the changes that make the server's table the draft's.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::mysql;

use super::script::declared;
use super::{ColumnId, Part, TableDraft};
use super::{DraftCheck, DraftColumn, DraftForeignKey, DraftIndex, DraftKey, OnServer};
use crate::schema::{TableChange, dialect};

/// How a part of the draft stands against the server's table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// As on the server, or of a table that is not there yet.
    #[default]
    Unchanged,
    New,
    Changed,
}

/// A part that can be told apart from the others of its list, whatever it holds.
trait Item: Clone + PartialEq {
    fn same_one(&self, other: &Self) -> bool;
}

impl Item for DraftColumn {
    fn same_one(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

fn same_name(a: &Option<OnServer>, b: &Option<OnServer>) -> bool {
    a.as_ref()
        .zip(b.as_ref())
        .is_some_and(|(a, b)| a.name == b.name)
}

macro_rules! named_on_the_server {
    ($($item:ty),*) => {$(
        impl Item for $item {
            fn same_one(&self, other: &Self) -> bool {
                same_name(&self.server, &other.server)
            }
        }
    )*};
}
named_on_the_server!(DraftKey, DraftForeignKey, DraftIndex, DraftCheck);

fn status_of<T: Item>(item: &T, before: &[T]) -> Status {
    match before.iter().find(|old| old.same_one(item)) {
        Some(old) if old == item => Status::Unchanged,
        Some(_) => Status::Changed,
        None => Status::New,
    }
}

/// The positions in `before` of those that are not in `now`.
fn gone<T: Item>(before: &[T], now: &[T]) -> Vec<usize> {
    let gone = |old: &T| !now.iter().any(|item| item.same_one(old));
    let found = before.iter().enumerate().filter(|(_, old)| gone(old));
    found.map(|(at, _)| at).collect()
}

/// Those of `from` that are not in `other` as they are: removed and changed ones, or with
/// the lists the other way round, new and changed ones.
fn not_in<'a, T: PartialEq>(from: &'a [T], other: &'a [T]) -> impl Iterator<Item = &'a T> {
    from.iter().filter(|item| !other.contains(item))
}

fn put_back<T: Item>(list: &mut Vec<T>, before: &[T], at: usize) {
    if let Some(old) = before.get(at)
        && !list.iter().any(|item| item.same_one(old))
    {
        list.insert(at.min(list.len()), old.clone());
    }
}

impl TableDraft {
    /// The table as it was read, for one of the server.
    pub fn original(&self) -> Option<&Self> {
        self.loaded.as_ref().map(|loaded| &loaded.draft)
    }

    pub(super) fn original_column(&self, id: ColumnId) -> Option<&DraftColumn> {
        self.original()?.column(id)
    }

    /// The server's primary key, when no key of the draft is it any more.
    pub(super) fn dropped_primary_key(&self) -> Option<&DraftKey> {
        let old = self.original()?.keys.iter().find(|key| key.primary)?;
        let kept = self.keys.iter().any(|key| key.same_one(old));
        (!kept).then_some(old)
    }

    pub fn status(&self, part: Part, position: usize) -> Status {
        let Some(before) = self.original() else {
            return Status::Unchanged;
        };
        fn at<T: Item>(now: &[T], before: &[T], position: usize) -> Status {
            now.get(position)
                .map_or(Status::Unchanged, |item| status_of(item, before))
        }
        match part {
            Part::Column => at(&self.columns, &before.columns, position),
            Part::Key => at(&self.keys, &before.keys, position),
            Part::ForeignKey => at(&self.foreign_keys, &before.foreign_keys, position),
            Part::Index => at(&self.indexes, &before.indexes, position),
            Part::Check => at(&self.checks, &before.checks, position),
        }
    }

    /// The positions in [`Self::original`] of the parts of this kind that were removed.
    pub fn removed(&self, part: Part) -> Vec<usize> {
        let Some(before) = self.original() else {
            return Vec::new();
        };
        match part {
            Part::Column => gone(&before.columns, &self.columns),
            Part::Key => gone(&before.keys, &self.keys),
            Part::ForeignKey => gone(&before.foreign_keys, &self.foreign_keys),
            Part::Index => gone(&before.indexes, &self.indexes),
            Part::Check => gone(&before.checks, &self.checks),
        }
    }

    /// Puts back a removed part, `at` being its position in [`Self::original`]. A column
    /// goes back into the keys and indexes it was taken out of.
    pub fn restore(&mut self, part: Part, at: usize) {
        let Some(loaded) = self.loaded.clone() else {
            return;
        };
        let before = &loaded.draft;
        match part {
            Part::Column => {
                let present = self.ids_present(before);
                put_back(&mut self.columns, &before.columns, at);
                self.take_back_column(before, &present);
            }
            Part::Key => {
                put_back(&mut self.keys, &before.keys, at);
                // There is one primary key: the one put back wins.
                if let Some(at) = self
                    .keys
                    .iter()
                    .position(|key| before.keys.iter().any(|old| old.primary && old == key))
                {
                    self.set_primary_key(at, true);
                }
            }
            Part::ForeignKey => put_back(&mut self.foreign_keys, &before.foreign_keys, at),
            Part::Index => put_back(&mut self.indexes, &before.indexes, at),
            Part::Check => put_back(&mut self.checks, &before.checks, at),
        }
    }

    fn ids_present(&self, before: &Self) -> Vec<ColumnId> {
        let columns = before.columns.iter().map(|column| column.id);
        columns.filter(|&id| self.column(id).is_some()).collect()
    }

    /// Gives back their columns to the keys and indexes that only lost the one just put
    /// back: `present` are the server's columns the draft had before.
    fn take_back_column(&mut self, before: &Self, present: &[ColumnId]) {
        let now = self.ids_present(before);
        for key in &mut self.keys {
            if let Some(old) = before.keys.iter().find(|old| old.same_one(key)) {
                take_back(&mut key.columns, &old.columns, present, &now, |&id| {
                    Some(id)
                });
            }
        }
        for key in &mut self.foreign_keys {
            if let Some(old) = before.foreign_keys.iter().find(|old| old.same_one(key)) {
                take_back(&mut key.pairs, &old.pairs, present, &now, |pair| {
                    pair.column
                });
            }
        }
        for index in &mut self.indexes {
            if let Some(old) = before.indexes.iter().find(|old| old.same_one(index)) {
                take_back(&mut index.columns, &old.columns, present, &now, |&id| {
                    Some(id)
                });
            }
        }
    }

    /// The changes that make the server's table the draft's, in an order the server can
    /// run: what leans on a column goes before the column does, and comes after it.
    /// Comments and the table's name are not among them, and `engine` may refuse some.
    pub fn changes(&self, engine: Engine) -> Vec<TableChange> {
        let (Some(before), Ok(dialect)) = (self.original(), dialect::of(engine)) else {
            return Vec::new();
        };
        let name = |server: &Option<OnServer>| {
            server
                .as_ref()
                .map(|server| server.name.clone())
                .unwrap_or_default()
        };
        let mut changes: Vec<TableChange> = Vec::new();

        let mut old_keys = before.keys.clone();
        let mut old_foreign_keys = before.foreign_keys.clone();
        let mut named = take_names(&mut old_keys, &self.keys, |key| &mut key.name);
        // MySQL cannot rename a foreign key: it is made again.
        if dialect != Dialect::MySql {
            let now = &self.foreign_keys;
            named.extend(take_names(&mut old_foreign_keys, now, |key| &mut key.name));
        }

        let old = not_in(&old_foreign_keys, &self.foreign_keys);
        changes.extend(old.map(|key| TableChange::DropForeignKey {
            name: name(&key.server),
        }));
        changes.extend(self.dropped_identities(before, dialect));
        let spare = self.spare_index(before, &old_keys, dialect);
        changes.extend(spare.clone().map(TableChange::AddIndex));
        let old = not_in(&before.indexes, &self.indexes);
        changes.extend(old.map(|index| TableChange::DropIndex {
            name: name(&index.server),
        }));
        changes.extend(not_in(&old_keys, &self.keys).map(|key| {
            let name = name(&key.server);
            match key.primary {
                true => TableChange::DropPrimaryKey { name },
                false => TableChange::DropUnique { name },
            }
        }));
        let old = not_in(&before.checks, &self.checks);
        changes.extend(old.map(|check| TableChange::DropCheck {
            name: name(&check.server),
        }));

        let renamed = renames(&named).into_iter();
        changes.extend(renamed.map(|(name, new_name)| TableChange::RenameKey {
            name,
            new_name: new_name.trim().to_owned(),
        }));

        let gone = gone(&before.columns, &self.columns);
        changes.extend(gone.iter().map(|&at| TableChange::DropColumn {
            name: before.columns[at].name.clone(),
        }));
        let kept: Vec<(&DraftColumn, &DraftColumn)> = self
            .columns
            .iter()
            .filter_map(|now| Some((before.column(now.id)?, now)))
            .collect();
        let names: Vec<_> = kept
            .iter()
            .map(|(old, new)| (old.name.clone(), new.name.clone()))
            .collect();
        let renamed = renames(&names).into_iter();
        changes
            .extend(renamed.map(|(name, new_name)| TableChange::RenameColumn { name, new_name }));
        let keyed = self.made_with_its_key(before, dialect);
        for column in &self.columns {
            if before.column(column.id).is_none() && !self.is_unused(column) {
                let added = match dialect {
                    _ if keyed == Some(column.id) => {
                        mysql::primary_key_column(declared(column, dialect))
                    }
                    // It takes its identity later: see `new_identities`.
                    Dialect::MySql => {
                        let plain = DraftColumn {
                            identity: None,
                            ..column.clone()
                        };
                        declared(&plain, dialect)
                    }
                    _ => declared(column, dialect),
                };
                changes.push(TableChange::AddColumn(added));
            }
        }
        for (old, new) in kept {
            changes.extend(altered(old, new));
        }

        let new = not_in(&self.keys, &old_keys).filter(|key| !key.primary || keyed.is_none());
        changes.extend(new.map(|key| {
            let built = self.built_key(key);
            match key.primary {
                true => TableChange::AddPrimaryKey(built),
                false => TableChange::AddUnique(built),
            }
        }));
        let new = not_in(&self.indexes, &before.indexes);
        changes.extend(new.map(|index| TableChange::AddIndex(self.built_index(index))));
        changes.extend(spare.map(|index| TableChange::DropIndex { name: index.name }));
        changes.extend(self.new_identities(before, dialect));
        let new = not_in(&self.checks, &before.checks);
        changes.extend(new.map(|check| TableChange::AddCheck {
            expression: check.expression.clone(),
        }));
        let new = not_in(&self.foreign_keys, &old_foreign_keys);
        changes.extend(new.map(|key| TableChange::AddForeignKey(self.built_foreign_key(key))));
        changes
    }
}

/// Gives those of `before` that only have another name now that name, and returns every
/// old name with the new one.
fn take_names<T: Item>(
    before: &mut [T],
    now: &[T],
    name: impl Fn(&mut T) -> &mut String,
) -> Vec<(String, String)> {
    let mut names = Vec::new();
    for old in before {
        let Some(new) = now.iter().find(|new| new.same_one(old)) else {
            continue;
        };
        let new_name = name(&mut new.clone()).clone();
        let mut renamed = old.clone();
        let old_name = std::mem::replace(name(&mut renamed), new_name.clone());
        // One without a name is made again, for the server to make its name up.
        let blank = old_name.is_empty() || new_name.trim().is_empty();
        if renamed == *new && !blank {
            *old = renamed;
            names.push((old_name, new_name));
        }
    }
    names
}

/// Gives back to `columns` those of `old` that are in `now`, when it only lost the ones
/// that are not in `present`.
fn take_back<T: Clone + PartialEq>(
    columns: &mut Vec<T>,
    old: &[T],
    present: &[ColumnId],
    now: &[ColumnId],
    id: impl Fn(&T) -> Option<ColumnId>,
) {
    let of = |ids: &[ColumnId]| -> Vec<T> {
        let there = |column: &&T| id(column).is_some_and(|id| ids.contains(&id));
        old.iter().filter(there).cloned().collect()
    };
    if *columns == of(present) {
        *columns = of(now);
    }
}

/// The renames, of old names to new ones, each to a name that is free by then. Names that
/// swap go through one that nothing has.
fn renames(names: &[(String, String)]) -> Vec<(String, String)> {
    let mut left: Vec<(String, String)> = names
        .iter()
        .filter(|(old, new)| old != new)
        .cloned()
        .collect();
    let mut renames = Vec::new();
    while !left.is_empty() {
        let free = |name: &str| !left.iter().any(|(old, _)| old == name);
        let (name, new_name) = match left.iter().position(|(_, new)| free(new)) {
            Some(at) => left.remove(at),
            None => {
                let mut spare = format!("{}_old", left[0].0);
                while names
                    .iter()
                    .any(|(old, new)| *old == spare || *new == spare)
                {
                    spare.push('_');
                }
                let name = std::mem::replace(&mut left[0].0, spare.clone());
                (name, spare)
            }
        };
        renames.push((name, new_name));
    }
    renames
}

/// What changed in a column besides its name. A default goes before the type changes,
/// and a new one comes after it.
fn altered(old: &DraftColumn, new: &DraftColumn) -> Vec<TableChange> {
    let name = || new.name.clone();
    let default = new.default.trim();
    let defaulted = default != old.default.trim() && !new.fixed_default;
    let drop = (defaulted && default.is_empty()).then(|| TableChange::DropDefault { name: name() });
    let retype = (new.data_type != old.data_type).then(|| TableChange::RetypeColumn {
        name: name(),
        data_type: new.data_type.clone(),
    });
    let set = (defaulted && !default.is_empty()).then(|| TableChange::SetDefault {
        name: name(),
        expression: default.to_owned(),
    });
    let null = (new.not_null != old.not_null).then(|| match new.not_null {
        true => TableChange::SetNotNull { name: name() },
        false => TableChange::DropNotNull { name: name() },
    });
    [drop, retype, set, null].into_iter().flatten().collect()
}
