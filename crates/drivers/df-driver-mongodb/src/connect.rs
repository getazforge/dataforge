use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, Properties, Property, PropertyValues, SslMode,
};
use mongodb::Client;
use mongodb::bson::doc;
use mongodb::error::Error;
use mongodb::event::EventHandler;
use mongodb::event::sdam::SdamEvent;
use mongodb::options::{ClientOptions, Credential, ServerAddress, Tls, TlsOptions};
use tokio::sync::mpsc;

use crate::link::{self, Link};
use crate::{MongoSession, error, unsupported};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The statement, what cancels it, and the crate's own requests that end cursors.
const MAX_CONNECTIONS: u32 = 4;

const AUTH_SOURCE: &str = "auth_source";

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[
    Property::CONNECT_TIMEOUT,
    Property::APPLICATION_NAME,
    Property {
        name: AUTH_SOURCE,
        description: "Database that holds the user",
        values: PropertyValues::Text,
    },
];

/// Opens a session, with a login when the configuration names a user: on the
/// `admin` database, unless a property names another.
///
/// A certificate is verified only in full, against a CA file: without one the `mongodb`
/// crate knows only the roots it bundles, not the system's. Nor can it leave out just the
/// check of the name, or check it against another name than the address it dials.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<MongoSession, DriverError> {
    let properties = Properties::check(PROPERTIES, &config.properties)?;
    let timeout = properties.connect_timeout(CONNECT_TIMEOUT);
    let mut options = options(config, &properties, password)?;
    // The crate retries a failed connection until it gives up on finding a server. The first
    // failure says why, and says it at once.
    let (failed, mut failure) = mpsc::channel(1);
    options.sdam_event_handler = Some(EventHandler::callback(move |event| {
        if let SdamEvent::ServerHeartbeatFailed(event) = event {
            // Full or closed: the first failure was already told.
            let _ = failed.try_send(event.failure);
        }
    }));
    let client = Client::with_options(options).map_err(|err| error::from_mongo(&err))?;
    if let Err(err) = log_in(&client, &mut failure, timeout).await {
        link::shut_down(client);
        return Err(err);
    }
    Ok(MongoSession {
        link: Arc::new(Link::new(client)),
        home: database(config).to_owned(),
        read_only: config.read_only,
        sent: Vec::new(),
    })
}

/// Waits until the server has answered as to someone it knows, or until `failure` says why
/// it cannot.
async fn log_in(
    client: &Client,
    failure: &mut mpsc::Receiver<Error>,
    timeout: Duration,
) -> Result<(), DriverError> {
    let admin = client.database("admin");
    // The cheapest command that a server with access control refuses to an unknown client.
    let login = admin.run_command(doc! {"listDatabases": 1, "nameOnly": true});
    let open = async {
        tokio::select! {
            biased;
            reply = login => reply.map(|_| ()),
            Some(err) = failure.recv() => Err(err),
        }
    };
    tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| error::timed_out())?
        .map_err(|err| error::from_mongo(&err))
}

/// The database of the session; as in the shell, `test` when none is named.
pub fn database(config: &ConnectionConfig) -> &str {
    match config.database.trim() {
        "" => "test",
        name => name,
    }
}

fn options(
    config: &ConnectionConfig,
    properties: &Properties<'_>,
    password: Option<&str>,
) -> Result<ClientOptions, DriverError> {
    if config.engine != Engine::MongoDb {
        return Err(unsupported(&format!(
            "the MongoDB driver cannot open a {} connection",
            config.engine
        )));
    }
    let host = config
        .host_addr
        .map_or_else(|| config.host.clone(), |address| address.to_string());
    let mut options = ClientOptions::default();
    options.hosts = vec![ServerAddress::Tcp {
        host,
        port: Some(config.port),
    }];
    // A data source names one server. Looking for the rest of its replica set would also
    // leave an SSH tunnel.
    options.direct_connection = Some(true);
    let name = properties.text(Property::APPLICATION_NAME.name);
    options.app_name = Some(name.unwrap_or("DataForge").to_owned());
    options.max_pool_size = Some(MAX_CONNECTIONS);
    let timeout = properties.connect_timeout(CONNECT_TIMEOUT);
    options.connect_timeout = Some(timeout);
    options.server_selection_timeout = Some(timeout);
    options.tls = Some(tls(config)?);
    let source = properties.text(AUTH_SOURCE).unwrap_or("admin");
    options.credential = credential(config, source, password);
    Ok(options)
}

fn credential(
    config: &ConnectionConfig,
    source: &str,
    password: Option<&str>,
) -> Option<Credential> {
    let user = config.user.as_deref().filter(|user| !user.is_empty())?;
    let mut credential = Credential::default();
    credential.username = Some(user.to_owned());
    credential.password = Some(password.unwrap_or_default().to_owned());
    credential.source = Some(source.to_owned());
    Some(credential)
}

