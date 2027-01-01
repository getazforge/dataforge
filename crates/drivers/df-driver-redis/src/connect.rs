use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, Engine, Properties, Property, SslMode};
use redis::{ProtocolVersion, RedisConnectionInfo, cmd};

use crate::dial::Dialer;
use crate::link::Link;
use crate::{RedisSession, error, unsupported};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[Property::CONNECT_TIMEOUT];

/// Opens a session without credentials, with a password alone, or with a user and a
/// password.
///
/// A read-only configuration is refused: Redis has no read-only session, so the server
/// could not be made to hold to it.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<RedisSession, DriverError> {
    let properties = Properties::check(PROPERTIES, &config.properties)?;
    let timeout = properties.connect_timeout(CONNECT_TIMEOUT);
    let database = database(config)?;
    let dialer = dialer(config, password, database)?;
    let open = async {
        let mut connection = dialer.connect().await?;
        // The first command that needs a login: a server that asks for one refuses it.
        let id = cmd("CLIENT").arg("ID").query_async(&mut connection).await;
        let id = match id {
            Ok(id) => Some(id),
            // An old server, or a user without the right to ask: only Stop needs it.
            Err(err) if matches!(err.code(), Some("ERR" | "NOPERM")) => None,
            Err(err) => return Err(error::from_redis(&err)),
        };
        Ok((connection, id))
    };
    let (connection, id) = tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| timed_out(config))??;
    let database = database.to_string();
    Ok(RedisSession {
        link: Arc::new(Link::new(dialer, connection, id)),
        home: database.clone(),
        selected: Some(database),
        sent: Vec::new(),
    })
}

/// The number of the database; the first when none is named.
fn database(config: &ConnectionConfig) -> Result<u32, DriverError> {
    match config.database.trim() {
        "" => Ok(0),
        name => name.parse().map_err(|_| {
            unsupported(&format!(
                "Redis databases are numbered: `{name}` is not a number"
            ))
        }),
    }
}

/// A server without TLS may wait for the rest of a command it cannot read.
fn timed_out(config: &ConnectionConfig) -> DriverError {
    let mut err = error::timed_out();
    if config.ssl_mode != SslMode::Disable {
        err.message += "; the server may not support TLS";
    }
    err
}

fn dialer(
    config: &ConnectionConfig,
    password: Option<&str>,
    database: u32,
) -> Result<Dialer, DriverError> {
    if config.engine != Engine::Redis {
        return Err(unsupported(&format!(
            "the Redis driver cannot open a {} connection",
            config.engine
        )));
    }
    if config.read_only {
        return Err(unsupported(
            "the Redis driver does not support read-only sessions",
        ));
    }
    let mut login = RedisConnectionInfo::default()
        .set_db(database.into())
        .set_protocol(ProtocolVersion::RESP2)
        .set_lib_name("DataForge", crate::VERSION);
    let user = config.user.as_deref().filter(|user| !user.is_empty());
    if let Some(user) = user {
        login = login.set_username(user);
    }
    // Without a password the client would leave the user out and log in as the default one.
    if let Some(password) = password.or(user.map(|_| "")) {
        login = login.set_password(password);
    }
    Dialer::new(config, login)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use df_driver_api::ErrorKind;

    use super::*;

    fn config() -> ConnectionConfig {
        ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Redis,
            host: "cache.internal".to_owned(),
            host_addr: None,
            port: 6379,
            database: String::new(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        }
    }

    #[test]
    fn a_host_address_is_dialled_instead_of_the_host() {
        let mut config = config();
        let dialled = |config: &ConnectionConfig| {
            let dialer = dialer(config, None, 0).unwrap();
            format!("{}:{}", dialer.address, dialer.port)
        };
        assert_eq!(dialled(&config), "cache.internal:6379");
        config.host_addr = Some(Ipv4Addr::LOCALHOST.into());
        assert_eq!(dialled(&config), "127.0.0.1:6379");
    }

    #[test]
    fn logs_in_with_what_it_is_given() {
        let login = |user: Option<&str>, password: Option<&str>| {
            let mut config = config();
            config.user = user.map(str::to_owned);
            let login = dialer(&config, password, 0).unwrap().login;
            let text = |text: Option<&str>| text.map(str::to_owned);
            (text(login.username()), text(login.password()))
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(login(None, None), (None, None));
        assert_eq!(login(Some(""), None), (None, None));
        assert_eq!(login(None, Some("p")), (None, some("p")));
        assert_eq!(login(Some("ann"), Some("p")), (some("ann"), some("p")));
        assert_eq!(login(Some("ann"), None), (some("ann"), some("")));
    }

    #[test]
    fn a_database_is_a_number() {
        for (name, number) in [("", Some(0)), ("3", Some(3)), ("shop", None), ("-1", None)] {
            let mut config = config();
            config.database = name.to_owned();
            assert_eq!(database(&config).ok(), number, "{name}");
        }
    }

    #[test]
    fn refuses_what_it_cannot_hold_to() {
        let refused = |change: fn(&mut ConnectionConfig)| {
            let mut config = config();
            change(&mut config);
            dialer(&config, None, 0).err().map(|err| err.kind)
        };
        let unsupported = Some(ErrorKind::Unsupported);
        assert_eq!(refused(|c| c.engine = Engine::MySql), unsupported);
        assert_eq!(refused(|c| c.read_only = true), unsupported);
    }
}
