//! The MySQL and MariaDB servers: waiting for their seed, which is the same, and the
//! environment of one case on either.

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use forge_secrets::SecretStore;

use super::{Env, Native, sources};

/// Waits until the server accepts connections, which a new container does only once
/// its seed is loaded.
pub(super) async fn wait_for_seed(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<()> {
    let native = Native::connect(profile, secrets).await?;
    let orders = "select count(*) from information_schema.tables \
                  where table_schema = 'shop' and table_name = 'orders'";
    if native.value(orders).await? != "1" {
        bail!(
            "the {} seed is missing; recreate the dfaudit stack (see tests/conformance/README.md)",
            profile.config.engine
        );
    }
    Ok(())
}

impl Env {
    /// The environment whose default data source and native client are on MySQL.
    pub async fn mysql_case(&self) -> Result<Env> {
        self.case_on(sources::mysql()).await
    }

    /// The same on MariaDB.
    pub async fn mariadb_case(&self) -> Result<Env> {
        self.case_on(sources::mariadb()).await
    }
}