fn tls(config: &ConnectionConfig) -> Result<Tls, DriverError> {
    let mut options = TlsOptions::default();
    match &config.ssl_mode {
        SslMode::Disable => return Ok(Tls::Disabled),
        SslMode::Require => options.allow_invalid_certificates = Some(true),
        SslMode::VerifyCa { .. } => {
            return Err(unsupported(
                "the MongoDB driver cannot verify a certificate without its name; use verify-full",
            ));
        }
        SslMode::VerifyFull { root_cert: None } => {
            return Err(unsupported(
                "verifying the certificate against the system's roots is not supported; \
                 choose a CA file",
            ));
        }
        SslMode::VerifyFull { .. } if config.host_addr.is_some() => {
            return Err(unsupported(
                "the MongoDB driver cannot verify a certificate through a tunnel",
            ));
        }
        SslMode::VerifyFull { root_cert } => options.ca_file_path = root_cert.clone(),
    }
    Ok(Tls::Enabled(options))
}

#[cfg(test)]
mod tests {
    use std::net::Ipv6Addr;
    use std::path::PathBuf;

    use df_driver_api::ErrorKind;

    use super::*;

    fn options(
        config: &ConnectionConfig,
        password: Option<&str>,
    ) -> Result<ClientOptions, DriverError> {
        let properties = Properties::check(PROPERTIES, &config.properties)?;
        super::options(config, &properties, password)
    }

    fn config() -> ConnectionConfig {
        ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::MongoDb,
            host: "docs.internal".to_owned(),
            host_addr: None,
            port: 27017,
            database: String::new(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        }
    }

    fn verify_full() -> SslMode {
        SslMode::VerifyFull {
            root_cert: Some(PathBuf::from("ca.pem")),
        }
    }

    #[test]
    fn a_host_address_is_dialled_instead_of_the_host() {
        let mut config = config();
        let dialled = |config: &ConnectionConfig| options(config, None).unwrap().hosts;
        let address = |host: &str| {
            vec![ServerAddress::Tcp {
                host: host.to_owned(),
                port: Some(27017),
            }]
        };
        assert_eq!(dialled(&config), address("docs.internal"));
        config.host_addr = Some(Ipv6Addr::LOCALHOST.into());
        assert_eq!(dialled(&config), address("::1"));
    }

    #[test]
    fn logs_in_only_as_a_user() {
        let login = |user: Option<&str>, password: Option<&str>| {
            let mut config = config();
            config.user = user.map(str::to_owned);
            let credential = options(&config, password).unwrap().credential?;
            Some((credential.username?, credential.password?))
        };
        let some = |user: &str, password: &str| Some((user.to_owned(), password.to_owned()));
        assert_eq!(login(None, Some("p")), None);
        assert_eq!(login(Some(""), Some("p")), None);
        assert_eq!(login(Some("ann"), Some("p@:/")), some("ann", "p@:/"));
        assert_eq!(login(Some("ann"), None), some("ann", ""));
    }

    #[test]
    fn logs_in_on_the_database_a_property_names() {
        let mut config = config();
        config.user = Some("ann".to_owned());
        let source = |config: &ConnectionConfig| {
            let credential = options(config, None).unwrap().credential.unwrap();
            credential.source.unwrap()
        };
        assert_eq!(source(&config), "admin");
        config.properties = vec![(AUTH_SOURCE.to_owned(), "shop".to_owned())];
        assert_eq!(source(&config), "shop");
    }

    #[test]
    fn a_session_without_a_database_is_on_test() {
        let mut config = config();
        assert_eq!(database(&config), "test");
        config.database = "shop".to_owned();
        assert_eq!(database(&config), "shop");
    }

    #[test]
    fn encrypts_and_verifies_as_asked() {
        let tls = |ssl_mode: SslMode| {
            let mut config = config();
            config.ssl_mode = ssl_mode;
            match options(&config, None).unwrap().tls {
                Some(Tls::Enabled(options)) => {
                    Some((options.allow_invalid_certificates, options.ca_file_path))
                }
                _ => None,
            }
        };
        assert_eq!(tls(SslMode::Disable), None);
        assert_eq!(tls(SslMode::Require), Some((Some(true), None)));
        assert_eq!(tls(verify_full()), Some((None, Some("ca.pem".into()))));
    }

    #[test]
    fn refuses_what_it_cannot_hold_to() {
        let refused = |change: fn(&mut ConnectionConfig)| {
            let mut config = config();
            change(&mut config);
            options(&config, None).err().map(|err| err.kind)
        };
        let unsupported = Some(ErrorKind::Unsupported);
        assert_eq!(refused(|c| c.engine = Engine::Redis), unsupported);
        let ca = |c: &mut ConnectionConfig| c.ssl_mode = SslMode::VerifyCa { root_cert: None };
        assert_eq!(refused(ca), unsupported);
        let system = |c: &mut ConnectionConfig| {
            c.ssl_mode = SslMode::VerifyFull { root_cert: None };
        };
        assert_eq!(refused(system), unsupported);
        let property = |c: &mut ConnectionConfig| {
            c.properties = vec![("tlsInsecure".to_owned(), "true".to_owned())];
        };
        assert_eq!(refused(property), unsupported);
        let tunnel = |c: &mut ConnectionConfig| {
            c.ssl_mode = verify_full();
            c.host_addr = Some(Ipv6Addr::LOCALHOST.into());
        };
        assert_eq!(refused(tunnel), unsupported);
    }
}
