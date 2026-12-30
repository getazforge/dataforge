//! The editing session behind the data sources dialog: a working copy of the saved
//! profiles that reaches the [`ProfileStore`] only when applied.

mod apply;
mod edit;
#[cfg(test)]
mod tests;

use std::fmt;

use forge_secrets::Secret;

use crate::connection::{ProfileError, ProfileStore, SavedProfile, SourceLabel};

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

#[derive(Clone)]
struct Source {
    id: SourceId,
    /// As the store has it; `None` until first written.
    stored: Option<SavedProfile>,
    /// As edited; `None` once removed.
    draft: Option<SavedProfile>,
    /// As the store has it.
    stored_label: SourceLabel,
    label: SourceLabel,
    /// Given and not yet applied. Never written anywhere but to the store.
    password: Option<Secret>,
    /// Its SSL mode is the default for its host, as nobody has picked one.
    default_ssl_mode: bool,
    /// The saved data source whose password this unwritten copy takes.
    copy_of: Option<SourceId>,
}

impl Source {
    fn change(&self) -> Option<Change> {
        let (kind, profile) = match (&self.stored, &self.draft) {
            (None, Some(draft)) => (ChangeKind::Added, draft),
            (Some(stored), None) => (ChangeKind::Removed, stored),
            (Some(stored), Some(draft))
                if stored != draft
                    || self.stored_label != self.label
                    || self.password.is_some() =>
            {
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

#[derive(Clone)]
pub struct DataSourceEditor {
    /// As listed.
    sources: Vec<Source>,
    /// The order the store lists its data sources in.
    stored_order: Vec<SourceId>,
    ids: u64,
}

impl fmt::Debug for DataSourceEditor {
    // What differs from the saved profiles, which are read from their files.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataSourceEditor")
            .field("changes", &self.changes())
            .finish_non_exhaustive()
    }
}

impl DataSourceEditor {
    /// The saved profiles, as the store lists them, with nothing changed.
    pub fn load(store: &ProfileStore) -> Result<Self, ProfileError> {
        let mut editor = Self {
            sources: Vec::new(),
            stored_order: Vec::new(),
            ids: 0,
        };
        for (saved, label) in store.load_listed()? {
            let id = editor.push(Some(saved.clone()), Some(saved), label);
            editor.stored_order.push(id);
        }
        Ok(editor)
    }

    /// The list as edited: new data sources go last until they are moved.
    pub fn sources(&self) -> impl Iterator<Item = (SourceId, &SavedProfile)> {
        self.sources
            .iter()
            .filter_map(|source| Some((source.id, source.draft.as_ref()?)))
    }

    pub fn get(&self, id: SourceId) -> Option<&SavedProfile> {
        self.sources()
            .find_map(|(other, saved)| (other == id).then_some(saved))
    }

    pub fn label(&self, id: SourceId) -> Option<SourceLabel> {
        let source = self.sources.iter().find(|source| source.id == id)?;
        Some(source.label)
    }

    /// The names the store has the data sources under.
    pub fn stored_names(&self) -> impl Iterator<Item = (SourceId, &str)> {
        self.sources.iter().filter_map(|source| {
            let stored = source.stored.as_ref()?;
            Some((source.id, stored.profile.config.name.as_str()))
        })
    }

    /// The data sources applying would write; moving one changes none.
    pub fn changes(&self) -> Vec<Change> {
        self.sources.iter().filter_map(Source::change).collect()
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.is_reordered() || self.sources.iter().any(|source| source.change().is_some())
    }

    /// Whether the list is in another order than the store would give it.
    fn is_reordered(&self) -> bool {
        // In the order they were made, so the added ones that nobody moved are in place.
        let place = |id: SourceId| {
            let stored = self.stored_order.iter().position(|other| *other == id);
            (stored.unwrap_or(usize::MAX), id.0)
        };
        !self.sources().map(|(id, _)| place(id)).is_sorted()
    }

    /// Goes back to what the store holds.
    pub fn discard(&mut self) {
        self.sources.retain(|source| source.stored.is_some());
        for source in &mut self.sources {
            source.draft = source.stored.clone();
            source.label = source.stored_label;
            source.password = None;
            source.default_ssl_mode = false;
            source.copy_of = None;
        }
        let order = &self.stored_order;
        let place = |id| order.iter().position(|other| *other == id);
        self.sources
            .sort_by_key(|source| place(source.id).unwrap_or(usize::MAX));
    }

    /// `label` is the stored one of a stored data source.
    fn push(
        &mut self,
        stored: Option<SavedProfile>,
        draft: Option<SavedProfile>,
        label: SourceLabel,
    ) -> SourceId {
        self.ids += 1;
        let id = SourceId(self.ids);
        self.sources.push(Source {
            id,
            stored_label: stored.as_ref().map(|_| label).unwrap_or_default(),
            label,
            stored,
            draft,
            password: None,
            default_ssl_mode: false,
            copy_of: None,
        });
        id
    }
}
