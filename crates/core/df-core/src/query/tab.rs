use std::sync::Arc;
use std::time::{Duration, Instant};

use df_driver_api::{Canceller, DriverError, ExecOutcome, Session};

use super::close::{CloseAnswer, CloseOutcome, ClosePrompt};
use super::transaction::{TxEffect, TxMode, TxState, effect_of};

/// Rows read for a result before the user asks for more (P-04).
const FIRST_BATCH_ROWS: usize = 500;

/// A query tab: one session, its transaction mode and state.
#[derive(Debug)]
pub struct QueryTab {
    session: Box<dyn Session>,
    connection: String,
    mode: TxMode,
    state: TxState,
}

/// One statement of a run, with its outcome and how long the server took.
#[derive(Debug)]
pub struct StatementResult {
    pub sql: String,
    pub outcome: Result<ExecOutcome, DriverError>,
    pub elapsed: Duration,
}

impl QueryTab {
    /// `connection` is the display name used in prompts.
    pub fn new(session: Box<dyn Session>, connection: impl Into<String>, mode: TxMode) -> Self {
        Self {
            session,
            connection: connection.into(),
            mode,
            state: TxState::Idle,
        }
    }

    pub fn tx_state(&self) -> TxState {
        self.state
    }

    /// Runs every statement of `script` in order and stops at the first failure.
    pub async fn run_script(&mut self, script: &str) -> Vec<StatementResult> {
        let mut results = Vec::new();
        for statement in df_sql::split(script) {
            let result = self.run_statement(&statement).await;
            let failed = result.outcome.is_err();
            results.push(result);
            if failed {
                break;
            }
        }
        results
    }

    pub async fn commit(&mut self) -> Result<(), DriverError> {
        self.end_transaction("commit").await
    }

    pub async fn rollback(&mut self) -> Result<(), DriverError> {
        self.end_transaction("rollback").await
    }

    /// Stops the running statement; the session stays usable.
    pub fn canceller(&self) -> Arc<dyn Canceller> {
        self.session.canceller()
    }

    /// Closes the tab. With an open transaction and no `answer` nothing happens and the
    /// prompt to show is returned.
    pub async fn close(
        &mut self,
        answer: Option<CloseAnswer>,
    ) -> Result<CloseOutcome, DriverError> {
        if !self.state.is_open() {
            return Ok(CloseOutcome::Closed);
        }
        match answer {
            None => Ok(CloseOutcome::NeedsAnswer(ClosePrompt {
                connection: self.connection.clone(),
                options: [
                    CloseAnswer::Commit,
                    CloseAnswer::Rollback,
                    CloseAnswer::Cancel,
                ],
            })),
            Some(CloseAnswer::Commit) => self.commit().await.map(|()| CloseOutcome::Closed),
            Some(CloseAnswer::Rollback) => self.rollback().await.map(|()| CloseOutcome::Closed),
            Some(CloseAnswer::Cancel) => Ok(CloseOutcome::StayedOpen),
        }
    }

    /// Statements sent since the last call, including implicit `begin`s.
    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }

    async fn run_statement(&mut self, statement: &df_sql::Statement<'_>) -> StatementResult {
        let effect = effect_of(statement);
        let started = Instant::now();
        let outcome = match self.begin_if_manual(effect).await {
            Ok(()) => self.session.execute(statement.text, FIRST_BATCH_ROWS).await,
            Err(err) => Err(err),
        };
        self.state = next_state(self.state, effect, outcome.is_ok());
        StatementResult {
            sql: statement.text.to_owned(),
            outcome,
            elapsed: started.elapsed(),
        }
    }

    /// In manual mode the first statement opens the transaction the user later ends.
    async fn begin_if_manual(&mut self, effect: TxEffect) -> Result<(), DriverError> {
        if self.mode == TxMode::Manual && self.state == TxState::Idle && effect == TxEffect::None {
            self.session.execute("begin", 0).await?;
            self.state = TxState::InTransaction;
        }
        Ok(())
    }

    async fn end_transaction(&mut self, sql: &str) -> Result<(), DriverError> {
        if self.state.is_open() {
            self.session.execute(sql, 0).await?;
            self.state = TxState::Idle;
        }
        Ok(())
    }
}

fn next_state(state: TxState, effect: TxEffect, succeeded: bool) -> TxState {
    match (effect, succeeded) {
        (TxEffect::Begins, true) => TxState::InTransaction,
        (TxEffect::Ends, true) => TxState::Idle,
        (_, false) if state.is_open() => TxState::Failed,
        _ => state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_inside_a_transaction_marks_it_failed() {
        assert_eq!(
            next_state(TxState::InTransaction, TxEffect::None, false),
            TxState::Failed
        );
        assert_eq!(
            next_state(TxState::Idle, TxEffect::None, false),
            TxState::Idle
        );
    }

    #[test]
    fn commit_and_rollback_end_even_a_failed_transaction() {
        assert_eq!(
            next_state(TxState::Failed, TxEffect::Ends, true),
            TxState::Idle
        );
        assert_eq!(
            next_state(TxState::Idle, TxEffect::Begins, true),
            TxState::InTransaction
        );
    }
}
