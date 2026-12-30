//! The data sources tab: the saved connection profiles, edited as a whole and written
//! when applied.

mod choices;
mod connection_test;
mod ddl;
mod edits;
mod form;
mod label;
mod list;
mod paste;
mod picker;
mod properties;
mod sections;
#[cfg(test)]
pub(crate) mod tests;
mod view;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use df_core::connection::{BundledDriver, ProfileStore, SavedProfile};
use df_core::connection_form::{DataSourceEditor, SourceId};
use forge_secrets::Secret;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::*;

use crate::backend::{SourceKey, Sources};
use crate::source_label;
use choices::{Section, ssl_mode_name, ssl_modes};
use connection_test::Test;
use form::{Field, Inputs};
pub use label::ai_access_name;
pub use picker::{EnginePicker, PICKER_WIDTH, PickerEvent};
pub use view::PANEL_NAME;

/// The close button of the tab was clicked.
pub struct CloseRequested;

/// Apply or OK was clicked. Whoever has the tab calls [`DataSourcesPanel::apply`] or
/// [`DataSourcesPanel::confirm`], once nothing is lost by it.
pub enum ApplyRequested {
    Apply,
    Confirm,
}

/// How writing the changes ended.
pub enum Applied {
    Written,
    /// Something could not be written, and the tab says why.
    Refused,
}

/// The saved profiles and the working copy of them.
struct Session {
    store: Arc<ProfileStore>,
    /// Where the keys of the bastions are kept.
    known_hosts: PathBuf,
    editor: DataSourceEditor,
    /// The passwords the editor holds and does not give back, for testing with them.
    typed_passwords: Vec<(SourceId, Secret)>,
    /// The unsaved copies, with the data source each takes its password from.
    copies: Vec<(SourceId, SavedProfile)>,
}

/// A dropdown over a few names.
type Choice = Entity<SelectState<Vec<&'static str>>>;

impl Session {
    fn load(config_dir: &Path, store: Arc<ProfileStore>) -> Result<Self, SharedString> {
        let editor = DataSourceEditor::load(&store).map_err(|error| error.to_string())?;
        Ok(Self {
            store,
            known_hosts: config_dir.join("known_hosts"),
            editor,
            typed_passwords: Vec::new(),
            copies: Vec::new(),
        })
    }

    /// Lets go of the passwords that are written, or dropped.
    fn forget_written(&mut self) {
        let unwritten: Vec<_> = self.editor.changes().iter().map(|c| c.id).collect();
        self.typed_passwords
            .retain(|(id, _)| unwritten.contains(id));
        self.copies.retain(|(id, _)| unwritten.contains(id));
    }
}

/// What came of writing the changes.
struct Written {
    /// As writing left it.
    editor: DataSourceEditor,
    /// The names that were changed, as they were and as they are, also when something
    /// else failed.
    renamed: Vec<(String, String)>,
    applied: Result<(), String>,
}

