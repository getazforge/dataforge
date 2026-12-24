//! The SQL Server side of the native client, on `tiberius` itself.

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use tiberius::{AuthMethod, ColumnData, Config, EncryptionLevel};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use super::TextRows;

pub type Client = tiberius::Client<Compat<TcpStream>>;

pub(super) async fn connect(profile: &ConnectionProfile, password: Option<&str>) -> Result<Client> {
    let config = &profile.config;
    let mut options = Config::new();
    options.host(&config.host);
    options.port(config.port);
    options.database(&config.database);
    options.authentication(AuthMethod::sql_server(
        config.user.as_deref().unwrap_or_default(),
        password.unwrap_or_default(),
    ));
    // The container's certificate is self-signed; the login is encrypted all the same.
    options.encryption(EncryptionLevel::Off);
    options.trust_cert();
    let tcp = TcpStream::connect((config.host.as_str(), config.port)).await?;
    tcp.set_nodelay(true)?;
    Ok(Client::connect(options, tcp.compat_write()).await?)
}

/// Runs `sql` as one batch; the rows of its last result set.
pub(super) async fn rows(client: &mut Client, sql: &str) -> Result<TextRows> {
    // Reading every result also surfaces the error of a later statement.
    let mut results = client.simple_query(sql).await?.into_results().await?;
    results
        .pop()
        .unwrap_or_default()
        .into_iter()
        .map(|row| row.into_iter().map(text).collect())
        .collect()
}

fn text(value: ColumnData<'static>) -> Result<Option<String>> {
    Ok(match value {
        ColumnData::U8(number) => number.map(|n| n.to_string()),
        ColumnData::I16(number) => number.map(|n| n.to_string()),
        ColumnData::I32(number) => number.map(|n| n.to_string()),
        ColumnData::I64(number) => number.map(|n| n.to_string()),
        ColumnData::String(string) => string.map(|s| s.into_owned()),
        other => bail!("a state query cannot compare {other:?}"),
    })
}
