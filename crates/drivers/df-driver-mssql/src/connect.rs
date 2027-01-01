use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, ErrorKind, Properties, Property, SslMode,
};
use tiberius::{AuthMethod, Config, EncryptionLevel};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

use crate::link::{Client, Link};
use crate::{MssqlSession, error};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The properties [`connect`] takes.
pub const PROPERTIES: &[Property] = &[Property::CONNECT_TIMEOUT, Property::APPLICATION_NAME];

/// Opens a session with a SQL Server login.
///
/// [`SslMode::Disable`] encrypts the login only, which SQL Server always does;
/// [`SslMode::Require`] encrypts the whole connection. Neither checks the certificate.
/// [`SslMode::VerifyFull`] also checks it, and that it names the host, against the
/// system's roots and the CA file when there is one; a server that declines to encrypt is
/// refused. [`SslMode::VerifyCa`] is refused: the name cannot be left out. A read-only
/// configuration is refused too: SQL Server has no read-only session, so the server could
/// not be made to hold to it.
pub async fn connect(
    config: &ConnectionConfig,
    password: Option<&str>,
) -> Result<MssqlSession, DriverError> {
    let properties = Properties::check(PROPERTIES, &config.properties)?;
    let timeout = properties.connect_timeout(CONNECT_TIMEOUT);
    let options = options(config, &properties, password)?;
    let address = config
        .host_addr
        .map_or_else(|| config.host.clone(), |address| address.to_string());
    let (client, link) = tokio::time::timeout(timeout, open(options, &address, config.port))
        .await
        .map_err(|_| DriverError::new(ErrorKind::Connection, "the connection timed out"))??;
    Ok(MssqlSession {
        client: Some(client),
        link: Arc::new(link),
        sent: Vec::new(),
    })
}

fn options(
    config: &ConnectionConfig,
    properties: &Properties<'_>,
    password: Option<&str>,
) -> Result<Config, DriverError> {
    let unsupported = |what: String| Err(DriverError::new(ErrorKind::Unsupported, what));
    if config.engine != Engine::SqlServer {
        return unsupported(format!(
            "the SQL Server driver cannot open a {} connection",
            config.engine
        ));
    }
    if config.read_only {
        return unsupported("the SQL Server driver does not support read-only sessions".to_owned());
    }
    if matches!(config.ssl_mode, SslMode::VerifyCa { .. }) {
        return unsupported(
            "the SQL Server driver cannot verify a certificate without its name; use verify-full"
                .to_owned(),
        );
    }
    let mut options = Config::new();
    // The TLS server name; what is dialled is chosen by the caller.
    options.host(&config.host);
    options.port(config.port);
    if !config.database.is_empty() {
        options.database(&config.database);
    }
    options.application_name(
        properties
            .text(Property::APPLICATION_NAME.name)
            .unwrap_or("DataForge"),
    );
    options.authentication(AuthMethod::sql_server(
        config.user.as_deref().unwrap_or_default(),
        password.unwrap_or_default(),
    ));
    options.encryption(match config.ssl_mode {
        SslMode::Disable => EncryptionLevel::Off,
        _ => EncryptionLevel::Required,
    });
    match &config.ssl_mode {
        // Not calling `trust_cert` leaves tiberius checking the chain and the name.
        SslMode::VerifyFull { root_cert } => {
            if let Some(path) = root_cert {
                options.trust_cert_ca(path.display());
            }
        }
        _ => options.trust_cert(),
    }
    // Statements run as long as they need; the user cancels them.
    options.command_timeout(None);
    Ok(options)
}

async fn open(options: Config, address: &str, port: u16) -> Result<(Client, Link), DriverError> {
    let lost = |e: std::io::Error| DriverError::new(ErrorKind::Connection, e.to_string());
    let tcp = TcpStream::connect((address, port)).await.map_err(lost)?;
    tcp.set_nodelay(true).map_err(lost)?;
    let tcp = tcp.into_std().map_err(lost)?;
    let link = Link::new(tcp.try_clone().map_err(lost)?);
    let tcp = TcpStream::from_std(tcp).map_err(lost)?;
    let client = Client::connect(options, tcp.compat_write())
        .await
        .map_err(error::from_connect)?;
    Ok((client, link))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::net::TcpListener;

    use super::*;

    fn config(port: u16) -> ConnectionConfig {
        ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::SqlServer,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port,
            database: "shop".to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        }
    }

    #[tokio::test]
    async fn refuses_what_it_cannot_honour_before_opening_a_socket() -> io::Result<()> {
        // A listener that is never served: a connection attempt would wait in its queue.
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let refused = [
            ConnectionConfig {
                ssl_mode: SslMode::VerifyCa { root_cert: None },
                ..config(port)
            },
            ConnectionConfig {
                read_only: true,
                ..config(port)
            },
            ConnectionConfig {
                properties: vec![("TrustServerCertificate".to_owned(), "true".to_owned())],
                ..config(port)
            },
            ConnectionConfig {
                engine: Engine::MySql,
                ..config(port)
            },
        ];
        for config in refused {
            let kind = connect(&config, None).await.err().map(|err| err.kind);

            assert_eq!(kind, Some(ErrorKind::Unsupported));
            let accepted = listener.accept().map_err(|err| err.kind());
            assert!(matches!(accepted, Err(io::ErrorKind::WouldBlock)));
        }
        Ok(())
    }

    #[test]
    fn only_verify_full_has_the_certificate_checked() -> Result<(), DriverError> {
        let described = |ssl_mode: SslMode| {
            let config = ConnectionConfig {
                ssl_mode,
                ..config(1433)
            };
            let properties = Properties::check(PROPERTIES, &[])?;
            // tiberius shows its settings only through `Debug`.
            options(&config, &properties, None).map(|options| format!("{options:?}"))
        };
        for (mode, encryption) in [(SslMode::Disable, "Off"), (SslMode::Require, "Required")] {
            let options = described(mode)?;
            assert!(
                options.contains(&format!("encryption: {encryption},")),
                "{options}"
            );
            assert!(options.contains("bypass: true"), "{options}");
        }
        let system = described(SslMode::VerifyFull { root_cert: None })?;
        assert!(system.contains("encryption: Required,"), "{system}");
        assert!(
            system.contains("source: Native, extra_cas: [], bypass: false"),
            "{system}"
        );
        let file = described(SslMode::VerifyFull {
            root_cert: Some("ca.pem".into()),
        })?;
        assert!(
            file.contains(r#"extra_cas: [File("ca.pem")], bypass: false"#),
            "{file}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_connection_error() -> io::Result<()> {
        // A port that was just released: nothing listens there.
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();

        let kind = connect(&config(port), None).await.err().map(|err| err.kind);

        assert_eq!(kind, Some(ErrorKind::Connection));
        Ok(())
    }
}
