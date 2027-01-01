//! The text fields of a data source: their inputs, and what typing in one does to the
//! profile.

use std::path::{Path, PathBuf};

use df_core::connection::{ConnectionProfile, PasswordStorage, SavedProfile, SecretKind};
use df_core::connection_form::{ConnectionFields, ConnectionForm};
use df_core::{SshAuth, SshConfig};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use gpui_kit::component::input::InputState;
use gpui_kit::*;

const SSH_PORT: u16 = 22;

/// What the password field shows of a source whose password is kept, whatever its length.
const HIDDEN: &str = "••••••••";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Host,
    Port,
    Database,
    User,
    /// Shows nothing saved: what is typed replaces the saved password.
    Password,
    SshHost,
    SshPort,
    SshUser,
    SshKey,
    /// Like [`Self::Password`], as the next one.
    SshPassphrase,
    SshPassword,
    /// The file of the only certificates to trust.
    RootCert,
    ApplicationName,
    /// The schema a DDL data source is mapped to.
    DdlSchema,
    /// Says the same as the host, port, user and database.
    Url,
}

impl Field {
    pub const ALL: [Self; 16] = [
        Self::Name,
        Self::Host,
        Self::Port,
        Self::Database,
        Self::User,
        Self::Password,
        Self::SshHost,
        Self::SshPort,
        Self::SshUser,
        Self::SshKey,
        Self::SshPassphrase,
        Self::SshPassword,
        Self::RootCert,
        Self::ApplicationName,
        Self::DdlSchema,
        Self::Url,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "source-name",
            Self::Host => "source-host",
            Self::Port => "source-port",
            Self::Database => "source-database",
            Self::User => "source-user",
            Self::Password => "source-password",
            Self::SshHost => "source-ssh-host",
            Self::SshPort => "source-ssh-port",
            Self::SshUser => "source-ssh-user",
            Self::SshKey => "source-ssh-key",
            Self::SshPassphrase => "source-ssh-passphrase",
            Self::SshPassword => "source-ssh-password",
            Self::RootCert => "source-root-cert",
            Self::ApplicationName => "source-application-name",
            Self::DdlSchema => "source-ddl-schema",
            Self::Url => "source-url",
        }
    }

    /// SQLite's database is its file.
    pub fn label(self, engine: Engine) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Database if engine == Engine::Sqlite => "File",
            Self::Database => "Database",
            Self::Host | Self::SshHost => "Host",
            Self::Port | Self::SshPort => "Port",
            Self::User | Self::SshUser => "User",
            Self::Password | Self::SshPassword => "Password",
            Self::SshKey => "Key file",
            Self::SshPassphrase => "Passphrase",
            Self::RootCert => "CA file",
            Self::ApplicationName => "Application name",
            Self::DdlSchema => "Schema",
            Self::Url => "URL",
        }
    }

    /// Whether it holds a path, which can also be chosen.
    pub fn is_file(self, engine: Engine) -> bool {
        match self {
            Self::SshKey | Self::RootCert => true,
            Self::Database => engine == Engine::Sqlite,
            _ => false,
        }
    }

    /// Where a secret of that kind is typed.
    pub fn of_secret(kind: SecretKind) -> Self {
        match kind {
            SecretKind::Password => Self::Password,
            SecretKind::SshPassword => Self::SshPassword,
            SecretKind::SshPassphrase => Self::SshPassphrase,
        }
    }

    /// The secret typed in it, if it takes one.
    pub fn secret(self) -> Option<SecretKind> {
        let mut kinds = SecretKind::ALL.into_iter();
        kinds.find(|kind| Self::of_secret(*kind) == self)
    }

    /// What the field shows of `profile`.
    fn text(self, profile: &ConnectionProfile) -> String {
        let config = &profile.config;
        let ssh = profile.ssh.as_ref().map(|ssh| &ssh.server);
        match self {
            Self::Name => config.name.clone(),
            Self::Host => config.host.clone(),
            Self::Port => port_text(config.port),
            Self::Database => config.database.clone(),
            Self::User => config.user.clone().unwrap_or_default(),
            Self::Password | Self::SshPassphrase | Self::SshPassword => String::new(),
            Self::SshHost => ssh.map(|ssh| ssh.host.clone()).unwrap_or_default(),
            Self::SshPort => port_text(ssh.map_or(SSH_PORT, |ssh| ssh.port)),
            Self::SshUser => ssh.map(|ssh| ssh.user.clone()).unwrap_or_default(),
            Self::SshKey => match ssh.map(|ssh| &ssh.auth) {
                Some(SshAuth::KeyFile(path)) => path_text(path),
                Some(SshAuth::Password) | None => String::new(),
            },
            Self::RootCert => root_cert(&config.ssl_mode)
                .map(path_text)
                .unwrap_or_default(),
            Self::ApplicationName => profile.application_name.clone().unwrap_or_default(),
            Self::DdlSchema => profile
                .ddl
                .as_ref()
                .and_then(|ddl| ddl.mappings.first())
                .map(|mapping| mapping.schema.clone())
                .unwrap_or_default(),
            Self::Url => address(config).url().to_owned(),
        }
    }
}

