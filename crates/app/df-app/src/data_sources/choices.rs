//! What a data source can be given, by its engine: the sections of its form and the
//! values of its dropdowns.

use df_core::connection::{PasswordStorage, SecretKind};
use df_core::connection_form::ssl_modes;
use df_driver_api::{Engine, SslMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Ssh,
    Ssl,
    Options,
    Properties,
}

impl Section {
    /// The ones with something to set. The MySQL driver encrypts nothing yet.
    pub fn of(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Sqlite => &[Self::General, Self::Options, Self::Properties],
            Engine::MySql | Engine::MariaDb => {
                &[Self::General, Self::Ssh, Self::Options, Self::Properties]
            }
            _ => &[
                Self::General,
                Self::Ssh,
                Self::Ssl,
                Self::Options,
                Self::Properties,
            ],
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "source-section-general",
            Self::Ssh => "source-section-ssh",
            Self::Ssl => "source-section-ssl",
            Self::Options => "source-section-options",
            Self::Properties => "source-section-properties",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Ssh => "SSH",
            Self::Ssl => "SSL",
            Self::Options => "Options",
            Self::Properties => "Properties",
        }
    }
}

/// Whether the engine's driver opens read-only sessions.
pub fn has_read_only(engine: Engine) -> bool {
    !matches!(engine, Engine::SqlServer | Engine::Redis)
}

pub const STORAGES: [PasswordStorage; 3] = [
    PasswordStorage::Keychain,
    PasswordStorage::Session,
    PasswordStorage::Never,
];

pub fn storage_name(storage: PasswordStorage) -> &'static str {
    match storage {
        PasswordStorage::Keychain => "Forever",
        PasswordStorage::Session => "This session",
        PasswordStorage::Never => "Never",
    }
}

const KEY_FILE: &str = "Key file";
const PASSWORD: &str = "Password";
const AGENT: &str = "SSH agent";

/// How a bastion can be entered, as the dropdown names it.
pub const SSH_AUTHS: [&str; 3] = [KEY_FILE, PASSWORD, AGENT];

/// The name of the way in that takes `secret`; only the agent takes none.
pub fn ssh_auth_name(secret: Option<SecretKind>) -> &'static str {
    match secret {
        Some(SecretKind::SshPassword) => PASSWORD,
        Some(_) => KEY_FILE,
        None => AGENT,
    }
}

const OFF: &str = "Off";
const REQUIRE: &str = "Require";
const VERIFY_CA: &str = "Verify CA";
const VERIFY_FULL: &str = "Verify CA and host";

/// The modes the engine's driver connects with, as the dropdown names them.
pub fn ssl_mode_names(engine: Engine) -> Vec<&'static str> {
    ssl_modes(engine).iter().map(ssl_mode_name).collect()
}

pub fn ssl_mode_name(mode: &SslMode) -> &'static str {
    match mode {
        SslMode::Disable => OFF,
        SslMode::Require => REQUIRE,
        SslMode::VerifyCa { .. } => VERIFY_CA,
        SslMode::VerifyFull { .. } => VERIFY_FULL,
    }
}

/// The mode of that name, without its CA file.
pub fn ssl_mode(name: &str) -> SslMode {
    match name {
        REQUIRE => SslMode::Require,
        VERIFY_CA => SslMode::VerifyCa { root_cert: None },
        VERIFY_FULL => SslMode::VerifyFull { root_cert: None },
        _ => SslMode::Disable,
    }
}

/// Whether the mode checks the certificate, which takes a CA file.
pub fn takes_root_cert(mode: &SslMode) -> bool {
    matches!(mode, SslMode::VerifyCa { .. } | SslMode::VerifyFull { .. })
}
