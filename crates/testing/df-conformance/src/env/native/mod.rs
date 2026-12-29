//! A plain `tokio-postgres`, `mysql_async`, `rusqlite`, `tiberius` or `redis` client,
//! or MongoDB's own shell, independent of DataForge's drivers, so that setup, teardown and state checks do not depend on the
//! code under test.

mod mongodb;
mod mssql;
mod redis;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use df_core::ConnectionProfile;
use df_driver_api::Engine;
use df_sql::quote;
use forge_secrets::SecretStore;
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, OptsBuilder, Row, Value};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use tokio_postgres::{Client, NoTls, SimpleQueryMessage};

/// Rows as the server prints them; `None` is NULL.
pub type TextRows = Vec<Vec<Option<String>>>;

/// A fresh container loads the seeds (a 5-million-row table) before it accepts TCP
/// connections; on a CI runner that takes a few minutes.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub enum Native {
    Postgres(Client),
    Mysql(tokio::sync::Mutex<Conn>),
    Sqlite(Mutex<Connection>),
    Mssql(Box<tokio::sync::Mutex<mssql::Client>>),
    Redis(redis::Client),
    MongoDb(mongodb::Shell),
}

impl Native {
    /// Retries until the server accepts connections, as a freshly started container
    /// needs a moment.
    pub async fn connect(profile: &ConnectionProfile, secrets: &dyn SecretStore) -> Result<Self> {
        let password = match &profile.password {
            Some(reference) => secrets.get(reference)?,
            None => None,
        };
        let password = password.as_deref().map(String::as_str);
        let started = Instant::now();
        loop {
            let attempt = match profile.config.engine {
                engine if engine.speaks_mysql() => Self::try_mysql(profile, password).await,
                Engine::SqlServer => mssql::connect(profile, password)
                    .await
                    .map(|client| Self::Mssql(Box::new(tokio::sync::Mutex::new(client)))),
                Engine::Redis => redis::connect(profile).await.map(Self::Redis),
                Engine::MongoDb => mongodb::connect(profile, password).await.map(Self::MongoDb),
                _ => Self::try_postgres(profile, password).await,
            };
            match attempt {
                Ok(native) => return Ok(native),
                Err(err) if started.elapsed() > STARTUP_TIMEOUT => {
                    return Err(err.context(format!("connecting to {}", profile.config.name)));
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    async fn try_postgres(profile: &ConnectionProfile, password: Option<&str>) -> Result<Self> {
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
        Ok(Self::Postgres(client))
    }

    async fn try_mysql(profile: &ConnectionProfile, password: Option<&str>) -> Result<Self> {
        let config = &profile.config;
        let options = OptsBuilder::default()
            .ip_or_hostname(config.host.clone())
            .tcp_port(config.port)
            .db_name(Some(config.database.clone()))
            .user(config.user.clone())
            .pass(password)
            // The published port, not the server's socket, which is in its container.
            .prefer_socket(false);
        let connection = Conn::new(options).await?;
        Ok(Self::Mysql(tokio::sync::Mutex::new(connection)))
    }

    /// Creates the database file at `path`, empty.
    pub fn create_sqlite(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)
            .with_context(|| format!("creating the database `{}`", path.display()))?;
        Ok(Self::Sqlite(Mutex::new(connection)))
    }

    /// Runs one or more statements separated by semicolons; on Redis, one
    /// command, and on MongoDB one expression.
    pub async fn batch(&self, sql: &str) -> Result<()> {
        match self {
            Self::Postgres(client) => client.batch_execute(sql).await.map_err(anyhow::Error::from),
            Self::Mysql(connection) => mysql_rows(&mut *connection.lock().await, sql)
                .await
                .map(drop),
            Self::Sqlite(connection) => lock(connection)
                .execute_batch(sql)
                .map_err(anyhow::Error::from),
            Self::Mssql(client) => mssql::rows(&mut *client.lock().await, sql).await.map(drop),
            Self::Redis(client) => redis::rows(client, sql).await.map(drop),
            Self::MongoDb(shell) => shell.rows(sql).await.map(drop),
        }
        .with_context(|| format!("running `{sql}`"))
    }

    /// The rows of the last statement in `sql`, as text. SQLite takes one statement.
    pub async fn rows(&self, sql: &str) -> Result<TextRows> {
        match self {
            Self::Postgres(client) => postgres_rows(client, sql).await,
            Self::Mysql(connection) => mysql_rows(&mut *connection.lock().await, sql).await,
            Self::Sqlite(connection) => sqlite_rows(&lock(connection), sql),
            Self::Mssql(client) => mssql::rows(&mut *client.lock().await, sql).await,
            Self::Redis(client) => redis::rows(client, sql).await,
            Self::MongoDb(shell) => shell.rows(sql).await,
        }
        .with_context(|| format!("running `{sql}`"))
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

/// A panic while the lock was held leaves the connection as usable as before.
fn lock(connection: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    connection.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn postgres_rows(client: &Client, sql: &str) -> Result<TextRows> {
    let mut rows = Vec::new();
    for message in client.simple_query(sql).await? {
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

/// Runs every statement of `sql`; the rows of the last one.
async fn mysql_rows(connection: &mut Conn, sql: &str) -> Result<TextRows> {
    let mut result = connection.query_iter(sql).await?;
    let mut last = Vec::new();
    // Reading each result in turn also surfaces the error of a later statement.
    while !result.is_empty() {
        last = result.collect::<Row>().await?;
    }
    result.drop_result().await?;
    last.into_iter()
        .map(|row| row.unwrap_raw().into_iter().map(mysql_text).collect())
        .collect()
}

/// The text protocol sends every value as bytes, or NULL.
fn mysql_text(value: Option<Value>) -> Result<Option<String>> {
    Ok(match value {
        Some(Value::Bytes(bytes)) => Some(String::from_utf8(bytes)?),
        Some(Value::NULL) => None,
        other => bail!("a state query cannot compare {other:?}"),
    })
}

fn sqlite_rows(connection: &Connection, sql: &str) -> Result<TextRows> {
    let mut statement = connection.prepare(sql)?;
    let width = statement.column_count();
    let mut found = statement.query([])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        rows.push(
            (0..width)
                .map(|i| sqlite_text(row.get_ref(i)?))
                .collect::<Result<_>>()?,
        );
    }
    Ok(rows)
}

fn sqlite_text(value: ValueRef<'_>) -> Result<Option<String>> {
    Ok(match value {
        ValueRef::Null => None,
        ValueRef::Integer(number) => Some(number.to_string()),
        // `{:?}` keeps the point of a whole number, as SQLite does.
        ValueRef::Real(number) => Some(format!("{number:?}")),
        ValueRef::Text(text) => Some(std::str::from_utf8(text)?.to_owned()),
        ValueRef::Blob(_) => bail!("a state query cannot compare a blob"),
    })
}
