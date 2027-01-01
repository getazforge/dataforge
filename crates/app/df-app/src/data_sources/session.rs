//! The working copy of the saved profiles, and writing it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use df_core::connection::{ProfileStore, SavedProfile, SecretKind};
use df_core::connection_form::{DataSourceEditor, SourceId};
use forge_secrets::Secret;
use gpui_kit::{App, Entity, SharedString};

use crate::backend::Sources;
use crate::source_label;

/// The saved profiles and the working copy of them.
pub struct Session {
    pub store: Arc<ProfileStore>,
    /// Where the keys of the bastions are kept.
    pub known_hosts: PathBuf,
    pub editor: DataSourceEditor,
    /// The secrets the editor holds and does not give back, for testing with them.
    pub typed_secrets: Vec<(SourceId, SecretKind, Secret)>,
    /// The unsaved copies, with the data source each takes its secrets from.
    pub copies: Vec<(SourceId, SavedProfile)>,
}

impl Session {
    pub fn load(config_dir: &Path, store: Arc<ProfileStore>) -> Result<Self, SharedString> {
        let editor = DataSourceEditor::load(&store).map_err(|error| error.to_string())?;
        Ok(Self {
            store,
            known_hosts: config_dir.join("known_hosts"),
            editor,
            typed_secrets: Vec::new(),
            copies: Vec::new(),
        })
    }

    /// Lets go of the secrets that are written, or dropped.
    pub fn forget_written(&mut self) {
        let unwritten: Vec<_> = self.editor.changes().iter().map(|c| c.id).collect();
        self.typed_secrets.retain(|(id, ..)| unwritten.contains(id));
        self.copies.retain(|(id, _)| unwritten.contains(id));
    }
}

/// What came of writing the changes.
pub struct Written {
    /// As writing left it.
    pub editor: DataSourceEditor,
    /// The names that were changed, as they were and as they are, also when something
    /// else failed.
    pub renamed: Vec<(String, String)>,
    pub applied: Result<(), String>,
}

impl Written {
    pub fn new(mut editor: DataSourceEditor, store: &ProfileStore) -> Self {
        let names = |editor: &DataSourceEditor| -> Vec<_> {
            let names = editor.stored_names();
            names.map(|(id, name)| (id, name.to_owned())).collect()
        };
        let before = names(&editor);
        let applied = editor.apply(store).map_err(|error| error.to_string());
        let after = names(&editor);
        let renamed = before.into_iter().filter_map(|(id, from)| {
            let (_, to) = after.iter().find(|(other, _)| *other == id)?;
            (from != *to).then(|| (from, to.clone()))
        });
        Self {
            renamed: renamed.collect(),
            editor,
            applied,
        }
    }

    /// Has the app follow what is saved now, also when something failed: the rest is
    /// written.
    pub fn show(&self, store: &ProfileStore, sources: &Entity<Sources>, cx: &mut App) {
        source_label::reload(store, cx);
        sources.update(cx, |sources, cx| sources.reload(&self.renamed, cx));
    }
}
