use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, ErrorKind, Properties, Property, SslMode,
};
use redis::{
    Client, ConnectionAddr, IntoConnectionInfo, ProtocolVersion, RedisConnectionInfo, cmd,
};

use crate::link::Link;
use crate::{RedisSession, error, unsupported};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[Property::CONNECT_TIMEOUT];

/// Opens a session without credentials, with a password alone, or with a user and a
/// password.
///
/// TLS is not supported yet, and a configuration that asks for it is refused rather than
/// sent in plain text. A read-only one is refused too: Redis has no read-only session, so
/// the server could not be made to hold to it.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<RedisSession, DriverError> {
    let properties = Properties::check(PROPERTIES, &config.properties)?;
    let timeout = properties.connect_timeout(CONNECT_TIMEOUT);
    let database = database(config)?;
    let client = client(config, password, database)?;
    let open = async {
        let mut connection = error::connected(&client).await?;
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
        .map_err(|_| error::timed_out())??;
    let database = database.to_string();
    Ok(RedisSession {
        link: Arc::new(Link::new(client, connection, id)),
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

fn client(
    config: &ConnectionConfig,
    password: Option<&str>,
    database: u32,
) -> Result<Client, DriverError> {
    if config.engine != Engine::Redis {
        return Err(unsupported(&format!(
            "the Redis driver cannot open a {} connection",
            config.engine
        )));
    }
    if config.ssl_mode != SslMode::Disable {
        return Err(unsupported("the Redis driver does not support TLS yet"));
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
    let address = config
        .host_addr
        .map_or_else(|| config.host.clone(), |address| address.to_string());
    let info = ConnectionAddr::Tcp(address, config.port)
        .into_connection_info()
        .map_err(|err| error::from_redis(&err))?
        .set_redis_settings(login);
    Client::open(info).map_err(|err| DriverError::new(ErrorKind::Connection, err.to_string()))
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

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
        }
    }

    #[test]
    fn a_host_address_is_dialled_instead_of_the_host() {
        let mut config = config();
        let dialled = |config: &ConnectionConfig| {
            let client = client(config, None, 0).unwrap();
            client.get_connection_info().addr().to_string()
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
            let client = client(&config, password, 0).unwrap();
            let login = client.get_connection_info().redis_settings().clone();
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
            client(&config, None, 0).err().map(|err| err.kind)
        };
        let unsupported = Some(ErrorKind::Unsupported);
        assert_eq!(refused(|c| c.engine = Engine::MySql), unsupported);
        assert_eq!(refused(|c| c.read_only = true), unsupported);
        assert_eq!(refused(|c| c.ssl_mode = SslMode::Require), unsupported);
    }
}
