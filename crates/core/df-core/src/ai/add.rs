//! Saving a data source the assistant proposes: without a password and without AI
//! access, both of which only the user gives, in the app.

use df_driver_api::{ConnectionConfig, Engine};

use super::{AiError, Assistant, reads};
use crate::connection::{AiAccess, ConnectionProfile, PasswordStorage, SavedProfile};
use crate::connection_form::{check_address, default_port, default_ssl_mode, free_name};

const NO_SECRETS: &str = "give the host, database and user each on its own, without a password \
                          or a connection URI; the user types the password in DataForge";

#[derive(Clone, Debug)]
pub struct NewSource {
    pub engine: Engine,
    /// `None` names it after the database and the host.
    pub name: Option<String>,
    /// Empty for SQLite.
    pub host: String,
    /// `None` is the engine's usual port.
    pub port: Option<u16>,
    /// SQLite's database file.
    pub database: String,
    pub user: Option<String>,
}

impl Assistant {
    /// Saves `new` and returns the name it got, which no other data source had.
    pub fn add_source(&self, new: NewSource) -> Result<String, AiError> {
        check(&new)?;
        let saved = self.store.load_all()?;
        let taken: Vec<&str> = saved
            .iter()
            .map(|saved| saved.profile.config.name.as_str())
            .collect();
        let name = free_name(
            new.name.clone().unwrap_or_else(|| default_name(&new)),
            &taken,
        );
        let server = new.engine != Engine::Sqlite;
        let port = new.port.or(default_port(new.engine)).filter(|_| server);
        let profile = ConnectionProfile {
            config: ConnectionConfig {
                name: name.clone(),
                engine: new.engine,
                ssl_mode: default_ssl_mode(new.engine, &new.host),
                host: if server { new.host } else { String::new() },
                host_addr: None,
                port: port.unwrap_or(0),
                database: new.database,
                user: new.user.filter(|user| server && !user.is_empty()),
                read_only: false,
                properties: Default::default(),
                trusted_certificate: None,
            },
            password: None,
            application_name: None,
            ssh: None,
            ddl: None,
        };
        self.store.save(
            &SavedProfile {
                profile,
                storage: PasswordStorage::Keychain,
                ai_access: AiAccess::Off,
            },
            None,
        )?;
        Ok(name)
    }
}

fn check(new: &NewSource) -> Result<(), AiError> {
    if !reads(new.engine) {
        return Err(AiError::Unsupported(new.engine));
    }
    let texts = Texts {
        name: new.name.as_deref().unwrap_or_default(),
        host: &new.host,
        database: &new.database,
        user: new.user.as_deref().unwrap_or_default(),
    };
    texts.refuse_secrets(new.engine)?;
    Ok(check_address(new.engine, &new.host, &new.database)?)
}

/// What the assistant wrote of a data source, empty where it wrote nothing.
pub(super) struct Texts<'a> {
    pub(super) name: &'a str,
    pub(super) host: &'a str,
    pub(super) database: &'a str,
    pub(super) user: &'a str,
}

impl Texts<'_> {
    /// Refuses what could carry a password: a URI, or a `key=value` connection string.
    pub(super) fn refuse_secrets(&self, engine: Engine) -> Result<(), AiError> {
        let texts = [self.name, self.host, self.database, self.user];
        let server = engine != Engine::Sqlite;
        let secret = texts.into_iter().any(is_uri)
            || self.user.contains([':', ';', '='])
            || (server
                && (self.host.contains(['@', '/', ';', '=', ' '])
                    || self.database.contains([';', '='])))
            || (!server && self.database.starts_with("file:"));
        if secret {
            return Err(AiError::Refused(NO_SECRETS));
        }
        Ok(())
    }
}

/// Whether `text` is a URI, or has what no name has.
pub(super) fn is_uri(text: &str) -> bool {
    text.contains("://") || text.chars().any(char::is_control)
}

fn default_name(new: &NewSource) -> String {
    match (new.engine, new.database.as_str()) {
        (Engine::Sqlite, path) => std::path::Path::new(path).file_stem().map_or_else(
            || path.to_owned(),
            |stem| stem.to_string_lossy().into_owned(),
        ),
        (_, "") => new.host.clone(),
        (_, database) => format!("{database}@{}", new.host),
    }
}
