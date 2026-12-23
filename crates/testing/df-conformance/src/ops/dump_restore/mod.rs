//! `dump_restore`: dump one schema with the vendor tool and restore it into a new,
//! empty database, which is dropped afterwards. `dump`: what a dump covers.

mod mysql;
mod postgres;

use std::path::PathBuf;

use anyhow::{Context, Result};
use df_driver_api::Engine;
use forge_secrets::{Secret, SecretStore};

use super::{OpError, OpResult, Params};
use crate::case::Case;
use crate::env::Env;

pub use mysql::dump_scope;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    match env.default_profile().config.engine {
        Engine::MySql => mysql::run(env, case, params).await,
        _ => postgres::run(env, case, params).await,
    }
}

/// An empty directory's path for this run's dump file.
fn dump_dir(env: &Env) -> Result<PathBuf> {
    let dir = env
        .work_dir
        .join(format!("dump_restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The data source's password, to prove that nothing shows it.
fn password(env: &Env) -> Result<Secret> {
    match &env.default_profile().password {
        Some(reference) => env.secrets.get(reference)?,
        None => None,
    }
    .context("the data source has no password to look for")
}

fn not_implemented(key: &str, value: &str) -> OpError {
    OpError::Pending(format!("{key} `{value}` is not implemented yet"))
}