/// No port is none to show.
fn port_text(port: u16) -> String {
    if port == 0 {
        String::new()
    } else {
        port.to_string()
    }
}

/// A port's input takes nothing else, so only an empty one does not parse.
fn port(text: &str) -> u16 {
    text.parse().unwrap_or(0)
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

/// One input for each of [`Field::ALL`], in that order.
pub struct Inputs([Entity<InputState>; Field::ALL.len()]);

impl Inputs {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self(Field::ALL.map(|field| {
            cx.new(|cx| {
                let input = InputState::new(window, cx);
                match field {
                    Field::Port | Field::SshPort => {
                        input.validate(|text, _| text.is_empty() || text.parse::<u16>().is_ok())
                    }
                    _ if field.secret().is_some() => input.masked(true),
                    // What the server is told when none is given.
                    Field::ApplicationName => input.placeholder("DataForge"),
                    _ => input,
                }
            })
        }))
    }

    pub fn get(&self, field: Field) -> &Entity<InputState> {
        &self.0[field as usize]
    }

    pub fn text(&self, field: Field, cx: &App) -> String {
        self.get(field).read(cx).value().to_string()
    }

    /// Fills every input from `profile`, or empties them. This is no typing: the
    /// inputs report no change.
    pub fn show(&self, saved: Option<&SavedProfile>, window: &mut Window, cx: &mut App) {
        let profile = saved.map(|saved| &saved.profile);
        for field in Field::ALL {
            let text = profile
                .map(|profile| field.text(profile))
                .unwrap_or_default();
            self.get(field)
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.show_kept_secrets(saved, window, cx);
    }

    /// Hints at the secrets that are kept, unless each connection asks for them.
    pub fn show_kept_secrets(
        &self,
        saved: Option<&SavedProfile>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for kind in SecretKind::ALL {
            let secret = saved.and_then(|saved| saved.secret(kind));
            let kept = secret.is_some_and(|secret| secret.storage != PasswordStorage::Never);
            self.get(Field::of_secret(kind)).update(cx, |input, cx| {
                input.set_placeholder(if kept { HIDDEN } else { "" }, window, cx);
            });
        }
    }

    /// Fills the URL from `profile`.
    pub fn show_url(&self, profile: &ConnectionProfile, window: &mut Window, cx: &mut App) {
        self.get(Field::Url).update(cx, |input, cx| {
            input.set_value(Field::Url.text(profile), window, cx);
        });
    }

    /// Fills the inputs that say where `profile` connects, and as whom.
    pub fn show_address(&self, profile: &ConnectionProfile, window: &mut Window, cx: &mut App) {
        for field in [
            Field::Host,
            Field::Port,
            Field::Database,
            Field::User,
            Field::RootCert,
        ] {
            self.get(field).update(cx, |input, cx| {
                input.set_value(field.text(profile), window, cx);
            });
        }
    }

    /// The bastion the SSH fields describe, entered with a secret of that kind, whose key is
    /// kept in `known_hosts`.
    pub fn ssh(&self, secret: SecretKind, known_hosts: &Path, cx: &App) -> SshConfig {
        SshConfig {
            host: self.text(Field::SshHost, cx),
            port: port(&self.text(Field::SshPort, cx)),
            user: self.text(Field::SshUser, cx),
            auth: match secret {
                SecretKind::SshPassword => SshAuth::Password,
                _ => SshAuth::KeyFile(self.text(Field::SshKey, cx).into()),
            },
            known_hosts: known_hosts.to_owned(),
        }
    }
}

/// Puts `text`, as typed in `field`, into `profile`. The name, the secrets
/// and the URL are not set here: the editor renames, refusing a name that is taken, and
/// keeps secrets, and a URL may not be one.
pub fn set_field(profile: &mut ConnectionProfile, field: Field, text: &str) {
    match (field, profile.ssh.as_mut().map(|ssh| &mut ssh.server)) {
        (Field::Name | Field::Url, _) => {}
        (Field::Password | Field::SshPassphrase | Field::SshPassword, _) => {}
        (Field::Host | Field::Port | Field::Database | Field::User, _) => {
            set_address(&mut profile.config, field, text);
        }
        (Field::SshHost, Some(ssh)) => text.clone_into(&mut ssh.host),
        (Field::SshPort, Some(ssh)) => ssh.port = port(text),
        (Field::SshUser, Some(ssh)) => text.clone_into(&mut ssh.user),
        (Field::SshKey, Some(ssh)) => ssh.auth = SshAuth::KeyFile(text.into()),
        // The fields are read again when the tunnel is turned on.
        (Field::SshHost | Field::SshPort | Field::SshUser | Field::SshKey, None) => {}
        (Field::RootCert, _) => set_root_cert(&mut profile.config.ssl_mode, text),
        (Field::ApplicationName, _) => {
            profile.application_name = (!text.is_empty()).then(|| text.to_owned());
        }
        (Field::DdlSchema, _) => {
            let mapping = profile
                .ddl
                .as_mut()
                .and_then(|ddl| ddl.mappings.first_mut());
            if let Some(mapping) = mapping {
                text.clone_into(&mut mapping.schema);
            }
        }
    }
}

/// Whether the engine is one a URL names.
pub fn has_url(config: &ConnectionConfig) -> bool {
    !address(config).url().is_empty()
}

/// Where `config` connects, as fields and as a URL.
pub fn address(config: &ConnectionConfig) -> ConnectionForm {
    ConnectionForm::from_fields(ConnectionFields {
        engine: config.engine,
        host: config.host.clone(),
        port: config.port,
        database: config.database.clone(),
        user: config.user.clone(),
        path: String::new(),
    })
}

fn set_address(config: &mut ConnectionConfig, field: Field, text: &str) {
    let mut form = address(config);
    match field {
        Field::Host => form.set_host(text),
        Field::Port => form.set_port(port(text)),
        Field::Database => form.set_database(text),
        _ => form.set_user(text),
    }
    take_address(config, form.fields());
}

/// Has `config` connect where `fields` say.
pub fn take_address(config: &mut ConnectionConfig, fields: &ConnectionFields) {
    config.engine = fields.engine;
    config.host.clone_from(&fields.host);
    config.port = fields.port;
    config.database.clone_from(match fields.engine {
        // Its file, which only a pasted URI has in `path`.
        Engine::Sqlite if !fields.path.is_empty() => &fields.path,
        _ => &fields.database,
    });
    config.user.clone_from(&fields.user);
}

fn root_cert(mode: &SslMode) -> Option<&Path> {
    match mode {
        SslMode::Disable | SslMode::Require => None,
        SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } => root_cert.as_deref(),
    }
}

/// Sets the CA file of a mode that checks the certificate; an empty `text` is none.
pub fn set_root_cert(mode: &mut SslMode, text: &str) {
    if let SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } = mode {
        *root_cert = (!text.is_empty()).then(|| PathBuf::from(text));
    }
}
