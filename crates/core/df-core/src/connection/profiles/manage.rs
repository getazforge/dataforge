//! Delete, rename and duplicate: what the connections list does with a saved profile.

use df_driver_api::ConnectionConfig;
use forge_secrets::{Secret, SecretRef};

use super::{
    AiAccess, GivenSecrets, Listing, PasswordStorage, ProfileError, ProfileStore, SavedProfile,
    SecretKind, file,
};
use crate::connection::is_same_server;

impl SavedProfile {
    /// The same profile as `name`. Its password gets `reference`, and the bastion's secret
    /// one of its own made from it.
    pub(crate) fn copy_as(&self, name: &str, reference: SecretRef) -> Self {
        let mut copy = self.clone();
        copy.profile.config.name = name.to_owned();
        if let Some(secret) = copy
            .profile
            .ssh
            .as_mut()
            .and_then(|ssh| ssh.secret.as_mut())
        {
            secret.reference = SecretRef::new(format!("{}-ssh", reference.id()));
        }
        copy.profile.password = copy.profile.password.map(|_| reference);
        copy
    }
}

impl ProfileStore {
    /// Forgets the profile's secrets and removes its file.
    pub fn delete(&self, name: &str) -> Result<(), ProfileError> {
        let (saved, _) = self.existing(name)?;
        // The secrets go first: a crash in between leaves a profile that can be deleted
        // again, never a secret that no profile points to.
        for kind in SecretKind::ALL {
            if let Some(kept) = saved.secret(kind) {
                self.forget(&kept.reference)?;
            }
        }
        file::remove(&file::path(&self.directory, name))?;
        self.retarget_mappings(name, None)
    }

    /// Keeps the DDL data sources from mapping to a data source under a name it left.
    fn retarget_mappings(&self, name: &str, new_name: Option<&str>) -> Result<(), ProfileError> {
        for path in file::list(&self.directory)? {
            // A file that cannot be read is not ours to rewrite.
            let Ok((mut saved, listing)) = file::read(&path) else {
                continue;
            };
            let changed = saved.profile.ddl.as_mut();
            if changed.is_some_and(|ddl| ddl.retarget(name, new_name)) {
                file::write(&path, &saved, listing)?;
            }
        }
        Ok(())
    }

    /// Has the profile's secret of that kind kept as `storage` says:
    /// [`PasswordStorage::Never`] removes the one stored. A `secret` given replaces the one
    /// remembered. The other secrets stay.
    pub fn set_storage(
        &self,
        name: &str,
        kind: SecretKind,
        storage: PasswordStorage,
        secret: Option<Secret>,
    ) -> Result<(), ProfileError> {
        let (mut saved, _) = self.existing(name)?;
        saved.set_storage(kind, storage);
        let given = secret.map(|secret| (kind, secret));
        self.save_listed(&saved, given.into_iter().collect(), |listing| listing)
    }

    /// Moves the profile and its secrets to `new_name`, under `new_reference`, as
    /// [`SavedProfile::copy_as`] says.
    ///
    /// The reference changes so that no two files ever share one: if the old file
    /// outlives a crash, deleting it leaves the renamed profile's secrets alone.
    pub fn rename(
        &self,
        name: &str,
        new_name: &str,
        new_reference: SecretRef,
    ) -> Result<(), ProfileError> {
        self.copy(name, new_name, new_reference, |_, listing| listing)?;
        // Before the old name goes, which would take its mappings with it.
        self.retarget_mappings(name, Some(new_name))?;
        self.delete(name)
    }

    /// Writes `edited` over the profile called `name`, which takes the name `edited` has.
    /// Its secrets stay where they are, neither read nor written, so `edited` keeps the
    /// storage modes and the references.
    pub(crate) fn rewrite(&self, name: &str, edited: &SavedProfile) -> Result<(), ProfileError> {
        let (_, listing) = self.existing(name)?;
        let new_name = &edited.profile.config.name;
        let path = file::path(&self.directory, new_name);
        if new_name == name {
            return file::write(&path, edited, listing);
        }
        if self.contains(new_name)? {
            return Err(ProfileError::NameTaken(new_name.clone()));
        }
        // The old file goes last: a crash in between leaves both, and loses neither.
        file::write(&path, edited, listing)?;
        self.retarget_mappings(name, Some(new_name))?;
        file::remove(&file::path(&self.directory, name))
    }

    /// Trusts the certificate `pem` for the profile, as long as it still connects to the
    /// `server` that presented it. Only for the user's own answer.
    pub fn trust_certificate(
        &self,
        name: &str,
        server: &ConnectionConfig,
        pem: &str,
    ) -> Result<(), ProfileError> {
        let (mut saved, _) = self.existing(name)?;
        let config = &mut saved.profile.config;
        if !is_same_server(config, server) {
            return Err(ProfileError::ServerChanged(name.to_owned()));
        }
        config.trusted_certificate = Some(pem.to_owned());
        self.rewrite(name, &saved)
    }

    /// Saves a copy of the profile as `new_name`. The copy of a profile that uses a
    /// password keeps it under `new_reference`, which no other profile may hold, and
    /// gets the one remembered for the original, if any; so does the bastion's secret. It is
    /// listed among the new ones, and no AI assistant may use it yet.
    pub fn duplicate(
        &self,
        name: &str,
        new_name: &str,
        new_reference: SecretRef,
    ) -> Result<(), ProfileError> {
        self.copy(name, new_name, new_reference, |copy, listing| {
            copy.ai_access = AiAccess::Off;
            Listing {
                position: None,
                ..listing
            }
        })
    }

    /// Saves the copy with what `adjust` makes of it and of the original's label and place.
    fn copy(
        &self,
        name: &str,
        new_name: &str,
        new_reference: SecretRef,
        adjust: impl FnOnce(&mut SavedProfile, Listing) -> Listing,
    ) -> Result<(), ProfileError> {
        let (original, listed) = self.existing(name)?;
        if self.contains(new_name)? {
            return Err(ProfileError::NameTaken(new_name.to_owned()));
        }
        let mut copy = original.copy_as(new_name, new_reference);
        let mut secrets = GivenSecrets::new();
        for kind in SecretKind::ALL {
            let Some(kept) = original.secret(kind) else {
                continue;
            };
            if copy
                .secret(kind)
                .is_some_and(|new| new.reference == kept.reference)
            {
                return Err(ProfileError::SharedSecretReference(name.to_owned()));
            }
            if let Some(secret) = self.remembered(&kept.reference)? {
                secrets.insert(kind, secret);
            }
        }
        let listing = adjust(&mut copy, listed);
        self.save_listed(&copy, secrets, |_| listing)
    }

    /// Whether a profile is saved as `name`, readable or not.
    pub(crate) fn contains(&self, name: &str) -> Result<bool, ProfileError> {
        file::exists(&file::path(&self.directory, name))
    }

    fn existing(&self, name: &str) -> Result<(SavedProfile, Listing), ProfileError> {
        if !self.contains(name)? {
            return Err(ProfileError::NotFound(name.to_owned()));
        }
        file::read(&file::path(&self.directory, name))
    }
}
