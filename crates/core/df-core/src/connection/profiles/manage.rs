//! Delete, rename and duplicate: what the connections list does with a saved profile.

use forge_secrets::SecretRef;

use super::{ProfileError, ProfileStore, SavedProfile, file};

impl ProfileStore {
    /// Forgets the profile's password and removes its file.
    pub fn delete(&self, name: &str) -> Result<(), ProfileError> {
        let saved = self.existing(name)?;
        // The password goes first: a crash in between leaves a profile that can be
        // deleted again, never a password that no profile points to.
        if let Some(reference) = &saved.profile.password {
            self.forget(reference)?;
        }
        file::remove(&file::path(&self.directory, name))
    }

    /// Moves the profile and its password to `new_name`, under `new_reference`.
    ///
    /// The reference changes so that no two files ever share one: if the old file
    /// outlives a crash, deleting it leaves the renamed profile's password alone.
    pub fn rename(
        &self,
        name: &str,
        new_name: &str,
        new_reference: SecretRef,
    ) -> Result<(), ProfileError> {
        self.duplicate(name, new_name, new_reference)?;
        self.delete(name)
    }

    /// Saves a copy of the profile as `new_name`. The copy of a profile that uses a
    /// password keeps it under `new_reference`, which no other profile may hold, and
    /// gets the one remembered for the original, if any.
    pub fn duplicate(
        &self,
        name: &str,
        new_name: &str,
        new_reference: SecretRef,
    ) -> Result<(), ProfileError> {
        let mut copy = self.existing(name)?;
        if file::exists(&file::path(&self.directory, new_name))? {
            return Err(ProfileError::NameTaken(new_name.to_owned()));
        }
        let password = match &copy.profile.password {
            Some(reference) if *reference == new_reference => {
                return Err(ProfileError::SharedSecretReference(name.to_owned()));
            }
            Some(reference) => self.remembered(reference)?,
            None => None,
        };
        copy.profile.config.name = new_name.to_owned();
        copy.profile.password = copy.profile.password.map(|_| new_reference);
        self.save(&copy, password)
    }

    fn existing(&self, name: &str) -> Result<SavedProfile, ProfileError> {
        if !file::exists(&file::path(&self.directory, name))? {
            return Err(ProfileError::NotFound(name.to_owned()));
        }
        self.load(name)
    }
}
