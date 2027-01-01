use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use df_driver_api::{Canceller, ConnectionConfig, DriverError, Engine, ExecOutcome, Session};

use super::close::{CloseAnswer, CloseOutcome, ClosePrompt};
use super::current_schema::home_schema;
use super::isolation::Isolation;
use super::transaction::{
    TxMode, TxState, after_failed_commit, begin_statement, rollback_statement, state_after_failure,
};
use crate::CoreError;

/// Values of a statement's `:name` parameters; `None` is NULL.
pub type ParamValues = BTreeMap<String, Option<String>>;

/// A query tab: one session, its transaction mode, isolation level and state.
#[derive(Debug)]
pub struct QueryTab {
    pub(super) session: Box<dyn Session>,
    connection: String,
    /// Decides how the schema is switched and what a failed commit leaves behind.
    pub(super) engine: Engine,
    pub(super) read_only: bool,
    pub(super) mode: TxMode,
    pub(super) state: TxState,
    pub(super) isolation: Isolation,
    /// Whether the session has yet to be told of `isolation`.
    pub(super) isolation_unsent: bool,
    /// The schema last switched to, or a MySQL connection's database; `None` while the
    /// server's default applies.
    pub(super) current_schema: Option<String>,
}

/// One statement of a run: its output entry.
#[derive(Debug)]
pub struct StatementResult {
    pub sql: String,
    /// Byte range of the statement in the script it came from.
    pub span: Range<usize>,
    /// 1-based line of the script where the statement starts.
    pub line: usize,
    pub outcome: Result<ExecOutcome, CoreError>,
    pub started_at: SystemTime,
    pub elapsed: Duration,
    /// Messages the server raised while it ran, such as `raise notice`.
    pub notices: Vec<String>,
}

impl QueryTab {
    /// The tab takes its display name, used in prompts, and its read-only option from
    /// `connection`.
    pub fn new(session: Box<dyn Session>, connection: &ConnectionConfig, mode: TxMode) -> Self {
        Self {
            session,
            connection: connection.name.clone(),
            engine: connection.engine,
            read_only: connection.read_only,
            mode,
            state: TxState::Idle,
            isolation: Isolation::default(),
            isolation_unsent: false,
            current_schema: home_schema(connection),
        }
    }

    /// False once the data source is disconnected or the connection is lost.
    pub fn is_connected(&self) -> bool {
        !self.session.closer().is_closed()
    }

    /// Changes who ends transactions. An open one is never committed for the user, so
    /// going back to `Auto` is refused until it ends.
    pub fn set_tx_mode(&mut self, mode: TxMode) -> Result<(), CoreError> {
        check_mode_change(self.mode, mode, self.tx_state())?;
        self.mode = mode;
        Ok(())
    }

    /// A transaction does not outlive its connection: the server rolls it back.
    pub fn tx_state(&self) -> TxState {
        if self.is_connected() {
            self.state
        } else {
            TxState::Idle
        }
    }

    /// Stores the open transaction. A failed one is refused: PostgreSQL would answer by
    /// rolling it back, without an error.
    pub async fn commit(&mut self) -> Result<(), CoreError> {
        // Not `tx_state`: with the connection lost that reads `Idle`, and the user
        // would be told it was stored. Sending the commit reports the loss.
        match self.state {
            TxState::Idle => return Ok(()),
            TxState::Failed => return Err(CoreError::TransactionFailed),
            TxState::InTransaction => {}
        }
        if let Err(err) = self.session.execute("commit", 0).await {
            self.state = after_failed_commit(self.engine, self.state);
            return Err(match self.ask_after_failure().await {
                true => CoreError::RolledBackByServer(err.into()),
                false => err.into(),
            });
        }
        self.state = TxState::Idle;
        // A T-SQL commit ends one level of nested transactions only.
        self.ask_after_failure().await;
        Ok(())
    }

    pub async fn rollback(&mut self) -> Result<(), DriverError> {
        if self.state.is_open() {
            self.session
                .execute(rollback_statement(self.engine), 0)
                .await?;
            self.state = TxState::Idle;
        }
        Ok(())
    }

    /// Takes the server's word for the transaction, where it gives one; true if it says
    /// there is none.
    pub(crate) async fn ask_after_failure(&mut self) -> bool {
        let Some(state) = state_after_failure(&mut *self.session, self.engine).await else {
            return false;
        };
        self.state = state;
        state == TxState::Idle
    }

    /// Stops the running statement; the session stays usable.
    pub fn canceller(&self) -> Arc<dyn Canceller> {
        self.session.canceller()
    }

    /// Closes the tab. With an open transaction and no `answer` nothing happens and the
    /// prompt to show is returned.
    pub async fn close(&mut self, answer: Option<CloseAnswer>) -> Result<CloseOutcome, CoreError> {
        if !self.tx_state().is_open() {
            return Ok(CloseOutcome::Closed);
        }
        match answer {
            None => Ok(self.ask_to_close()),
            Some(CloseAnswer::Commit) => {
                self.commit().await?;
                // Closing would roll back what a nested transaction still holds.
                Ok(match self.tx_state().is_open() {
                    true => self.ask_to_close(),
                    false => CloseOutcome::Closed,
                })
            }
            Some(CloseAnswer::Rollback) => {
                self.rollback().await?;
                Ok(CloseOutcome::Closed)
            }
            Some(CloseAnswer::Cancel) => Ok(CloseOutcome::StayedOpen),
        }
    }

    fn ask_to_close(&self) -> CloseOutcome {
        CloseOutcome::NeedsAnswer(ClosePrompt {
            connection: self.connection.clone(),
            options: [
                CloseAnswer::Commit,
                CloseAnswer::Rollback,
                CloseAnswer::Cancel,
            ],
        })
    }

    /// Statements sent since the last call, including implicit `begin`s.
    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }

    /// Messages the server raised since the last call.
    pub fn take_notices(&mut self) -> Vec<String> {
        self.session.take_notices()
    }

    /// Opens a transaction the tab ends itself.
    pub(super) async fn begin(&mut self) -> Result<(), CoreError> {
        if self.state.is_open() {
            return Err(CoreError::TransactionOpen);
        }
        self.send_isolation().await?;
        self.session
            .execute(begin_statement(self.engine), 0)
            .await?;
        self.state = TxState::InTransaction;
        Ok(())
    }
}

fn check_mode_change(from: TxMode, to: TxMode, state: TxState) -> Result<(), CoreError> {
    if from == TxMode::Manual && to == TxMode::Auto && state.is_open() {
        return Err(CoreError::TransactionOpen);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_leaving_manual_with_an_open_transaction_is_refused() {
        use TxMode::{Auto, Manual};
        for state in [TxState::InTransaction, TxState::Failed] {
            assert!(check_mode_change(Manual, Auto, state).is_err());
            assert!(check_mode_change(Manual, Manual, state).is_ok());
            assert!(check_mode_change(Auto, Manual, state).is_ok());
            assert!(check_mode_change(Auto, Auto, state).is_ok());
        }
        assert!(check_mode_change(Manual, Auto, TxState::Idle).is_ok());
    }
}
