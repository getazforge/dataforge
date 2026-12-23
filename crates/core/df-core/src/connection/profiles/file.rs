//! The profile file: its JSON shape, its name and how it is replaced.

use std::fs;
use std::io::{self, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::SecretRef;
use forge_ssh::SshConfig;
use serde::{Deserialize, Serialize};

use super::{PasswordStorage, ProfileError, SavedProfile};
use crate::connection::ConnectionProfile;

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

/// The file of the profile called `name`. Anything but lowercase letters, digits, `-`
/// and `_` is escaped, so that no name leaves the directory and two names that differ
/// only in case stay apart on file systems that ignore it.
pub(super) fn path(directory: &Path, name: &str) -> PathBuf {
    let escaped: String = name
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => char::from(byte).to_string(),
            _ => format!("%{byte:02x}"),
        })
        .collect();
    directory.join(format!("{PREFIX}{escaped}{SUFFIX}"))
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

pub(super) fn read(path: &Path) -> Result<SavedProfile, ProfileError> {
    let bytes = fs::read(path).map_err(|source| ProfileError::Io {
        path: path.to_owned(),
        source,
    })?;
    let file: ProfileFile =
        serde_json::from_slice(&bytes).map_err(|source| ProfileError::Parse {
            path: path.to_owned(),
            source,
        })?;
    Ok(SavedProfile {
        profile: ConnectionProfile {
            config: file.config,
            password: file.password_ref.map(SecretRef::new),
            application_name: file.application_name,
            ssh: file.ssh,
        },
        storage: file.password_storage,
    })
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

/// Replaces the file whole: it is written beside the old one and renamed over it, so a
/// crash leaves one or the other.
pub(super) fn write(path: &Path, saved: &SavedProfile) -> Result<(), ProfileError> {
    static WRITES: AtomicU64 = AtomicU64::new(0);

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
    };
    // Unique among this process's writes and other processes'.
    let temporary = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let replace = || -> io::Result<()> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let mut out = fs::File::create_new(&temporary)?;
        serde_json::to_writer_pretty(&mut out, &file)?;
        out.write_all(b"\n")?;
        out.sync_all()?;
        fs::rename(&temporary, path)
    };
    replace().map_err(|source| {
        // The write already failed; a leftover temporary file is never read.
        let _ = fs::remove_file(&temporary);
        ProfileError::Io {
            path: path.to_owned(),
            source,
        }
    })
}
