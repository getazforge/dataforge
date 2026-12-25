//! The MySQL server: waiting for its seed, and the environment of one MySQL case.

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
        self.case_on(sources::mysql()).await
    }
}
