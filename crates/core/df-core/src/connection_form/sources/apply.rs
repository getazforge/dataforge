//! Writing the working list to the store. Each write that succeeds is recorded at once,
//! so after a failure the editor still holds exactly what is left to write.

use super::secrets::new_secret_ref;
use super::{DataSourceEditor, Source};
use crate::connection::{
    KeptSecret, Listing, ProfileError, ProfileStore, SavedProfile, SecretKind, SourceLabel,
};

impl DataSourceEditor {
    /// Writes every change and stops at the first that fails: the ones before it are
    /// saved, the rest stay unsaved.
    ///
    /// Pass the store the editor was loaded from: it holds the session passwords.
    pub fn apply(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        // Copies first, while their originals are where they were saved; then removals
        // and renames, which free the names that what follows may take.
        self.write_copies(store)?;
        self.write_removals(store)?;
        self.write_renames(store)?;
        self.write_profiles(store)?;
        self.write_order(store)
    }

    /// Last, when every data source has the name it is listed by.
    fn write_order(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        if self.is_reordered() {
            let names: Vec<_> = self
                .sources()
                .map(|(_, saved)| saved.profile.config.name.as_str())
                .collect();
            store.set_order(&names)?;
        }
        self.stored_order = self.sources().map(|(id, _)| id).collect();
        Ok(())
    }

    fn write_copies(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        for index in 0..self.sources.len() {
            let source = &self.sources[index];
            let Some((draft, original)) = source.draft.as_ref().zip(self.original(source)) else {
                continue;
            };
            let mut name = draft.profile.config.name.clone();
            if self.holds(&name) {
                name = temporary(&name);
            }
            let reference = draft.profile.password.clone();
            let reference = reference.unwrap_or_else(new_secret_ref);
            let from = original.profile.config.name.clone();
            let copy = original.copy_as(&name, reference.clone());
            let label = store.label(&from).unwrap_or_default();

            let result = store.duplicate(&from, &name, reference);
            if result.is_ok() || landed(store, &copy) {
                self.sources[index].stored = Some(copy);
                self.sources[index].stored_label = label;
                self.sources[index].copy_of = None;
            }
            result?;
        }
        Ok(())
    }

    fn write_removals(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        while let Some((index, name)) =
            self.sources.iter().enumerate().find_map(|(index, source)| {
                let stored = source.stored.as_ref().filter(|_| source.draft.is_none())?;
                Some((index, stored.profile.config.name.clone()))
            })
        {
            match store.delete(&name) {
                // Gone already, which is what was asked for.
                Ok(()) | Err(ProfileError::NotFound(_)) => self.sources.remove(index),
                Err(error) => return Err(error),
            };
        }
        Ok(())
    }

    fn write_renames(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        loop {
            let pending: Vec<_> = self
                .sources
                .iter()
                .enumerate()
                .filter_map(|(index, source)| {
                    let stored = &source.stored.as_ref()?.profile.config.name;
                    let wanted = &source.draft.as_ref()?.profile.config.name;
                    (stored != wanted).then(|| (index, wanted.clone()))
                })
                .collect();
            let Some((first, wanted)) = pending.first() else {
                return Ok(());
            };
            match pending.iter().find(|(_, name)| !self.holds(name)) {
                Some((index, name)) => self.write_rename(store, *index, name)?,
                // They take each other's names: one steps aside.
                None => self.write_rename(store, *first, &temporary(wanted))?,
            }
        }
    }

    fn write_rename(
        &mut self,
        store: &ProfileStore,
        index: usize,
        to: &str,
    ) -> Result<(), ProfileError> {
        let Some(old) = self.sources[index].stored.clone() else {
            return Ok(());
        };
        let from = &old.profile.config.name;
        let reference = new_secret_ref();
        let renamed = old.copy_as(to, reference.clone());

        let result = store.rename(from, to, reference);
        if result.is_err() && !landed(store, &renamed) {
            return result;
        }
        let source = &mut self.sources[index];
        if let Some(draft) = &mut source.draft {
            for kind in SecretKind::ALL {
                if let (Some(new), Some(kept)) = (renamed.secret(kind), draft.secret(kind)) {
                    let storage = kept.storage;
                    draft.set_secret(kind, Some(KeptSecret { storage, ..new }));
                }
            }
        }
        source.stored = Some(renamed);
        // A rename that failed halfway left the old profile behind: it is still to remove.
        if result.is_err() && store.contains(from)? {
            self.push(Some(old), None, SourceLabel::default());
        }
        result
    }

    fn write_profiles(&mut self, store: &ProfileStore) -> Result<(), ProfileError> {
        for source in &mut self.sources {
            if source.change().is_none() {
                continue;
            }
            let Some(draft) = &source.draft else {
                continue;
            };
            let new = source.stored.is_none();
            // `save` replaces: one saved by someone else since loading must survive.
            if new && store.contains(&draft.profile.config.name)? {
                return Err(ProfileError::NameTaken(draft.profile.config.name.clone()));
            }
            let label = source.label;
            let labelled = |listing| Listing { label, ..listing };
            let result = store.save_listed(draft, source.given.clone(), labelled);
            if result.is_ok() || (new && landed(store, draft)) {
                source.stored = Some(draft.clone());
                source.stored_label = label;
            }
            result?;
            source.given.clear();
            // Saved, it keeps the mode it has.
            source.default_ssl_mode = false;
            source.copy_of = None;
        }
        Ok(())
    }

    /// The saved data source whose secrets the unwritten copy `source` takes.
    pub(super) fn original(&self, source: &Source) -> Option<&SavedProfile> {
        let id = source.copy_of?;
        self.sources
            .iter()
            .find(|other| other.id == id)?
            .stored
            .as_ref()
    }

    /// Whether a data source is saved as `name`.
    fn holds(&self, name: &str) -> bool {
        self.sources
            .iter()
            .filter_map(|source| source.stored.as_ref())
            .any(|stored| stored.profile.config.name == name)
    }
}

/// Whether `saved` reached its file although writing it failed.
fn landed(store: &ProfileStore, saved: &SavedProfile) -> bool {
    store
        .load(&saved.profile.config.name)
        .is_ok_and(|written| written == *saved)
}

/// A name to hold a profile under until the one it wants is free.
fn temporary(name: &str) -> String {
    format!("{name} ({})", new_secret_ref().id())
}
