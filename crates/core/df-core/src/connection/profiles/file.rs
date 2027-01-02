//! The profile file: its JSON shape, its name and how it is replaced.

use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::SecretRef;
use forge_ssh::{SshAuth, SshConfig};
use serde::{Deserialize, Serialize};

use super::{AiAccess, Listing, PasswordStorage, ProfileError, SavedProfile};
use crate::connection::ConnectionProfile;
use crate::connection::secrets::{KeptSecret, SshTunnel};
use crate::ddl_source::DdlSource;
use crate::json_file;

const PREFIX: &str = "connection-";
const SUFFIX: &str = ".json";

#[derive(Serialize, Deserialize)]
struct ProfileFile {
    #[serde(with = "ConfigShape")]
    config: ConnectionConfig,
    password_storage: PasswordStorage,
    password_ref: Option<String>,
    application_name: Option<String>,
    ssh: Option<SshShape>,
    /// Absent in the files of before there was AI access, which is off.
    #[serde(default)]
    ai_access: AiAccess,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ddl: Option<DdlSource>,
    #[serde(flatten)]
    listing: Listing,
}

// The serialised shape of the driver contract's types lives here, not in the contract.
#[derive(Serialize, Deserialize)]
#[serde(remote = "ConnectionConfig")]
struct ConfigShape {
    name: String,
    #[serde(with = "EngineShape")]
    engine: Engine,
    host: String,
    #[serde(skip)]
    host_addr: Option<IpAddr>,
    port: u16,
    database: String,
    user: Option<String>,
    read_only: bool,
    #[serde(with = "SslModeShape")]
    ssl_mode: SslMode,
    // In the files of before it, as in those of a source that trusts none, it is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trusted_certificate: Option<String>,
    // Absent from the files saved before there were any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SslMode", rename_all = "lowercase")]
enum SslModeShape {
    Disable,
    Require,
    #[serde(rename = "verify-ca")]
    VerifyCa {
        root_cert: Option<PathBuf>,
    },
    #[serde(rename = "verify-full")]
    VerifyFull {
        root_cert: Option<PathBuf>,
    },
}

#[derive(Serialize, Deserialize)]
struct SshShape {
    host: String,
    port: u16,
    user: String,
    /// Empty with a password or the agent. It is always there, as the versions before `auth`
    /// need it.
    key_file: PathBuf,
    known_hosts: PathBuf,
    /// Absent for a key file without a passphrase, the only kind there was before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auth: Option<SshAuthShape>,
}

#[derive(Serialize, Deserialize)]
struct SshAuthShape {
    kind: SshKindShape,
    secret_storage: PasswordStorage,
    secret_ref: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SshKindShape {
    KeyFile,
    Password,
    Agent,
}

impl From<SshTunnel> for SshShape {
    fn from(SshTunnel { server, secret }: SshTunnel) -> Self {
        let (kind, key_file) = match server.auth {
            SshAuth::KeyFile(path) => (SshKindShape::KeyFile, path),
            SshAuth::Password => (SshKindShape::Password, PathBuf::new()),
            SshAuth::Agent => (SshKindShape::Agent, PathBuf::new()),
        };
        let is_plain = matches!(kind, SshKindShape::KeyFile) && secret.is_none();
        let auth = SshAuthShape {
            kind,
            secret_storage: secret
                .as_ref()
                .map_or(PasswordStorage::Keychain, |secret| secret.storage),
            secret_ref: secret.map(|secret| secret.reference.id().to_owned()),
        };
        Self {
            host: server.host,
            port: server.port,
            user: server.user,
            key_file,
            known_hosts: server.known_hosts,
            auth: (!is_plain).then_some(auth),
        }
    }
}

impl From<SshShape> for SshTunnel {
    fn from(shape: SshShape) -> Self {
        let auth = match shape.auth.as_ref().map(|auth| &auth.kind) {
            Some(SshKindShape::Password) => SshAuth::Password,
            Some(SshKindShape::Agent) => SshAuth::Agent,
            Some(SshKindShape::KeyFile) | None => SshAuth::KeyFile(shape.key_file),
        };
        let secret = shape.auth.and_then(|auth| {
            Some(KeptSecret {
                reference: SecretRef::new(auth.secret_ref?),
                storage: auth.secret_storage,
            })
        });
        let server = SshConfig {
            host: shape.host,
            port: shape.port,
            user: shape.user,
            auth,
            known_hosts: shape.known_hosts,
        };
        Self { server, secret }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Engine", rename_all = "lowercase")]
enum EngineShape {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    SqlServer,
    MongoDb,
    Redis,
}

/// The file of the profile called `name`.
pub(super) fn path(directory: &Path, name: &str) -> PathBuf {
    directory.join(format!("{PREFIX}{}{SUFFIX}", json_file::escape(name)))
}

pub(super) fn list(directory: &Path) -> Result<Vec<PathBuf>, ProfileError> {
    let failed = |source| ProfileError::Io {
        path: directory.to_owned(),
        source,
    };
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(failed(err)),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PREFIX) && name.ends_with(SUFFIX) {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

pub(super) fn read(path: &Path) -> Result<(SavedProfile, Listing), ProfileError> {
    let bytes = fs::read(path).map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })?;
    let file: ProfileFile =
        serde_json::from_slice(&bytes).map_err(|source| ProfileError::Parse {
            path: path.to_owned(),
            source,
        })?;
    let saved = SavedProfile {
        profile: ConnectionProfile {
            config: file.config,
            password: file.password_ref.map(SecretRef::new),
            application_name: file.application_name,
            ssh: file.ssh.map(Into::into),
            ddl: file.ddl,
        },
        storage: file.password_storage,
        ai_access: file.ai_access,
    };
    Ok((saved, file.listing))
}

pub(super) fn exists(path: &Path) -> Result<bool, ProfileError> {
    path.try_exists().map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })
}

pub(super) fn remove(path: &Path) -> Result<(), ProfileError> {
    fs::remove_file(path).map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })
}

pub(super) fn write(
    path: &Path,
    saved: &SavedProfile,
    listing: Listing,
) -> Result<(), ProfileError> {
    let profile = &saved.profile;
    let file = ProfileFile {
        config: profile.config.clone(),
        password_storage: saved.storage,
        password_ref: profile
            .password
            .as_ref()
            .map(|reference| reference.id().to_owned()),
        application_name: profile.application_name.clone(),
        ssh: profile.ssh.clone().map(Into::into),
        ai_access: saved.ai_access,
        ddl: profile.ddl.clone(),
        listing,
    };
    json_file::replace(path, &file).map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })
}
