//! `save_connection`: save a connection and its password, restart, and look for the
//! password on disk. A [`MemoryStore`] stands in for the keychain (P-06).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use df_core::ConnectionProfile;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

const REFERENCE: &str = "save_connection";

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["password_storage", "password"])?;
    let storage = match params.str("password_storage")? {
        "never" => PasswordStorage::Never,
        "session" => PasswordStorage::Session,
        "keychain" => PasswordStorage::Keychain,
        other => {
            return Err(OpError::Failed(anyhow::anyhow!(
                "unknown password storage `{other}`"
            )));
        }
    };
    let password = params.str("password")?;

    let mut profile = env.default_profile();
    profile.password = Some(SecretRef::new(REFERENCE));
    let directories = Directories::create(&env.work_dir)?;
    let checked = check(case, &directories, profile, storage, password);
    directories.remove()?;
    Ok(OpOutcome {
        report: checked?,
        ..OpOutcome::default()
    })
}

fn check(
    case: &Case,
    directories: &Directories,
    profile: ConnectionProfile,
    storage: PasswordStorage,
    password: &str,
) -> Result<Vec<Option<Check>>, OpError> {
    let keychain = Arc::new(MemoryStore::default());
    let saved = SavedProfile {
        profile,
        storage,
        ai_access: Default::default(),
    };
    ProfileStore::new(&directories.configuration, keychain.clone())
        .save(&saved, Some(Secret::new(password.to_owned())))?;

    let mut opens = Some(opens_after_restart(
        directories,
        &keychain,
        &saved,
        password,
    )?);
    let mut absent = Some(absent_from_files(directories, password)?);
    let mut never = Some(never_keeps(directories, &keychain, saved, password)?);
    Ok(report_checks(case, |line| match line {
        "after restart the connection opens without a prompt" => opens.take(),
        "no file under the configuration and workspace folders contains the string Cf_secret_9!" => {
            absent.take()
        }
        "with storage 'never' the password is asked on connect and not kept" => never.take(),
        _ => None,
    }))
}

/// The restart is a new store, with only the files and the keychain left.
fn opens_after_restart(
    directories: &Directories,
    keychain: &Arc<MemoryStore>,
    saved: &SavedProfile,
    password: &str,
) -> Result<Check, OpError> {
    let restarted = ProfileStore::new(&directories.configuration, keychain.clone());
    let reloaded = restarted.load(&saved.profile.config.name)?;
    let mut prompts = 0;
    let resolved = restarted.password(&reloaded, |_| {
        prompts += 1;
        None
    });
    let same = reloaded == *saved;
    let found = matches!(&resolved, Ok(Some(found)) if found.as_str() == password);
    Ok(Check::new(
        same && found && prompts == 0,
        format!(
            "reloaded profile matches: {same}; prompts: {prompts}; saved password resolved: {found}"
        ),
    ))
}

fn absent_from_files(directories: &Directories, password: &str) -> Result<Check, OpError> {
    let mut files = files_under(&directories.configuration)?;
    let configuration = files.len();
    files.extend(files_under(&directories.workspace)?);
    let mut leaked = Vec::new();
    for file in &files {
        let bytes = fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        if bytes
            .windows(password.len().max(1))
            .any(|window| window == password.as_bytes())
        {
            leaked.push(file.file_name().unwrap_or_default().to_owned());
        }
    }
    // A scan that saw no profile file would prove nothing.
    Ok(Check::new(
        configuration > 0 && leaked.is_empty(),
        format!(
            "{} files scanned, {configuration} of them configuration; with the password: {leaked:?}",
            files.len()
        ),
    ))
}

fn never_keeps(
    directories: &Directories,
    keychain: &Arc<MemoryStore>,
    mut saved: SavedProfile,
    password: &str,
) -> Result<Check, OpError> {
    saved.storage = PasswordStorage::Never;
    let typed = || Secret::new(password.to_owned());
    let store = ProfileStore::new(&directories.configuration, keychain.clone());
    store.save(&saved, Some(typed()))?;
    let mut prompts = 0;
    for _ in 0..2 {
        store.password(&saved, |_| {
            prompts += 1;
            Some(typed())
        })?;
    }
    let kept = keychain.get(&SecretRef::new(REFERENCE))?.is_some();
    Ok(Check::new(
        prompts == 2 && !kept,
        format!("prompts in 2 connects: {prompts}; kept in the secret store: {kept}"),
    ))
}

/// The configuration and workspace folders of one run.
struct Directories {
    root: PathBuf,
    configuration: PathBuf,
    workspace: PathBuf,
}

impl Directories {
    fn create(work_dir: &Path) -> std::io::Result<Self> {
        let root = work_dir.join(format!("save_connection-{}", std::process::id()));
        let directories = Self {
            configuration: root.join("configuration"),
            workspace: root.join("workspace"),
            root,
        };
        fs::create_dir_all(&directories.configuration)?;
        fs::create_dir_all(&directories.workspace)?;
        Ok(directories)
    }

    fn remove(&self) -> std::io::Result<()> {
        fs::remove_dir_all(&self.root)
    }
}

fn files_under(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(files_under(&path)?);
        } else {
            files.push(path);
        }
    }
    Ok(files)
}
