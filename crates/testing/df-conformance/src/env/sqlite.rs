//! The environment of one SQLite case: a new, empty database file of its own.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};

use super::{Env, Native, sources};

/// The environment whose default data source and native client are a case's file.
/// The file is removed with the value.
#[derive(Debug)]
pub struct SqliteCase {
    pub env: Env,
    dir: PathBuf,
}

impl Env {
    pub fn sqlite_case(&self, case_id: &str) -> Result<SqliteCase> {
        // Its own directory, so that journal files go with it; two runs do not share one.
        let dir = self
            .work_dir
            .join(format!("sqlite-{case_id}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("case.db");
        let path = file.to_str().context("the work directory is not UTF-8")?;
        let env = Env {
            secrets: Arc::clone(&self.secrets),
            golden_dir: self.golden_dir.clone(),
            work_dir: self.work_dir.clone(),
            native: Native::create_sqlite(&file)?,
            default_profile: sources::sqlite_file(path),
        };
        Ok(SqliteCase { env, dir })
    }
}

impl Drop for SqliteCase {
    fn drop(&mut self) {
        // A file that stays behind is in the work directory, on disk.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
