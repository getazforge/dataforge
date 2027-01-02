//! The data sources window: the saved connection profiles, edited as a whole and written
//! when applied.

mod change;
mod choices;
mod connection_test;
mod ddl;
mod dropdowns;
mod edits;
mod form;
mod label;
mod list;
mod moving;
mod paste;
mod picker;
mod properties;
mod sections;
mod session;
mod testing;
#[cfg(test)]
pub(crate) mod tests;
mod view;

use std::path::Path;
use std::rc::Rc;

use df_core::connection::SecretKind;
use df_core::connection_form::SourceId;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::*;

use crate::backend::{SourceKey, Sources};
use crate::windows::CloseRequested;
pub use change::{SourceChange, not_saved, removal_question};
use choices::Section;
pub use choices::{STORAGES, storage_name};
use connection_test::Test;
use form::{Field, Inputs};
pub use label::{ai_access_name, color_mark, color_title, colors};
pub use picker::{EnginePicker, PICKER_WIDTH, PickerEvent};
use session::{Session, Written};

/// Apply or OK was clicked. Whoever has the window calls [`DataSourcesPanel::apply`] or
/// [`DataSourcesPanel::confirm`], once nothing is lost by it.
pub enum ApplyRequested {
    Apply,
    Confirm,
}

/// What an answer about unsaved changes leads to.
pub type Then = Rc<dyn Fn(&mut Window, &mut App)>;

/// Another data source is to be shown, and the one shown has unsaved changes. Whoever has
/// the window asks, and goes on with `discard`, or with `then` once they are written.
pub struct LeaveRequested {
    pub discard: Then,
    pub then: Then,
}

/// How writing the changes ended.
pub enum Applied {
    Written,
    /// Something could not be written, and the window says why.
    Refused,
}

/// A dropdown over a few names.
type Choice = Entity<SelectState<Vec<&'static str>>>;

pub struct DataSourcesPanel {
    /// What the app connects to, which follows what is written.
    sources: Entity<Sources>,
    /// Or why nothing can be edited or saved.
    session: Result<Session, SharedString>,
    selected: Option<SourceId>,
    section: Section,
    inputs: Inputs,
    ssl_mode: Choice,
    /// How the password is kept.
    storage: Choice,
    /// How the bastion is entered.
    ssh_auth: Choice,
    /// How the bastion's secret is kept.
    ssh_storage: Choice,
    properties: Vec<properties::Row>,
    /// The data source a DDL one is mapped to.
    mapping: ddl::MappingChoice,
    /// The selected data source's name when the inputs were filled, which it keeps
    /// while the one typed is refused.
    name_before: String,
    name_error: Option<SharedString>,
    /// Why what Host holds is not kept.
    host_error: Option<SharedString>,
    url_error: Option<SharedString>,
    /// Why the changes could not be written, or a file not chosen.
    failure: Option<SharedString>,
    /// While the changes are written, when the window takes no others.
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
                cx.subscribe_in(
                    inputs.get(field),
                    window,
                    move |this, input: &Entity<InputState>, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Change) {
                            let text = input.read(cx).value();
                            this.typed(field, &text, window, cx);
                        }
                    },
                )
            })
            .into();
        events.push(cx.subscribe(
            &ssl_mode,
            |this, _, event: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    this.choose_ssl_mode(name, cx);
                }
            },
        ));
        let storage = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        events.push(cx.subscribe_in(
            &storage,
            window,
            |this, _, event: &SelectEvent<Vec<&'static str>>, window, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    this.choose_storage(SecretKind::Password, name, window, cx);
                }
            },
        ));
        let ssh_auth = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        events.push(cx.subscribe_in(
            &ssh_auth,
            window,
            |this, _, event: &SelectEvent<Vec<&'static str>>, window, cx| {
                if let SelectEvent::Confirm(Some(_)) = event {
                    this.use_ssh(true, window, cx);
                }
            },
        ));
        let ssh_storage = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        events.push(cx.subscribe_in(
            &ssh_storage,
            window,
            |this, _, event: &SelectEvent<Vec<&'static str>>, window, cx| {
                if let (SelectEvent::Confirm(Some(name)), Some(kind)) =
                    (event, this.ssh_secret_kind(cx))
                {
                    this.choose_storage(kind, name, window, cx);
                }
            },
        ));
        let mapping = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        events.push(cx.subscribe_in(&mapping, window, Self::choose_mapping));
        let mut panel = Self {
            sources,
            session,
            selected: None,
            section: Section::General,
            inputs,
            ssl_mode,
            storage,
            ssh_auth,
            ssh_storage,
            properties: Vec::new(),
            mapping,
            name_before: String::new(),
            name_error: None,
            host_error: None,
            url_error: None,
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
        let session = self.session.as_ref();
        self.has_refused_text() || session.is_ok_and(|session| session.editor.has_unsaved_changes())
    }

    /// Whether applying would write what the window shows.
    pub fn can_apply(&self) -> bool {
        !self.has_refused_text() && self.has_unsaved_changes() && !self.is_applying()
    }

    /// Whether a field holds something that is not kept.
    fn has_refused_text(&self) -> bool {
        self.name_error.is_some()
            || self.host_error.is_some()
            || self.url_error.is_some()
            || SecretKind::ALL
                .into_iter()
                .any(|kind| self.lacks_secret(kind))
            || self.refused_property().is_some()
    }

    /// Whether a secret of that kind is to be kept that nobody gave.
    fn lacks_secret(&self, kind: SecretKind) -> bool {
        let session = self.session.as_ref().ok();
        session
            .zip(self.selected)
            .is_some_and(|(session, shown)| session.editor.lacks_secret(shown, kind))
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

    /// Writes every change, off the UI thread: the keychain may take its time, or wait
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
        written.show(&session.store, &self.sources, cx);
        session.editor = written.editor;
        session.forget_written();
        // A secret that is still to write stays in its field.
        let unwritten = self.selected.is_some_and(|selected| {
            let changes = session.editor.changes();
            changes.iter().any(|change| change.id == selected)
        });
        let secrets = SecretKind::ALL.map(|kind| self.inputs.get(Field::of_secret(kind)).clone());
        let typed = secrets.each_ref().map(|input| input.read(cx).value());
        self.select(self.selected, window, cx);
        if unwritten {
            for (input, typed) in secrets.iter().zip(typed) {
                input.update(cx, |input, cx| input.set_value(typed, window, cx));
            }
        }
        self.failure = written.applied.err().map(Into::into);
        cx.emit(match self.failure {
            None => Applied::Written,
            Some(_) => Applied::Refused,
        });
    }

    /// Applies and closes the window, which stays if something cannot be written.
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
        self.select_kept(window, cx);
    }

    /// Shows what is left of the data source shown, or the first one.
    fn select_kept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.inputs.show(saved.as_ref(), window, cx);
        self.show_kept_secrets(window, cx);
        self.show_properties(profile.map(|profile| &profile.config), window, cx);
        if let Some(saved) = &saved {
            self.show_choices(saved, window, cx);
            self.show_ssh_choices(saved, window, cx);
            self.show_mapping(saved, window, cx);
        }
        self.name_before = profile.map(|p| p.config.name.clone()).unwrap_or_default();
        self.name_error = None;
        self.host_error = None;
        self.url_error = None;
        self.forget_outcome();
        self.picker = None;
        cx.notify();
    }
}
