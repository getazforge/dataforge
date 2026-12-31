//! The isolation level of a tab's session: which ones an engine has, and what sets one.

use df_driver_api::{DriverError, Engine};

use super::tab::QueryTab;
use crate::CoreError;

/// How much a session's transactions see of the others'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Isolation {
    /// The one a new session starts with.
    #[default]
    DatabaseDefault,
    ReadUncommitted,
    ReadCommitted,
    RepeatableRead,
    Serializable,
}

/// The levels a session of `engine` can be set to; empty where there is no choice.
pub fn isolation_levels(engine: Engine) -> &'static [Isolation] {
    use Isolation::{
        DatabaseDefault, ReadCommitted, ReadUncommitted, RepeatableRead, Serializable,
    };
    match engine {
        // PostgreSQL takes `read uncommitted` and runs it as `read committed`.
        Engine::Postgres => &[DatabaseDefault, ReadCommitted, RepeatableRead, Serializable],
        Engine::MySql | Engine::MariaDb | Engine::SqlServer => &[
            DatabaseDefault,
            ReadUncommitted,
            ReadCommitted,
            RepeatableRead,
            Serializable,
        ],
        Engine::Sqlite | Engine::MongoDb | Engine::Redis => &[],
    }
}

/// What sets the level of a session; `None` where there is no choice.
fn isolation_statement(engine: Engine, level: Isolation) -> Option<String> {
    let name = match level {
        Isolation::DatabaseDefault => return default_statement(engine).map(str::to_owned),
        Isolation::ReadUncommitted => "read uncommitted",
        Isolation::ReadCommitted => "read committed",
        Isolation::RepeatableRead => "repeatable read",
        Isolation::Serializable => "serializable",
    };
    let set = match engine {
        Engine::Postgres => "set session characteristics as transaction",
        Engine::MySql | Engine::MariaDb => "set session transaction",
        Engine::SqlServer => "set transaction",
        Engine::Sqlite | Engine::MongoDb | Engine::Redis => return None,
    };
    Some(format!("{set} isolation level {name}"))
}

/// What gives a session back the level it started with, after another was chosen.
fn default_statement(engine: Engine) -> Option<&'static str> {
    match engine {
        Engine::Postgres => Some("reset default_transaction_isolation"),
        Engine::MySql => Some("set @@session.transaction_isolation = default"),
        // MariaDB before 11.1 knows the variable by this name only.
        Engine::MariaDb => Some("set @@session.tx_isolation = default"),
        // SQL Server has no word for it, and every session starts with this one.
        Engine::SqlServer => Some("set transaction isolation level read committed"),
        Engine::Sqlite | Engine::MongoDb | Engine::Redis => None,
    }
}

impl QueryTab {
    /// Changes the level of the session, sent before its next statement. Refused inside
    /// a transaction, which would go on at the level it began with.
    pub fn set_isolation(&mut self, level: Isolation) -> Result<(), CoreError> {
        if level == self.isolation {
            return Ok(());
        }
        if self.tx_state().is_open() {
            return Err(CoreError::TransactionOpen);
        }
        self.isolation = level;
        self.isolation_unsent = true;
        Ok(())
    }

    /// Sends a level chosen since the last statement, outside a transaction: PostgreSQL
    /// would forget it with a rollback.
    pub(super) async fn send_isolation(&mut self) -> Result<(), DriverError> {
        if !self.isolation_unsent || self.state.is_open() {
            return Ok(());
        }
        if let Some(sql) = isolation_statement(self.engine, self.isolation) {
            self.session.execute(&sql, 0).await?;
        }
        self.isolation_unsent = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::TxMode;
    use super::super::scripted::scripted_tab;
    use super::*;

    #[test]
    fn writes_each_level_as_its_engine_does() {
        let written = |engine, level| isolation_statement(engine, level).unwrap();
        assert_eq!(
            written(Engine::Postgres, Isolation::Serializable),
            "set session characteristics as transaction isolation level serializable"
        );
        for engine in [Engine::MySql, Engine::MariaDb] {
            assert_eq!(
                written(engine, Isolation::ReadUncommitted),
                "set session transaction isolation level read uncommitted"
            );
        }
        assert_eq!(
            written(Engine::SqlServer, Isolation::RepeatableRead),
            "set transaction isolation level repeatable read"
        );
        assert_eq!(
            written(Engine::Postgres, Isolation::DatabaseDefault),
            "reset default_transaction_isolation"
        );
        assert_eq!(
            written(Engine::MySql, Isolation::DatabaseDefault),
            "set @@session.transaction_isolation = default"
        );
        assert_eq!(
            written(Engine::MariaDb, Isolation::DatabaseDefault),
            "set @@session.tx_isolation = default"
        );
        assert_eq!(
            written(Engine::SqlServer, Isolation::DatabaseDefault),
            "set transaction isolation level read committed"
        );
        for engine in [Engine::Sqlite, Engine::MongoDb, Engine::Redis] {
            assert!(isolation_levels(engine).is_empty(), "{engine}");
            assert_eq!(isolation_statement(engine, Isolation::Serializable), None);
        }
    }

    #[tokio::test]
    async fn sends_a_chosen_level_once_before_the_transaction_it_is_for() {
        let mut tab = scripted_tab(Engine::Postgres, TxMode::Manual, &[]);
        let level = "set session characteristics as transaction isolation level serializable";
        let run = async |tab: &mut QueryTab| {
            tab.run_statement("select 1", &Default::default()).await;
            tab.take_sent()
        };
        assert_eq!(run(&mut tab).await, ["begin", "select 1"]);
        assert!(tab.set_isolation(Isolation::Serializable).is_err());
        tab.rollback().await.unwrap();
        tab.take_sent();
        tab.set_isolation(Isolation::Serializable).unwrap();
        assert_eq!(run(&mut tab).await, [level, "begin", "select 1"]);
        assert_eq!(run(&mut tab).await, ["select 1"]);
    }
}
