use df_driver_api::{DriverError, ErrorKind, ServerInfo};

use crate::{RedisSession, error};

pub(crate) async fn read(session: &mut RedisSession) -> Result<ServerInfo, DriverError> {
    let reply = session.run(&["INFO", "server"]).await?;
    let info: String = redis::from_redis_value(reply).map_err(|_| error::unexpected("INFO"))?;
    parse(&info)
        .ok_or_else(|| DriverError::new(ErrorKind::Server, "the server did not report its version"))
}

/// Valkey also gives the version of Redis it is compatible with.
fn parse(info: &str) -> Option<ServerInfo> {
    let field = |name: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .map(|value| value.trim().to_owned())
    };
    let (product, version) = match field("valkey_version") {
        Some(version) => ("Valkey", version),
        None => ("Redis", field("redis_version")?),
    };
    Some(ServerInfo {
        product: product.to_owned(),
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_valkey_from_redis() {
        let read = |info: &str| parse(info).map(|info| (info.product, info.version));
        let is = |product: &str, version: &str| Some((product.to_owned(), version.to_owned()));
        assert_eq!(
            read("# Server\r\nredis_version:8.8.0\r\nredis_mode:standalone\r\n"),
            is("Redis", "8.8.0")
        );
        assert_eq!(
            read("redis_version:7.2.4\r\nserver_name:valkey\r\nvalkey_version:8.1.0\r\n"),
            is("Valkey", "8.1.0")
        );
        assert_eq!(read("# Server\r\n"), None);
    }
}
