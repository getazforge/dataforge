//! What the user does to the data source shown: typing, choosing, testing.

use df_core::connection::{AiAccess, SavedProfile, SecretKind, SourceLabel};
use df_core::connection_form::{SourceId, check_host};
use df_driver_api::SslMode;
use forge_secrets::Secret;
use gpui_kit::*;

use super::DataSourcesPanel;
use super::choices::ssl_mode;
use super::connection_test::{self, Request, Test, Tested};
use super::form::{Field, address, set_field, set_root_cert, take_address};
use crate::settings_page::StorageChanged;

impl DataSourcesPanel {
    pub(super) fn typed(
        &mut self,
        field: Field,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = field.secret() {
            self.typed_secret(kind, text);
            return cx.notify();
        }
        match field {
            Field::Name => self.typed_name(text),
            Field::Host => self.typed_host(text, window, cx),
            Field::Url => self.typed_url(text, window, cx),
            _ => self.edit(|saved| set_field(&mut saved.profile, field, text)),
        }
        if matches!(field, Field::Port | Field::Database | Field::User) {
            self.show_url(window, cx);
        }
        cx.notify();
    }

    fn typed_name(&mut self, name: &str) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let renamed = session.editor.rename(id, name);
        self.name_error = renamed.err().map(|error| error.to_string().into());
        if self.name_error.is_some() {
            // Not the last name typed on the way to the refused one. No other data
            // source has this one, so it is not refused.
            let _ = session.editor.rename(id, &self.name_before);
        }
        self.forget_outcome();
    }

    fn typed_host(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let refused = check_host(text).err();
        self.host_error = refused.map(|error| error.to_string().into());
        if self.host_error.is_none() {
            self.edit(|saved| set_field(&mut saved.profile, Field::Host, text));
            self.show_url(window, cx);
            // The SSL mode may follow the host.
            if let Some(saved) = self.shown_source().cloned() {
                self.show_choices(&saved, window, cx);
            }
        }
    }

    /// The other fields follow a URL that can be read.
    fn typed_url(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.shown_source() else {
            return;
        };
        let mut form = address(&saved.profile.config);
        if let Err(error) = form.set_url(text) {
            self.url_error = Some(error.to_string().into());
            return self.forget_outcome();
        }
        self.url_error = None;
        self.edit(|saved| take_address(&mut saved.profile.config, form.fields()));
        self.show_address(window, cx);
    }

    /// Fills the fields that say where the data source connects, but its URL.
    pub(super) fn show_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.host_error = None;
        if let Some(saved) = self.shown_source().cloned() {
            self.inputs.show_address(&saved.profile, window, cx);
            self.show_choices(&saved, window, cx);
        }
    }

    /// Writes the URL again, over one that could not be read.
    pub(super) fn show_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.url_error = None;
        if let Some(saved) = self.shown_source() {
            self.inputs.show_url(&saved.profile, window, cx);
        }
    }

    pub(super) fn typed_secret(&mut self, kind: SecretKind, text: &str) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let secrets = &mut session.typed_secrets;
        secrets.retain(|(other, of, _)| (*other, *of) != (id, kind));
        // The data source is in the list, so neither is refused. An empty field leaves
        // the saved secret as it is.
        let _ = if text.is_empty() {
            session.editor.unset_secret(id, kind)
        } else {
            let secret = Secret::new(text.to_owned());
            secrets.push((id, kind, secret.clone()));
            session.editor.set_secret(id, kind, secret)
        };
        self.forget_outcome();
    }

    /// Makes `change` to the data source shown, except to its name.
    pub(super) fn edit(&mut self, change: impl FnOnce(&mut SavedProfile)) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let Some(mut saved) = session.editor.get(id).cloned() else {
            return;
        };
        change(&mut saved);
        // The name is the one it already has, so the edit is not refused.
        let _ = session.editor.edit(id, saved);
        self.forget_outcome();
    }

    /// Drops what the footer says of the data source as it was before an edit.
    pub(super) fn forget_outcome(&mut self) {
        self.failure = None;
        self.test = None;
    }

    pub(super) fn choose_ssl_mode(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut mode = ssl_mode(name);
        set_root_cert(&mut mode, &self.inputs.text(Field::RootCert, cx));
        self.set_ssl_mode(Some(mode));
        cx.notify();
    }

    /// `None` is the default for the host.
    pub(super) fn set_ssl_mode(&mut self, mode: Option<SslMode>) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        // The data source is in the list, so it is not refused.
        let _ = session.editor.set_ssl_mode(id, mode);
        self.forget_outcome();
    }

    /// Takes a storage mode the settings have written.
    pub fn storage_changed(
        &mut self,
        changed: &StorageChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(session) = &mut self.session {
            let storage = changed.storage;
            session.editor.storage_written(&changed.source, storage);
        }
        if let Some(saved) = self.shown_source().cloned() {
            self.show_choices(&saved, window, cx);
            self.show_kept_secrets(window, cx);
        }
    }

    pub(super) fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.edit(|saved| saved.profile.config.read_only = on);
        cx.notify();
    }

    pub(super) fn set_ai_access(&mut self, access: AiAccess, cx: &mut Context<Self>) {
        self.edit(|saved| saved.ai_access = access);
        cx.notify();
    }

    /// Turns the tunnel on with what its fields say, or off, which leaves them filled. A bastion
    /// it already has keeps its file of known hosts.
    pub(super) fn use_ssh(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.ssh_secret_kind(cx);
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let bastion = session
            .editor
            .get(id)
            .and_then(|of| of.profile.ssh.as_ref());
        let known_hosts = bastion.map_or(&session.known_hosts, |ssh| &ssh.server.known_hosts);
        let server = on.then(|| self.inputs.ssh(kind, known_hosts, cx));
        // The data source is in the list, so it is not refused.
        let _ = session.editor.set_ssh(id, server);
        self.forget_outcome();
        if let Some(kind) = kind.filter(|_| on) {
            let typed = self.inputs.text(Field::of_secret(kind), cx);
            if !typed.is_empty() {
                self.typed_secret(kind, &typed);
            }
        }
        if let Some(saved) = self.shown_source().cloned().filter(|_| on) {
            self.show_ssh_choices(&saved, window, cx);
            self.show_kept_secrets(window, cx);
        }
        cx.notify();
    }

    /// Asks for the file of `field` with the system's dialog.
    pub(super) fn browse(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let asked_for = self.selected;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(paths))) => match paths.first().map(|path| path.to_str()) {
                    Some(Some(path)) => Ok(path.to_owned()),
                    Some(None) => Err("The path is not valid Unicode".to_owned()),
                    None => return,
                },
                Ok(Err(error)) => Err(error.to_string()),
                Ok(Ok(None)) | Err(_) => return,
            };
            // The window may be gone, or show another data source.
            let _ = this.update_in(cx, |this, window, cx| {
                if this.selected == asked_for {
                    this.chose_file(field, path, window, cx);
                }
            });
        })
        .detach();
    }

    fn chose_file(
        &mut self,
        field: Field,
        path: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match path {
            Ok(path) => {
                self.inputs.get(field).update(cx, |input, cx| {
                    input.set_value(path.clone(), window, cx);
                });
                self.typed(field, &path, window, cx);
            }
            Err(error) => {
                self.failure = Some(error.into());
                cx.notify();
            }
        }
    }

    /// Connects with what the form says, applied or not, and shows how it went.
    pub(super) fn start_test(&mut self, tested: Tested, cx: &mut Context<Self>) {
        let Some(request) = self.selected.and_then(|id| self.request(id)) else {
            return;
        };
        self.failure = None;
        let result = connection_test::start(request, tested);
        let task = cx.spawn(async move |this, cx| {
            let test = match result.await {
                Ok(result) => Test::of(tested, result),
                Err(_) => Test::Failed("The test stopped".into()),
            };
            // An edit drops this task, so what it says is of the data source shown.
            let _ = this.update(cx, |this, cx| {
                this.test = Some(test);
                cx.notify();
            });
        });
        self.test = Some(Test::Running(tested, task));
        cx.notify();
    }

    pub(super) fn stop_test(&mut self, cx: &mut Context<Self>) {
        self.test = None;
        cx.notify();
    }

    pub(super) fn request(&self, id: SourceId) -> Option<Request> {
        let session = self.session.as_ref().ok()?;
        let saved = session.editor.get(id)?.clone();
        let typed = session.typed_secrets.iter();
        let mut copies = session.copies.iter();
        let original = copies.find_map(|(copy, original)| (*copy == id).then_some(original));
        Some(Request {
            typed: typed
                .filter(|(other, ..)| *other == id)
                .map(|(_, kind, secret)| (*kind, secret.clone()))
                .collect(),
            secrets_of: original.unwrap_or(&saved).clone(),
            saved,
            store: session.store.clone(),
        })
    }

    /// Keeps the bastion's key, then tries the same again.
    pub(super) fn trust_host(&mut self, cx: &mut Context<Self>) {
        let Some(Test::UnknownHost(tested, key)) = self.test.take() else {
            return;
        };
        match key.accept() {
            Ok(()) => self.start_test(tested, cx),
            Err(error) => self.test = Some(Test::Failed(error.to_string().into())),
        }
        cx.notify();
    }

    pub(super) fn shown_source(&self) -> Option<&SavedProfile> {
        self.session.as_ref().ok()?.editor.get(self.selected?)
    }

    pub(super) fn shown_label(&self) -> SourceLabel {
        let session = self.session.as_ref().ok();
        session
            .zip(self.selected)
            .and_then(|(session, id)| session.editor.label(id))
            .unwrap_or_default()
    }
}
