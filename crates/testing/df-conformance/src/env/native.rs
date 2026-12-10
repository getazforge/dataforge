//! A plain `tokio-postgres` client, independent of DataForge's driver, so that setup,
//! teardown and state checks do not depend on the code under test.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use df_core::ConnectionProfile;
use df_sql::quote;
use forge_secrets::SecretStore;
use tokio_postgres::{Client, NoTls, SimpleQueryMessage};

/// Rows as the server prints them; `None` is NULL.
pub type TextRows = Vec<Vec<Option<String>>>;

/// A fresh container loads the seeds (a 5-million-row table) before it accepts TCP
/// connections; on a CI runner that takes a few minutes.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub struct Native {
    client: Client,
}

impl Native {
    /// Retries until the server accepts connections, as a freshly started container
    /// needs a moment.
    pub async fn connect(profile: &ConnectionProfile, secrets: &dyn SecretStore) -> Result<Self> {
        let password = match &profile.password {
            Some(reference) => secrets.get(reference)?,
            None => None,
        };
        let started = Instant::now();
        loop {
            match Self::try_connect(profile, password.as_deref().map(String::as_str)).await {
                Ok(native) => return Ok(native),
                Err(err) if started.elapsed() > STARTUP_TIMEOUT => {
                    return Err(err.context(format!("connecting to {}", profile.config.name)));
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    async fn try_connect(profile: &ConnectionProfile, password: Option<&str>) -> Result<Self> {
        let config = &profile.config;
        let mut pg = tokio_postgres::Config::new();
        pg.host(&config.host)
            .port(config.port)
            .dbname(&config.database);
        if let Some(user) = &config.user {
            pg.user(user);
        }
        if let Some(password) = password {
            pg.password(password);
        }
        let (client, connection) = pg.connect(NoTls).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(Self { client })
    }

    /// Runs one or more statements separated by semicolons.
    pub async fn batch(&self, sql: &str) -> Result<()> {
        self.client
            .batch_execute(sql)
            .await
            .with_context(|| format!("running `{sql}`"))
    }

    /// The rows of the last statement in `sql`, as text.
    pub async fn rows(&self, sql: &str) -> Result<TextRows> {
        let mut rows = Vec::new();
        for message in self
            .client
            .simple_query(sql)
            .await
            .with_context(|| format!("running `{sql}`"))?
        {
            if let SimpleQueryMessage::Row(row) = message {
                rows.push(
                    (0..row.len())
                        .map(|i| row.get(i).map(str::to_owned))
                        .collect(),
                );
            }
        }
        Ok(rows)
    }

    /// The single value of a one-row, one-column query.
    pub async fn value(&self, sql: &str) -> Result<String> {
        match self.rows(sql).await?.as_slice() {
            [row] => match row.as_slice() {
                [Some(value)] => Ok(value.clone()),
                _ => bail!("`{sql}` did not return one non-null value"),
            },
            _ => bail!("`{sql}` did not return exactly one row"),
        }
    }

    pub async fn has_relation(&self, name: &str) -> Result<bool> {
        let sql = format!("select to_regclass({}) is not null", quote::literal(name));
        Ok(self.value(&sql).await? == "t")
    }

    /// Primary-key columns of `schema.table`, in key order.
    pub async fn primary_key(&self, schema: &str, table: &str) -> Result<Vec<String>> {
        let sql = format!(
            "select a.attname from pg_index i \
             join pg_attribute a on a.attrelid = i.indrelid and a.attnum = any(i.indkey) \
             where i.indisprimary and i.indrelid = {}::regclass \
             order by array_position(i.indkey::int2[], a.attnum)",
            quote::literal(&quote::qualified(schema, table))
        );
        Ok(self
            .rows(&sql)
            .await?
            .into_iter()
            .filter_map(|row| row.into_iter().next().flatten())
            .collect())
    }
}
