//! The SQL Server: waiting for its seed, and the environment of one SQL Server case.

use anyhow::{Result, bail};
use forge_secrets::SecretStore;

use super::{Env, Native, sources};

/// Set to leave SQL Server out of a run: its cases are reported pending and its server is
/// neither started nor reached.
const SKIP_VARIABLE: &str = "DFAUDIT_SKIP_MSSQL";

pub fn mssql_skipped() -> bool {
    std::env::var_os(SKIP_VARIABLE).is_some_and(|value| !value.is_empty())
}

/// Waits until the server accepts logins, then checks that the seed was loaded: unlike
/// the other images, this one loads nothing by itself.
pub(super) async fn wait_for_seed(secrets: &dyn SecretStore) -> Result<()> {
    // `shop` is what may be missing, so the question is asked from `master`.
    let mut profile = sources::mssql();
    profile.config.database = "master".to_owned();
    let native = Native::connect(&profile, secrets).await?;
    let orders = "select case when object_id('shop.sales.orders') is null then 0 else 1 end";
    if native.value(orders).await? != "1" {
        bail!(
            "the SQL Server seed is missing; load it with `docker exec dfaudit-mssql \
             /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P 'Audit_pass1!' -C -I -b \
             -i /seed/mssql_shop.sql`"
        );
    }
    Ok(())
}

impl Env {
    /// The environment whose default data source and native client are on SQL Server.
    pub async fn mssql_case(&self) -> Result<Env> {
        self.case_on(sources::mssql()).await
    }
}
