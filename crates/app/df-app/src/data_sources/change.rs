//! A change of one saved data source that is written at once, chosen outside the window.

use df_core::connection::{ProfileStore, SourceColor};
use df_core::connection_form::{DataSourceEditor, EditError, SourceId};
use gpui_kit::*;

use super::DataSourcesPanel;
use super::session::Written;
use crate::backend::Sources;
use crate::notifications::{Level, Notice, notify};

const NO_STORE: &str = "No configuration folder: can't save";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceChange {
    Rename(String),
    Duplicate,
    Color(Option<SourceColor>),
    Remove,
}

impl SourceChange {
    /// Makes it in `editor` to the data source saved as `name`.
    fn make(&self, editor: &mut DataSourceEditor, name: &str) -> Result<(), EditError> {
        let id = saved_as(editor, name).ok_or(EditError::UnknownSource)?;
        match self {
            Self::Rename(to) => editor.rename(id, to),
            Self::Duplicate => editor.duplicate(id).map(drop),
            Self::Color(color) => {
                let mut label = editor.label(id).unwrap_or_default();
                label.color = *color;
                editor.set_label(id, label)
            }
            Self::Remove => editor.delete(id),
        }
    }

    /// The saved data sources with the change made, and nothing written.
    fn edited(&self, name: &str, store: &ProfileStore) -> Result<DataSourceEditor, String> {
        let mut editor = DataSourceEditor::load(store).map_err(|error| error.to_string())?;
        self.make(&mut editor, name)
            .map_err(|error| error.to_string())?;
        Ok(editor)
    }

    /// Why it would be refused, if so.
    pub fn check(&self, name: &str, sources: &Sources) -> Result<(), String> {
        let store = sources.store().ok_or(NO_STORE)?;
        self.edited(name, store).map(drop)
    }

    /// Writes it without the window, off the UI thread as the window does.
    pub fn write(
        self,
        name: String,
        sources: Entity<Sources>,
        cx: &mut App,
    ) -> Task<Result<(), String>> {
        let Some(store) = sources.read(cx).store().cloned() else {
            return Task::ready(Err(NO_STORE.to_owned()));
        };
        let written = cx.background_spawn({
            let store = store.clone();
            async move {
                let editor = self.edited(&name, &store)?;
                Ok::<_, String>(Written::new(editor, &store))
            }
        });
        cx.spawn(async move |cx| {
            let written = written.await?;
            cx.update(|cx| written.show(&store, &sources, cx));
            written.applied
        })
    }
}

/// What to ask before removing the data source saved as `name`.
pub fn removal_question(name: &str, sources: &Sources) -> Result<String, String> {
    let store = sources.store().ok_or(NO_STORE)?;
    let editor = DataSourceEditor::load(store).map_err(|error| error.to_string())?;
    let mapped = saved_as(&editor, name).and_then(|id| editor.removal_confirmation(id));
    Ok(mapped.unwrap_or_else(|| format!("Delete {name}?")))
}

/// Says why a change was not written, where no form does.
pub fn not_saved(error: String, cx: &mut App) {
    notify(
        Notice::new(Level::Error, "Data source not saved").detail(error),
        cx,
    );
}

/// The data source saved as `name`, unless it is to be removed.
pub(super) fn saved_as(editor: &DataSourceEditor, name: &str) -> Option<SourceId> {
    let mut names = editor.stored_names();
    let saved = names.find_map(|(id, stored)| (stored == name).then_some(id));
    saved.filter(|id| editor.get(*id).is_some())
}

impl DataSourcesPanel {
    /// Makes `change` to the data source saved as `name` and writes it. Nothing else may be
    /// unsaved, as that would be written too.
    pub fn change_saved(
        &mut self,
        name: &str,
        change: &SourceChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let session = self.session.as_mut().map_err(|why| why.to_string())?;
        change
            .make(&mut session.editor, name)
            .map_err(|error| error.to_string())?;
        self.select_kept(window, cx);
        self.apply(window, cx);
        Ok(())
    }
}
