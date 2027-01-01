//! The dropdowns of the form: what they show of a data source, and what choosing does.

use df_core::connection::{PasswordStorage, SavedProfile, SecretKind, SshTunnel};
use gpui_kit::*;

use super::choices::{
    SSH_AUTHS, STORAGES, Section, ssh_auth_name, ssl_mode_name, ssl_mode_names, storage_name,
};
use super::{Choice, DataSourcesPanel};

impl DataSourcesPanel {
    /// Sets the dropdowns, and leaves a section the engine does not have.
    pub(super) fn show_choices(
        &mut self,
        saved: &SavedProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = &saved.profile.config;
        if !Section::of(config.engine).contains(&self.section) {
            self.section = Section::General;
        }
        let mode = ssl_mode_name(&config.ssl_mode);
        choose(
            &self.ssl_mode,
            ssl_mode_names(config.engine),
            mode,
            window,
            cx,
        );
        let storages = STORAGES.map(storage_name).to_vec();
        choose(
            &self.storage,
            storages,
            storage_name(saved.storage),
            window,
            cx,
        );
    }

    /// Sets the dropdowns of the bastion, which a tunnel turned off leaves as they are.
    pub(super) fn show_ssh_choices(
        &mut self,
        saved: &SavedProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ssh = saved.profile.ssh.as_ref();
        let kind = ssh.map_or(Some(SecretKind::SshPassphrase), SshTunnel::secret_kind);
        let storage = kind
            .and_then(|kind| saved.secret(kind))
            .map_or(PasswordStorage::Keychain, |kept| kept.storage);
        let auths = SSH_AUTHS.to_vec();
        choose(&self.ssh_auth, auths, ssh_auth_name(kind), window, cx);
        let storages = STORAGES.map(storage_name).to_vec();
        choose(
            &self.ssh_storage,
            storages,
            storage_name(storage),
            window,
            cx,
        );
    }

    /// The kind of secret the chosen way into the bastion takes, if it takes one.
    pub(super) fn ssh_secret_kind(&self, cx: &App) -> Option<SecretKind> {
        let chosen = self.ssh_auth.read(cx).selected_value();
        let others = [Some(SecretKind::SshPassword), None];
        others
            .into_iter()
            .find(|kind| chosen == Some(&ssh_auth_name(*kind)))
            .unwrap_or(Some(SecretKind::SshPassphrase))
    }

    pub(super) fn choose_storage(
        &mut self,
        kind: SecretKind,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let storage = STORAGES.into_iter().find(|of| storage_name(*of) == name);
        if let (Ok(session), Some(shown), Some(storage)) =
            (&mut self.session, self.selected, storage)
        {
            // The data source is in the list, so it is not refused.
            let _ = session.editor.set_storage(shown, kind, storage);
            self.show_kept_secrets(window, cx);
            self.forget_outcome();
            cx.notify();
        }
    }

    /// Hints at the secrets that are kept, unless each connection asks for them.
    pub(super) fn show_kept_secrets(&self, window: &mut Window, cx: &mut App) {
        for kind in SecretKind::ALL {
            let secret = self.shown_source().and_then(|saved| saved.secret(kind));
            let kept = secret.is_some_and(|secret| secret.storage != PasswordStorage::Never)
                && !self.lacks_secret(kind);
            self.inputs.show_kept(kind, kept, window, cx);
        }
    }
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
