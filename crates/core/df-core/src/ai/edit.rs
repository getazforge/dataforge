//! Changing the fields of a data source that are not secret. One that connects somewhere
//! else afterwards, or with weaker encryption, loses its AI access, which only the user
//! turns on again: the password would go to a server the user did not choose, or could be
//! read on its way.

use std::collections::BTreeMap;

use df_driver_api::{ConnectionConfig, Engine, Properties, SslMode};
use serde::Serialize;

use super::add::{Texts, is_uri};
use super::{AiError, Assistant, is_shared};
use crate::connection::{AiAccess, ProfileError, driver_properties, is_same_server};
use crate::connection_form::{DataSourceEditor, EditError, check_address, is_weaker, ssl_modes};

/// What to change; `None` leaves a field as it is.
#[derive(Clone, Debug, Default)]
pub struct SourceEdit {
    pub name: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    /// SQLite's database file.
    pub database: Option<String>,
    /// Empty for none.
    pub user: Option<String>,
    /// A mode that checks the certificate keeps the CA file the data source had.
    pub ssl_mode: Option<SslMode>,
    /// The driver properties to set, and with `None` to remove. The others stay.
    pub properties: BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EditedSource {
    /// The one it has now.
    pub name: String,
    /// The fields that are not as they were.
    pub changed: Vec<&'static str>,
    pub ai_access: AiAccess,
}

impl Assistant {
    /// Changes the data source `name`, and never its password.
    pub fn edit_source(&self, name: &str, edit: SourceEdit) -> Result<EditedSource, AiError> {
        let before = self.shared(name)?.profile.config;
        check(before.engine, &edit)?;

        let mut editor = DataSourceEditor::load(&self.store)?;
        let gone = || AiError::NotShared(name.to_owned());
        let id = editor
            .stored_names()
            .find_map(|(id, stored)| (stored == name).then_some(id))
            .ok_or_else(gone)?;
        if let Some(new_name) = &edit.name {
            let renamed = editor.rename(id, new_name);
            renamed.map_err(|error| hide_unshared(error, &editor))?;
        }
        let mut edited = editor.get(id).ok_or_else(gone)?.clone();
        let after = &mut edited.profile.config;
        edit.apply(after);
        check_address(after.engine, &after.host, &after.database)?;
        Properties::check(driver_properties(after.engine), &after.properties)?;

        if connects_elsewhere(&before, after) || is_weaker(&after.ssl_mode, &before.ssl_mode) {
            edited.ai_access = AiAccess::Off;
        }
        editor.edit(id, edited)?;
        let edited = editor.get(id).ok_or_else(gone)?;
        // After the editor has dropped what does not go with the new values.
        let changed = changed(&before, &edited.profile.config);
        if !changed.is_empty() {
            let written = self.store.rewrite(name, edited);
            written.map_err(|error| match error {
                // The editor lists none by that name, so it is not known to be shared.
                ProfileError::NameTaken(taken) => AiError::NotShared(taken),
                other => other.into(),
            })?;
        }
        Ok(EditedSource {
            name: edited.profile.config.name.clone(),
            changed,
            ai_access: edited.ai_access,
        })
    }
}

impl SourceEdit {
    fn apply(self, config: &mut ConnectionConfig) {
        if let Some(host) = self.host {
            config.host = host;
        }
        if let Some(port) = self.port {
            config.port = port;
        }
        if let Some(database) = self.database {
            config.database = database;
        }
        if let Some(user) = self.user {
            config.user = (!user.is_empty()).then_some(user);
        }
        if let Some(mode) = self.ssl_mode {
            config.ssl_mode = with_root_cert_of(&config.ssl_mode, mode);
        }
        for (name, value) in self.properties {
            let at = config.properties.iter().position(|(set, _)| *set == name);
            match (at, value) {
                (Some(at), Some(value)) => config.properties[at].1 = value,
                (None, Some(value)) => config.properties.push((name, value)),
                (Some(at), None) => {
                    config.properties.remove(at);
                }
                (None, None) => {}
            }
        }
    }
}

/// `error`, which names a data source that is not shared only as an unknown one.
fn hide_unshared(error: EditError, editor: &DataSourceEditor) -> AiError {
    match error {
        EditError::NameTaken(name)
            if !editor
                .sources()
                .any(|(_, saved)| saved.profile.config.name == name && is_shared(saved)) =>
        {
            AiError::NotShared(name)
        }
        other => other.into(),
    }
}

/// Refuses what could carry a secret, and what the engine does not have.
fn check(engine: Engine, edit: &SourceEdit) -> Result<(), AiError> {
    let texts = Texts {
        name: edit.name.as_deref().unwrap_or_default(),
        host: edit.host.as_deref().unwrap_or_default(),
        database: edit.database.as_deref().unwrap_or_default(),
        user: edit.user.as_deref().unwrap_or_default(),
    };
    texts.refuse_secrets(engine)?;
    let secret = |text: &str| is_uri(text) || text.contains(['=', ';']);
    let mut properties = edit.properties.iter();
    if properties.any(|(name, value)| secret(name) || value.as_deref().is_some_and(secret)) {
        return Err(AiError::Refused(
            "a driver property holds no URI and no `key=value` text",
        ));
    }
    let of_a_server = edit.host.is_some() || edit.port.is_some() || edit.user.is_some();
    if engine == Engine::Sqlite && of_a_server {
        return Err(AiError::Refused("SQLite has no host, port or user"));
    }
    let mode = edit.ssl_mode.as_ref();
    if mode.is_some_and(|mode| !ssl_modes(engine).contains(mode)) {
        return Err(AiError::Refused(
            "the driver of this data source does not have that TLS mode",
        ));
    }
    Ok(())
}

fn with_root_cert_of(before: &SslMode, mode: SslMode) -> SslMode {
    let root_cert = match before {
        SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } => root_cert.clone(),
        SslMode::Disable | SslMode::Require => None,
    };
    match mode {
        SslMode::VerifyCa { .. } => SslMode::VerifyCa { root_cert },
        SslMode::VerifyFull { .. } => SslMode::VerifyFull { root_cert },
        SslMode::Disable | SslMode::Require => mode,
    }
}

fn changed(before: &ConnectionConfig, after: &ConnectionConfig) -> Vec<&'static str> {
    let fields = [
        ("name", before.name != after.name),
        ("host", before.host != after.host),
        ("port", before.port != after.port),
        ("database", before.database != after.database),
        ("user", before.user != after.user),
        ("tls_mode", before.ssl_mode != after.ssl_mode),
        (
            "trusted_certificate",
            before.trusted_certificate != after.trusted_certificate,
        ),
        ("properties", before.properties != after.properties),
    ];
    let changed = fields.into_iter().filter(|(_, changed)| *changed);
    changed.map(|(field, _)| field).collect()
}

/// Whether `after` is another server or, as SQLite has none, another file.
fn connects_elsewhere(before: &ConnectionConfig, after: &ConnectionConfig) -> bool {
    !is_same_server(before, after)
        || (after.engine == Engine::Sqlite && before.database != after.database)
}

#[cfg(test)]
mod tests;
