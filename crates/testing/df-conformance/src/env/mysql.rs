//! The MySQL server: waiting for its seed, and the environment of one MySQL case.

use std::sync::Arc;

use anyhow::{Result, bail};
use forge_secrets::SecretStore;

use super::{Env, Native, sources};

/// Waits until the server accepts connections, which a new container does only once
/// its seed is loaded.
pub(super) async fn wait_for_seed(secrets: &dyn SecretStore) -> Result<()> {
    let native = Native::connect(&sources::mysql(), secrets).await?;
    let orders = "select count(*) from information_schema.tables \
                  where table_schema = 'shop' and table_name = 'orders'";
    if native.value(orders).await? != "1" {
        bail!(
            "the MySQL seed is missing; recreate the dfaudit stack (see tests/conformance/README.md)"
        );
    }
    Ok(())
}

impl Env {
    /// The environment whose default data source and native client are on MySQL.
    pub async fn mysql_case(&self) -> Result<Env> {
        let profile = sources::mysql();
        Ok(Env {
            secrets: Arc::clone(&self.secrets),
            golden_dir: self.golden_dir.clone(),
            work_dir: self.work_dir.clone(),
            native: Native::connect(&profile, self.secrets.as_ref()).await?,
            default_profile: profile,
        })
    }
}
