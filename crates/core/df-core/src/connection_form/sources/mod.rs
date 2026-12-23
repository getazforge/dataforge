//! The editing session behind the data sources dialog: a working copy of the saved
//! profiles that reaches the [`ProfileStore`] only when applied.

mod apply;
mod edit;
#[cfg(test)]
mod tests;

use std::fmt;

use forge_secrets::Secret;

use crate::connection::{ProfileError, ProfileStore, SavedProfile};

pub use edit::EditError;

/// A data source of one [`DataSourceEditor`], the same through renames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
}

/// A data source that applying would write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub id: SourceId,
    pub kind: ChangeKind,
    /// The name in the list; of a removed data source, the saved one.
    pub name: String,
}

struct Source {
    id: SourceId,
    /// As the store has it; `None` until first written.
    stored: Option<SavedProfile>,
    /// As edited; `None` once removed.
    draft: Option<SavedProfile>,
    /// Given and not yet applied. Never written anywhere but to the store.
    password: Option<Secret>,
    /// The saved data source whose password this unwritten copy takes.
    copy_of: Option<SourceId>,
}

impl Source {
    fn change(&self) -> Option<Change> {
        let (kind, profile) = match (&self.stored, &self.draft) {
            (None, Some(draft)) => (ChangeKind::Added, draft),
            (Some(stored), None) => (ChangeKind::Removed, stored),
            (Some(stored), Some(draft)) if stored != draft || self.password.is_some() => {
                (ChangeKind::Changed, draft)
            }
            _ => return None,
        };
        Some(Change {
            id: self.id,
            kind,
            name: profile.profile.config.name.clone(),
        })
    }
}

pub struct DataSourceEditor {
    sources: Vec<Source>,
    ids: u64,
}

impl fmt::Debug for DataSourceEditor {
    // Passwords stay out: a `Secret` prints its value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataSourceEditor")
            .field("changes", &self.changes())
            .finish_non_exhaustive()
    }
}

impl DataSourceEditor {
    /// The saved profiles, by name, with nothing changed.
    pub fn load(store: &ProfileStore) -> Result<Self, ProfileError> {
        let mut editor = Self {
            sources: Vec::new(),
            ids: 0,
        };
        for saved in store.load_all()? {
            editor.push(Some(saved.clone()), Some(saved));
        }
        Ok(editor)
    }

    /// The list as edited: saved data sources by name, then the added ones.
    pub fn sources(&self) -> impl Iterator<Item = (SourceId, &SavedProfile)> {
        self.sources
            .iter()
            .filter_map(|source| Some((source.id, source.draft.as_ref()?)))
    }

    pub fn get(&self, id: SourceId) -> Option<&SavedProfile> {
        self.sources()
            .find_map(|(other, saved)| (other == id).then_some(saved))
    }

    pub fn changes(&self) -> Vec<Change> {
        self.sources.iter().filter_map(Source::change).collect()
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.sources.iter().any(|source| source.change().is_some())
    }

    /// Goes back to what the store holds.
    pub fn discard(&mut self) {
        self.sources.retain(|source| source.stored.is_some());
        for source in &mut self.sources {
            source.draft = source.stored.clone();
            source.password = None;
            source.copy_of = None;
        }
    }

    fn push(&mut self, stored: Option<SavedProfile>, draft: Option<SavedProfile>) -> SourceId {
        self.ids += 1;
        let id = SourceId(self.ids);
        self.sources.push(Source {
            id,
            stored,
            draft,
            password: None,
            copy_of: None,
        });
        id
    }
}
