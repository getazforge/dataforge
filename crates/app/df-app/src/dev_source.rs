//! The one data source the app connects to until the data sources slice (DG-CON-002)
//! replaces this module: the loopback-only `dfaudit-pg-a` test container, which holds
//! synthetic data only.

use df_core::ConnectionProfile;
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretError, SecretRef, SecretStore};

const NAME: &str = "dfaudit-pg-a";
/// The container's throwaway password.
const PASSWORD: &str = "Audit_pass1!";

/// The console's initial text: statements to try against the `shop` database.
pub const SCRIPT: &str = "\
select * from sales.orders order by id;
select pg_sleep(5);
select pg_sleep(30);
select * from no_such_table;
select count(*) from sales.order_items;
";

pub fn profile() -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: NAME.to_owned(),
            engine: Engine::Postgres,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port: 55432,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
            ssl_mode: SslMode::Disable,
        },
        password: Some(SecretRef::new(NAME)),
        application_name: None,
        ssh: None,
    }
}

/// A store holding the profile's password in memory, never in the OS keychain.
pub fn secrets() -> Result<MemoryStore, SecretError> {
    let secrets = MemoryStore::default();
    secrets.set(&SecretRef::new(NAME), Secret::new(PASSWORD.to_owned()))?;
    Ok(secrets)
}
