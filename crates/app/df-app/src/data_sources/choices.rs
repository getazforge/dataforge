//! What a data source can be given, by its engine: the sections of its form and the
//! values of its dropdowns.

use df_core::connection::PasswordStorage;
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

const OFF: &str = "Off";
const REQUIRE: &str = "Require";
const VERIFY_CA: &str = "Verify CA";
const VERIFY_FULL: &str = "Verify CA and host";

/// Whether the engine's driver checks certificates, against a CA file of the user's too.
pub fn checks_certificates(engine: Engine) -> bool {
    matches!(engine, Engine::Postgres | Engine::Redis | Engine::SqlServer)
}

/// The modes the engine's driver connects with, as the dropdown names them.
pub fn ssl_modes(engine: Engine) -> Vec<&'static str> {
    match engine {
        Engine::Postgres | Engine::Redis => vec![OFF, REQUIRE, VERIFY_CA, VERIFY_FULL],
        // Their drivers cannot check the certificate without its name.
        Engine::SqlServer | Engine::MongoDb => vec![OFF, REQUIRE, VERIFY_FULL],
        _ => vec![OFF, REQUIRE],
    }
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
