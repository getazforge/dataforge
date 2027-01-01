//! The profile file: its JSON shape, its name and how it is replaced.

use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::SecretRef;
use forge_ssh::SshConfig;
use serde::{Deserialize, Serialize};

use super::{AiAccess, Listing, PasswordStorage, ProfileError, SavedProfile};
use crate::connection::ConnectionProfile;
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
    #[serde(with = "ssh_option")]
    ssh: Option<SshConfig>,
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
#[serde(remote = "SshConfig")]
struct SshShape {
    host: String,
    port: u16,
    user: String,
    key_file: PathBuf,
    known_hosts: PathBuf,
}

// serde's `remote` covers the type itself, not an `Option` of it.
mod ssh_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{SshConfig, SshShape};

    #[derive(Serialize, Deserialize)]
    struct Wrapped(#[serde(with = "SshShape")] SshConfig);

    pub fn serialize<S: Serializer>(ssh: &Option<SshConfig>, out: S) -> Result<S::Ok, S::Error> {
        ssh.clone().map(Wrapped).serialize(out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Option<SshConfig>, D::Error> {
        Ok(Option::<Wrapped>::deserialize(input)?.map(|Wrapped(ssh)| ssh))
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
            ssh: file.ssh,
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
        ssh: profile.ssh.clone(),
        ai_access: saved.ai_access,
        ddl: profile.ddl.clone(),
        listing,
    };
    json_file::replace(path, &file).map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })
}
