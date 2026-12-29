//! The page of the passwords: whether each data source's is kept in the OS keychain or
//! not at all.

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileError, ProfileStore, SavedProfile};
use forge_secrets::{Secret, SecretStore};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex};
use gpui_kit::*;

use super::{PASSWORDS, SettingsPanel, StorageChanged};
use crate::backend::profile_store;
use crate::dialog::{DialogBody, open_dialog};
use crate::engine_icon::engine_icon;
use crate::form_layout::{group, line, row};
use crate::layouts::prompt::{PromptView, Submitted};
use crate::password_prompt;

pub(super) struct Passwords {
    /// `None` without a configuration folder, where there is no data source either.
    store: Option<ProfileStore>,
    /// The data sources that use a password, or why they cannot be read.
    sources: Result<Vec<SavedProfile>, SharedString>,
    /// Listens to the dialog that confirms a removal.
    confirming: Option<Subscription>,
}

impl Passwords {
    pub fn new(config_dir: Option<&Path>, secrets: Arc<dyn SecretStore>) -> Self {
        let mut passwords = Self {
            store: config_dir.map(|folder| profile_store(folder, secrets)),
            sources: Ok(Vec::new()),
            confirming: None,
        };
        passwords.load();
        passwords
    }

    /// Reads the data sources again: they are added and changed in a tab of their own.
    pub fn load(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        let used = |saved: &SavedProfile| saved.profile.password.is_some();
        self.sources = store
            .load_all()
            .map(|sources| sources.into_iter().filter(used).collect())
            .map_err(|error| error.to_string().into());
    }
}

impl SettingsPanel {
    fn set_storage(
        &mut self,
        source: &str,
        storage: PasswordStorage,
        password: Option<Secret>,
        cx: &mut Context<Self>,
    ) -> Result<(), ProfileError> {
        let Some(store) = &self.passwords.store else {
            return Ok(());
        };
        let set = store.set_storage(source, storage, password);
        // Also after a failure: the profile may have been written before it.
        self.passwords.load();
        if set.is_ok() {
            cx.emit(StorageChanged {
                source: source.to_owned(),
                storage,
            });
        }
        cx.notify();
        set
    }

    /// Stops storing the password, once the user agrees to lose the one stored.
    fn stop_storing(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = format!("The stored password of {source} will be removed.");
        let view = cx.new(|_| PromptView::confirm(question, "Remove"));
        let dialog = open_dialog("Do not store password".into(), &view, window, cx);
        self.passwords.confirming = Some(cx.subscribe_in(
            &view,
            window,
            move |this, view, _: &Submitted, window, cx| match this.set_storage(
                &source,
                PasswordStorage::Never,
                None,
                cx,
            ) {
                Ok(()) => window.close_dialog_by_id(dialog, cx),
                Err(error) => view.update(cx, |view, cx| view.failed(error.to_string(), cx)),
            },
        ));
    }

    /// Stores the password the user gives: none is known until then.
    fn start_storing(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = SharedString::from(source.clone());
        let this = cx.weak_entity();
        let answer = move |password: Option<Secret>, _: &mut Window, cx: &mut App| {
            let Some(password) = password else {
                return;
            };
            // The tab may be closed by now.
            let _ = this.update(cx, |this, cx| {
                let stored =
                    this.set_storage(&source, PasswordStorage::Keychain, Some(password), cx);
                this.error = stored
                    .err()
                    .map(|error| (PASSWORDS, error.to_string().into()));
            });
        };
        password_prompt::ask(name, "Save", answer, window, cx);
    }

    pub(super) fn passwords_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (sources, unread) = match &self.passwords.sources {
            Ok(sources) => (sources.as_slice(), None),
            Err(error) => (&[][..], Some(error)),
        };
        let error = unread.or(self.error_of(PASSWORDS)).cloned();
        let error = error.map(|error| line("settings-error", error).text_color(theme.danger));
        let none = (sources.is_empty() && error.is_none()).then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child("No stored passwords")
        });
        let rows = sources.iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(position, saved)| self.source_row(position, saved, cx))
            .collect();
        group(PASSWORDS, cx)
            .p_3()
            .children(rows)
            .children(none)
            .children(error)
            .into_any_element()
    }

    fn source_row(
        &self,
        position: usize,
        saved: &SavedProfile,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let config = &saved.profile.config;
        let storage = saved.storage;
        let choice = |id: &'static str, label: &'static str, of: PasswordStorage| {
            Radio::new((id, position))
                .label(label)
                .checked(storage == of)
        };
        let (keep, stop) = (config.name.clone(), config.name.clone());
        h_flex()
            .gap_1p5()
            .child(engine_icon(config.engine, cx))
            .child(
                row(config.name.clone()).child(
                    h_flex()
                        .gap_4()
                        .child(
                            choice("password-keychain", "Keychain", PasswordStorage::Keychain)
                                .on_change(cx.listener(move |this, _, window, cx| {
                                    if storage != PasswordStorage::Keychain {
                                        this.start_storing(keep.clone(), window, cx);
                                    }
                                })),
                        )
                        .child(
                            choice("password-never", "Do not store", PasswordStorage::Never)
                                .on_change(cx.listener(move |this, _, window, cx| {
                                    if storage != PasswordStorage::Never {
                                        this.stop_storing(stop.clone(), window, cx);
                                    }
                                })),
                        ),
                ),
            )
    }
}