impl Written {
    fn new(mut editor: DataSourceEditor, store: &ProfileStore) -> Self {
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
}

pub struct DataSourcesPanel {
    /// Its tab is the one its group shows.
    shown: bool,
    /// What the app connects to, which follows what is written.
    sources: Entity<Sources>,
    /// Or why nothing can be edited or saved.
    session: Result<Session, SharedString>,
    selected: Option<SourceId>,
    section: Section,
    inputs: Inputs,
    ssl_mode: Choice,
    properties: Vec<properties::Row>,
    /// The data source a DDL one is mapped to.
    mapping: ddl::MappingChoice,
    /// The selected data source's name when the inputs were filled, which it keeps
    /// while the one typed is refused.
    name_before: String,
    name_error: Option<SharedString>,
    /// Why what Host holds is not kept.
    host_error: Option<SharedString>,
    /// Why the changes could not be written, or a file not chosen.
    failure: Option<SharedString>,
    /// While the changes are written, when the tab takes no others.
    applying: Option<Task<()>>,
    test: Option<Test>,
    /// The engine picker, while adding.
    picker: Option<(Entity<EnginePicker>, Subscription)>,
    focus_handle: FocusHandle,
    _form_events: Vec<Subscription>,
}

impl DataSourcesPanel {
    pub fn new(
        config_dir: Option<&Path>,
        sources: Entity<Sources>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = sources.read(cx).store().cloned();
        let session = match config_dir.zip(store) {
            Some((config_dir, store)) => Session::load(config_dir, store),
            None => Err("No configuration folder: can't save".into()),
        };
        let inputs = Inputs::new(window, cx);
        let ssl_mode = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let mut events: Vec<_> = Field::ALL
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
        events.push(on_choice(&ssl_mode, Self::choose_ssl_mode, cx));
        let mapping = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        events.push(cx.subscribe_in(&mapping, window, Self::choose_mapping));
        let mut panel = Self {
            shown: false,
            sources,
            session,
            selected: None,
            section: Section::General,
            inputs,
            ssl_mode,
            properties: Vec::new(),
            mapping,
            name_before: String::new(),
            name_error: None,
            host_error: None,
            failure: None,
            applying: None,
            test: None,
            picker: None,
            focus_handle: cx.focus_handle(),
            _form_events: events,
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
        !self.has_refused_text() && self.has_unsaved_changes() && !self.is_applying()
    }

    /// Whether a field holds something that is not kept.
    fn has_refused_text(&self) -> bool {
        self.name_error.is_some() || self.host_error.is_some() || self.refused_property().is_some()
    }

    /// Whether the changes are being written.
    pub fn is_applying(&self) -> bool {
        self.applying.is_some()
    }

    /// The sources whose sessions end when the changes are applied.
    pub fn ended_by_applying(&self, cx: &App) -> Vec<SourceKey> {
        let Ok(session) = &self.session else {
            return Vec::new();
        };
        let (editor, sources) = (&session.editor, self.sources.read(cx));
        let stored = editor.stored_names();
        stored
            .filter_map(|(id, name)| sources.ended_by(name, editor.get(id)))
            .collect()
    }

    /// Writes every change, out of the window's way: the keychain may take its time, or wait
    /// for the user to unlock it. [`Applied`] says how it ended.
    pub fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(session), None) = (&self.session, &self.applying) else {
            return;
        };
        let (editor, store) = (session.editor.clone(), session.store.clone());
        let written = cx.background_spawn(async move { Written::new(editor, &store) });
        self.failure = None;
        self.applying = Some(cx.spawn_in(window, async move |this, cx| {
            let written = written.await;
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| {
                this.applying = None;
                this.written(written, window, cx);
            });
        }));
        cx.notify();
    }

    /// Takes the editor back as writing left it. What could not be written stays unsaved,
    /// and why shows.
    fn written(&mut self, written: Written, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &mut self.session else {
            return;
        };
        session.editor = written.editor;
        // Also when something failed: the rest is written.
        source_label::reload(&session.store, cx);
        self.sources
            .update(cx, |sources, cx| sources.reload(&written.renamed, cx));
        session.forget_written();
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
        self.failure = written.applied.err().map(Into::into);
        cx.emit(match self.failure {
            None => Applied::Written,
            Some(_) => Applied::Refused,
        });
    }

    /// Applies and closes the tab, which comes back if something could not be written.
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unsaved_changes() {
            self.apply(window, cx);
        }
        cx.emit(CloseRequested);
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &mut self.session else {
            return;
        };
        session.editor.discard();
        session.forget_written();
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
        self.selected = id;
        let saved = self.shown_source().cloned();
        let profile = saved.as_ref().map(|saved| &saved.profile);
        self.inputs.show(profile, window, cx);
        self.show_properties(profile.map(|profile| &profile.config), window, cx);
        if let Some(saved) = &saved {
            self.show_choices(saved, window, cx);
            self.show_mapping(saved, window, cx);
        }
        self.name_before = profile.map(|p| p.config.name.clone()).unwrap_or_default();
        self.name_error = None;
        self.host_error = None;
        self.forget_outcome();
        self.picker = None;
        cx.notify();
    }

    /// Sets the dropdowns, and leaves a section the engine does not have.
    fn show_choices(&mut self, saved: &SavedProfile, window: &mut Window, cx: &mut Context<Self>) {
        let config = &saved.profile.config;
        if !Section::of(config.engine).contains(&self.section) {
            self.section = Section::General;
        }
        let mode = ssl_mode_name(&config.ssl_mode);
        choose(&self.ssl_mode, ssl_modes(config.engine), mode, window, cx);
    }

    /// Shows the data source saved as `name`, unless it is to be removed.
    pub fn edit_saved(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &self.session else {
            return;
        };
        let mut names = session.editor.stored_names();
        let saved = names.find_map(|(id, stored)| (stored == name).then_some(id));
        drop(names);
        let saved = saved.filter(|id| session.editor.get(*id).is_some());
        if saved.is_some() && saved != self.selected {
            self.select(saved, window, cx);
        }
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
        self.added(id, window, cx);
    }

    /// Adds a DDL data source, selects it and asks for its name.
    fn create_ddl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &mut self.session else {
            return;
        };
        let id = session.editor.create_ddl();
        self.added(id, window, cx);
    }

    fn added(&mut self, id: SourceId, window: &mut Window, cx: &mut Context<Self>) {
        self.section = Section::General;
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
        let Some(original) = session.editor.get(id).cloned() else {
            return;
        };
        if let Ok(copy) = session.editor.duplicate(id) {
            let typed = session.typed_passwords.iter().find(|(of, _)| *of == id);
            let typed = typed.map(|(_, password)| (copy, password.clone()));
            session.typed_passwords.extend(typed);
            // The copy of an unsaved copy takes the password of the same original.
            let from = session.copies.iter().find(|(of, _)| *of == id);
            let from = from.map_or(original, |(_, original)| original.clone());
            session.copies.push((copy, from));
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

/// Runs `chosen` with the name picked in `choice`.
fn on_choice(
    choice: &Choice,
    chosen: fn(&mut DataSourcesPanel, &str, &mut Context<DataSourcesPanel>),
    cx: &mut Context<DataSourcesPanel>,
) -> Subscription {
    cx.subscribe(choice, move |this, _, event, cx| {
        let SelectEvent::Confirm(name) = event;
        if let Some(name) = name {
            chosen(this, name, cx);
        }
    })
}

/// Fills `choice` and shows `name` in it.
fn choose(
    choice: &Choice,
    names: Vec<&'static str>,
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    choice.update(cx, |choice, cx| {
        choice.set_items(names, window, cx);
        choice.set_selected_value(&name, window, cx);
    });
}
