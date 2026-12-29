//! What tells a data source apart at a glance. It lives in the profile's file, beside
//! what is needed to connect, and no session depends on it.

use serde::{Deserialize, Serialize};

use super::{ProfileError, ProfileStore, file};

/// A colour by name: which one that is belongs to the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceColor {
    Red,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Gray,
}

impl SourceColor {
    pub const ALL: [Self; 7] = [
        Self::Red,
        Self::Yellow,
        Self::Green,
        Self::Cyan,
        Self::Blue,
        Self::Purple,
        Self::Gray,
    ];
}

/// What the data source is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    Development,
    Staging,
    /// Writes are confirmed first.
    Production,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLabel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<SourceColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    /// The statements run on it are not kept in the query history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_history: bool,
}

/// What a profile's file holds that a [`SavedProfile`](super::SavedProfile) does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Listing {
    #[serde(flatten)]
    pub(crate) label: SourceLabel,
    /// Its place in the list; the ones without go last, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) position: Option<usize>,
}

impl Listing {
    pub(super) fn sort_key(&self) -> usize {
        self.position.unwrap_or(usize::MAX)
    }
}

impl ProfileStore {
    pub fn label(&self, name: &str) -> Result<SourceLabel, ProfileError> {
        let (_, listing) = file::read(&file::path(&self.directory, name))?;
        Ok(listing.label)
    }

    /// Lists the profiles in the order of `names` from now on, then any other.
    pub(crate) fn set_order(&self, names: &[&str]) -> Result<(), ProfileError> {
        for (position, name) in names.iter().enumerate() {
            let path = file::path(&self.directory, name);
            let (saved, listing) = file::read(&path)?;
            if listing.position != Some(position) {
                let position = Some(position);
                file::write(
                    &path,
                    &saved,
                    Listing {
                        position,
                        ..listing
                    },
                )?;
            }
        }
        Ok(())
    }
}
