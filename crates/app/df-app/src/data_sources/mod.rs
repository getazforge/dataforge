//! The data sources tab: the saved connection profiles, edited as a whole and written
//! when applied.

mod form;
mod picker;
#[cfg(test)]
pub(crate) mod tests;
mod view;

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{BundledDriver, ProfileStore};
use df_core::connection_form::{DataSourceEditor, SourceId};
use forge_secrets::{Secret, SecretStore};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::backend::profile_store;
use form::{Field, Inputs, set_field};
use picker::{EnginePicker, PickerEvent};
pub use view::PANEL_NAME;

/// The close button of the tab was clicked.
pub struct CloseRequested;

/// The saved profiles and the working copy of them.
struct Session {
    store: ProfileStore,
    editor: DataSourceEditor,
}

impl Session {
    fn load(config_dir: &Path, secrets: Arc<dyn SecretStore>) -> Result<Self, SharedString> {
        let store = profile_store(config_dir, secrets);
        let editor = DataSourceEditor::load(&store).map_err(|error| error.to_string())?;
        Ok(Self { store, editor })
    }
}

pub struct DataSourcesPanel {
    /// Its tab is the one its group shows.
    shown: bool,
    /// Or why nothing can be edited or saved.
    session: Result<Session, SharedString>,
    selected: Option<SourceId>,
    inputs: Inputs,
    /// The selected data source's name when the inputs were filled, which it keeps
    /// while the one typed is refused.
    name_before: String,
    name_error: Option<SharedString>,
    apply_error: Option<SharedString>,
    /// The engine picker, while adding.
    picker: Option<(Entity<EnginePicker>, Subscription)>,
    focus_handle: FocusHandle,
    _input_events: Vec<Subscription>,
}

impl DataSourcesPanel {
    pub fn new(
        config_dir: Option<&Path>,
        secrets: Arc<dyn SecretStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = match config_dir {
            Some(config_dir) => Session::load(config_dir, secrets),
            None => Err("No configuration folder: can't save".into()),
        };
        let inputs = Inputs::new(window, cx);
        let input_events = Field::ALL
            .map(|field| {
                cx.subscribe(
                    inputs.get(field),
                    move |this, input: Entity<InputState>, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let text = input.read(cx).value();
                            this.typed(field, &text, cx);
                        }
                    },
                )
            })
            .into();
        let mut panel = Self {
            shown: false,
            session,
            selected: None,
            inputs,
            name_before: String::new(),
            name_error: None,
            apply_error: None,
            picker: None,
            focus_handle: cx.focus_handle(),
            _input_events: input_events,
        };
        let first = panel.ids().first().copied();
        panel.select(first, window, cx);
        panel
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.session
            .as_ref()
            .is_ok_and(|session| session.editor.has_unsaved_changes())
    }

    /// Whether applying would write what the tab shows.
    pub fn can_apply(&self) -> bool {
        self.name_error.is_none() && self.has_unsaved_changes()
    }

    /// Writes every change. What could not be written stays unsaved, and why shows.
    pub fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Ok(session) = &mut self.session else {
            return false;
        };
        let applied = session.editor.apply(&session.store);
        // A password that is still to write stays in its field.
        let unwritten = self.selected.filter(|selected| {
            let changes = session.editor.changes();
            changes.iter().any(|change| change.id == *selected)
        });
        let password = self.inputs.get(Field::Password);
        let typed = unwritten.map(|_| password.read(cx).value());
        self.select(self.selected, window, cx);
        if let Some(typed) = typed {
            self.inputs
                .get(Field::Password)
                .update(cx, |input, cx| input.set_value(typed, window, cx));
        }
        self.apply_error = applied.err().map(|error| error.to_string().into());
        self.apply_error.is_none()
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &mut self.session else {
            return;
        };
        session.editor.discard();
        let ids = self.ids();
        let kept = self.selected.filter(|selected| ids.contains(selected));
        self.select(kept.or_else(|| ids.first().copied()), window, cx);
    }

    /// The data sources as listed.
    fn ids(&self) -> Vec<SourceId> {
        self.session
            .as_ref()
            .map(|session| session.editor.sources().map(|(id, _)| id).collect())
            .unwrap_or_default()
    }

    /// Shows `id` in the form, which leaves the picker.
    fn select(&mut self, id: Option<SourceId>, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.session.as_ref().ok().and_then(|session| {
            let saved = session.editor.get(id?)?;
            Some(&saved.profile.config)
        });
        self.inputs.show(config, window, cx);
        self.name_before = config.map(|config| config.name.clone()).unwrap_or_default();
        self.selected = id;
        self.name_error = None;
        self.apply_error = None;
        self.picker = None;
        cx.notify();
    }

    fn typed(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let editor = &mut session.editor;
        let Some(mut saved) = editor.get(id).cloned() else {
            return;
        };
        self.apply_error = None;
        if field == Field::Name {
            let renamed = if text.trim().is_empty() {
                Err("Name required".to_owned())
            } else {
                editor.rename(id, text).map_err(|error| error.to_string())
            };
            self.name_error = renamed.err().map(SharedString::from);
            if self.name_error.is_some() {
                // Not the last name typed on the way to the refused one. No other data
                // source has this one, so it is not refused.
                let _ = editor.rename(id, &self.name_before);
            }
        } else if field == Field::Password {
            // The data source is in the list, so neither is refused. An empty field
            // leaves the saved password as it is.
            let _ = if text.is_empty() {
                editor.unset_password(id)
            } else {
                editor.set_password(id, Secret::new(text.to_owned()))
            };
        } else {
            set_field(&mut saved.profile.config, field, text);
            // The name is the one it already has, so the edit is not refused.
            let _ = editor.edit(id, saved);
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.new(|cx| EnginePicker::new(window, cx));
        let events = cx.subscribe_in(&picker, window, Self::picked);
        picker.focus_handle(cx).focus(window, cx);
        self.picker = Some((picker, events));
        cx.notify();
    }

    fn picked(
        &mut self,
        _: &Entity<EnginePicker>,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Picked(driver) => self.create(*driver, window, cx),
            PickerEvent::Dismiss => {
                self.picker = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        }
    }

    /// Adds a data source of `driver`'s engine, selects it and asks for its name.
    pub fn create(&mut self, driver: BundledDriver, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &mut self.session else {
            return;
        };
        let id = session.editor.create(driver);
        self.select(Some(id), window, cx);
        self.inputs
            .get(Field::Name)
            .focus_handle(cx)
            .focus(window, cx);
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        if let Ok(copy) = session.editor.duplicate(id) {
            self.select(Some(copy), window, cx);
        }
    }

    /// Removes the selected data source and selects the one that takes its place.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let position = self.ids().iter().position(|id| Some(*id) == self.selected);
        let (Ok(session), Some(id), Some(position)) = (&mut self.session, self.selected, position)
        else {
            return;
        };
        if session.editor.delete(id).is_ok() {
            let ids = self.ids();
            let next = ids.get(position).or_else(|| ids.last()).copied();
            self.select(next, window, cx);
        }
    }
}
