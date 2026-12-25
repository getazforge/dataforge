//! The SQL Server: waiting for its seed, and the environment of one SQL Server case.

use anyhow::{Result, bail};
use forge_secrets::SecretStore;

use super::{Env, Native, compose, sources};

/// Set to leave SQL Server out of a run: its cases are reported pending and its server is
/// neither started nor reached.
const SKIP_VARIABLE: &str = "DFAUDIT_SKIP_MSSQL";

pub fn mssql_skipped() -> bool {
    std::env::var_os(SKIP_VARIABLE).is_some_and(|value| !value.is_empty())
}

/// What the server holds of the seed.
const SEED_STATE: &str = "select case \
     when object_id('shop.sales.orders') is not null then 'loaded' \
     when db_id('shop') is null then 'absent' \
     else 'incomplete' end";

/// Waits until the server accepts logins, then checks that the seed was loaded: unlike
/// the other images, this one loads nothing by itself, so the harness loads it into the
/// containers it manages.
pub(super) async fn wait_for_seed(
    secrets: &dyn SecretStore,
    manage_containers: bool,
) -> Result<()> {
    // `shop` is what may be missing, so the question is asked from `master`.
    let mut profile = sources::mssql();
    profile.config.database = "master".to_owned();
    let native = Native::connect(&profile, secrets).await?;
    let mut state = native.value(SEED_STATE).await?;
    if loads_seed(&state, manage_containers) {
        eprintln!("Loading the SQL Server seed");
        load_seed().await?;
        state = native.value(SEED_STATE).await?;
    }
    if state != "loaded" {
        bail!(
            "the SQL Server seed is missing; load it with `docker exec dfaudit-mssql \
             /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P 'Audit_pass1!' -C -I -b \
             -i /seed/mssql_shop.sql`"
        );
    }
    Ok(())
}

/// The seed drops `shop` before creating it, so it only goes where there is none: an
/// existing one, even incomplete, is left for its owner to reload.
fn loads_seed(state: &str, manage_containers: bool) -> bool {
    manage_containers && state == "absent"
}

async fn load_seed() -> Result<()> {
    let password = sources::password();
    compose::exec(
        sources::MSSQL_SERVICE,
        &[
            "/opt/mssql-tools18/bin/sqlcmd",
            "-S",
            "localhost",
            "-U",
            "sa",
            "-P",
            &password,
            "-C",
            "-I",
            "-b",
            // The compose file mounts the seed here.
            "-i",
            "/seed/mssql_shop.sql",
        ],
    )
    .await
}

impl Env {
    /// The environment whose default data source and native client are on SQL Server.
    pub async fn mssql_case(&self) -> Result<Env> {
        self.case_on(sources::mssql()).await
    }
}

#[cfg(test)]
mod tests {
    use super::loads_seed;

    #[test]
    fn seeds_only_a_managed_server_without_shop() {
        assert!(loads_seed("absent", true));
        assert!(!loads_seed("absent", false));
        assert!(!loads_seed("loaded", true));
        assert!(!loads_seed("incomplete", true));
    }
}
