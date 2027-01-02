//! The page of the passwords: whether each data source's, and its bastion's password or
//! passphrase, is kept in the OS keychain, in memory until the app closes, or not at all.

use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileError, ProfileStore, SavedProfile, SecretKind};
use forge_secrets::Secret;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex};
use gpui_kit::*;

use super::{PASSWORDS, SettingsPanel, StorageChanged};
use crate::data_sources::{STORAGES, storage_name};
use crate::dialog::{DialogBody, open_dialog};
use crate::engine_icon::engine_icon;
use crate::form_layout::{group, line, row};
use crate::layouts::prompt::{PromptView, Submitted};
use crate::password_prompt;

/// Wide enough for the longest title of a [`SecretKind`].
const KIND_WIDTH: Pixels = px(104.);

pub(super) struct Passwords {
    /// `None` without a configuration folder, where there is no data source either.
    store: Option<Arc<ProfileStore>>,
    /// The data sources, or why they cannot be read.
    sources: Result<Vec<SavedProfile>, SharedString>,
    /// Listens to the dialog that confirms a removal.
    confirming: Option<Subscription>,
}

impl Passwords {
    pub fn new(store: Option<Arc<ProfileStore>>) -> Self {
        let mut passwords = Self {
            store,
            sources: Ok(Vec::new()),
            confirming: None,
        };
        passwords.load();
        passwords
    }

    /// Reads the data sources again: they are added and changed in a window of their own.
    pub fn load(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        self.sources = store.load_all().map_err(|error| error.to_string().into());
    }
}

impl SettingsPanel {
    fn set_storage(
        &mut self,
        source: &str,
        kind: SecretKind,
        storage: PasswordStorage,
        secret: Option<Secret>,
        cx: &mut Context<Self>,
    ) -> Result<(), ProfileError> {
        let Some(store) = &self.passwords.store else {
            return Ok(());
        };
        let set = store.set_storage(source, kind, storage, secret);
        // Also after a failure: the profile may have been written before it.
        self.passwords.load();
        if set.is_ok() {
            cx.emit(StorageChanged {
                source: source.to_owned(),
                kind,
                storage,
            });
        }
        cx.notify();
        set
    }

    /// [`Self::set_storage`], showing on the page why it failed.
    fn try_storage(
        &mut self,
        source: &str,
        kind: SecretKind,
        storage: PasswordStorage,
        secret: Option<Secret>,
        cx: &mut Context<Self>,
    ) {
        let set = self.set_storage(source, kind, storage, secret, cx);
        self.error = set.err().map(|error| (PASSWORDS, error.to_string().into()));
    }

    /// Stops storing the secret, for `storage` from then on, once the user agrees to lose the one stored.
    fn stop_storing(
        &mut self,
        source: String,
        kind: SecretKind,
        storage: PasswordStorage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = format!("The stored {kind} of {source} will be removed.");
        let view = cx.new(|_| PromptView::confirm(question, "Remove"));
        let title = format!("Remove stored {kind}");
        let dialog = open_dialog(title.into(), &view, window, cx);
        self.passwords.confirming = Some(cx.subscribe_in(
            &view,
            window,
            move |this, view, _: &Submitted, window, cx| {
                match this.set_storage(&source, kind, storage, None, cx) {
                    Ok(()) => window.close_dialog_by_id(dialog, cx),
                    Err(error) => view.update(cx, |view, cx| view.failed(error.to_string(), cx)),
                }
            },
        ));
    }

    /// Stores the secret the user gives: none is known until then.
    fn start_storing(
        &mut self,
        source: String,
        kind: SecretKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = SharedString::from(source.clone());
        let this = cx.weak_entity();
        let answer = move |secret: Option<Secret>, _: &mut Window, cx: &mut App| {
            if secret.is_none() {
                return;
            }
            // The window may be closed by now.
            let _ = this.update(cx, |this, cx| {
                this.try_storage(&source, kind, PasswordStorage::Keychain, secret, cx);
            });
        };
        password_prompt::ask(kind, name, "Save", answer, window, cx);
    }

    pub(super) fn passwords_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (sources, unread) = match &self.passwords.sources {
            Ok(sources) => (sources.as_slice(), None),
            Err(error) => (&[][..], Some(error)),
        };
        let secrets = sources.iter().flat_map(|saved| {
            let used = SecretKind::ALL.map(|kind| Some((saved, kind, saved.secret(kind)?.storage)));
            used.into_iter().flatten()
        });
        let rows: Vec<_> = secrets
            .enumerate()
            .map(|(position, (saved, kind, storage))| {
                self.secret_row(position, saved, kind, storage, cx)
            })
            .collect();
        let theme = cx.theme();
        let error = unread.or(self.error_of(PASSWORDS)).cloned();
        let error = error.map(|error| line("settings-error", error).text_color(theme.danger));
        let none = (rows.is_empty() && error.is_none()).then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child("No stored passwords")
        });
        group(PASSWORDS, cx)
            .p_3()
            .children(rows)
            .children(none)
            .children(error)
            .into_any_element()
    }

    fn secret_row(
        &self,
        position: usize,
        saved: &SavedProfile,
        kind: SecretKind,
        storage: PasswordStorage,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let config = &saved.profile.config;
        let choices = STORAGES.map(|of| {
            let id = match of {
                PasswordStorage::Keychain => "password-keychain",
                PasswordStorage::Session => "password-session",
                PasswordStorage::Never => "password-never",
            };
            let source = config.name.clone();
            Radio::new((id, position))
                .label(storage_name(of))
                .checked(storage == of)
                .on_change(cx.listener(move |this, _, window, cx| {
                    let source = source.clone();
                    match (storage, of) {
                        _ if storage == of => {}
                        (_, PasswordStorage::Keychain) => {
                            this.start_storing(source, kind, window, cx)
                        }
                        (PasswordStorage::Keychain, _) => {
                            this.stop_storing(source, kind, of, window, cx);
                        }
                        _ => this.try_storage(&source, kind, of, None, cx),
                    }
                }))
        });
        h_flex()
            .gap_1p5()
            .child(engine_icon(config.engine, cx))
            .child(
                row(config.name.clone())
                    .child(div().w(KIND_WIDTH).flex_none().child(kind.title()))
                    .child(h_flex().gap_4().children(choices)),
            )
    }
}
