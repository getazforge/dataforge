use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use df_driver_api::{Canceller, ConnectionConfig, DriverError, Engine, ExecOutcome, Session};

use super::close::{CloseAnswer, CloseOutcome, ClosePrompt};
use super::statements::mask_secrets;
use super::transaction::{
    TxEffect, TxMode, TxState, after_failed_commit, begin_statement, effect_of, is_commit,
    leaves_outcome_unknown, rollback_statement, state_after_failure,
};
use super::tx_words::may_have_moved;
use crate::CoreError;
use crate::schema::dialect;

/// Rows read for a result before the user asks for more (P-04).
const FIRST_BATCH_ROWS: usize = 500;

/// Values of a statement's `:name` parameters; `None` is NULL.
pub type ParamValues = BTreeMap<String, Option<String>>;

/// A query tab: one session, its transaction mode and state.
#[derive(Debug)]
pub struct QueryTab {
    pub(super) session: Box<dyn Session>,
    connection: String,
    /// Decides how the schema is switched and what a failed commit leaves behind.
    pub(super) engine: Engine,
    read_only: bool,
    mode: TxMode,
    pub(super) state: TxState,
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
            // A MySQL session starts in the database it connects to.
            current_schema: Some(connection.database.clone())
                .filter(|name| connection.engine.speaks_mysql() && !name.is_empty()),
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

    /// Runs `sql` as one statement. With `values`, its `:name` parameters are bound on
    /// the server and never written into the statement text.
    pub async fn run_statement(&mut self, sql: &str, values: &ParamValues) -> StatementResult {
        let statement = df_sql::Statement {
            span: 0..sql.len(),
            text: sql,
        };
        self.run_one(&statement, 1, values).await
    }

    /// Runs `sql` and reads every row instead of a first batch, for results that are
    /// wrong when cut short, such as a query plan.
    pub(crate) async fn run_to_end(&mut self, sql: &str) -> StatementResult {
        let statement = df_sql::Statement {
            span: 0..sql.len(),
            text: sql,
        };
        self.run_up_to(&statement, 1, &ParamValues::new(), usize::MAX)
            .await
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

    pub(super) async fn run_one(
        &mut self,
        statement: &df_sql::Statement<'_>,
        line: usize,
        values: &ParamValues,
    ) -> StatementResult {
        self.run_up_to(statement, line, values, FIRST_BATCH_ROWS)
            .await
    }

    async fn run_up_to(
        &mut self,
        statement: &df_sql::Statement<'_>,
        line: usize,
        values: &ParamValues,
        max_rows: usize,
    ) -> StatementResult {
        let started_at = SystemTime::now();
        let started = Instant::now();
        let outcome = match self.prepare(statement, values) {
            Ok((sql, params)) => self.send(statement, &sql, &params, max_rows).await,
            Err(refused) => Err(refused),
        };
        StatementResult {
            sql: statement.text.to_owned(),
            span: statement.span.clone(),
            line,
            outcome,
            started_at,
            elapsed: started.elapsed(),
            notices: self.session.take_notices(),
        }
    }

    /// The text and parameters to send, or why the statement is refused without
    /// reaching the server.
    fn prepare(
        &self,
        statement: &df_sql::Statement<'_>,
        values: &ParamValues,
    ) -> Result<(String, Vec<Option<df_driver_api::Param>>), CoreError> {
        if self.read_only && statement.is_write() {
            let keyword = statement.first_keyword().unwrap_or_default();
            return Err(CoreError::ReadOnly(keyword));
        }
        // Without values the text is sent as written: `:` also appears in valid SQL,
        // such as array slices.
        if values.is_empty() {
            return Ok((statement.text.to_owned(), Vec::new()));
        }
        let dialect = dialect::of(self.engine).map_err(|_| CoreError::CannotBind(self.engine))?;
        let bound = df_sql::placeholders(dialect, statement.text);
        let params = bound
            .names
            .into_iter()
            .map(|name| match values.get(&name) {
                Some(value) => Ok(value.clone().map(df_driver_api::Param::Text)),
                None => Err(CoreError::MissingParameter(name)),
            })
            .collect::<Result<_, _>>()?;
        Ok((bound.text, params))
    }

    async fn send(
        &mut self,
        statement: &df_sql::Statement<'_>,
        sql: &str,
        params: &[Option<df_driver_api::Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, CoreError> {
        let effect = effect_of(self.engine, statement);
        let started = Instant::now();
        let outcome = match self.begin_if_manual(effect).await {
            Ok(()) => {
                self.session
                    .execute_with_params(sql, params, max_rows)
                    .await
            }
            Err(err) => Err(err),
        };
        let was_open = self.state.is_open();
        self.state = match &outcome {
            Err(_) if is_commit(statement) => after_failed_commit(self.engine, self.state),
            _ => next_state(self.state, effect, outcome.is_ok()),
        };
        let asks = may_have_moved(self.engine, statement, outcome.is_ok());
        let none_left = asks && self.ask_after_failure().await;
        let rolled_back =
            none_left && was_open && !matches!(&outcome, Err(err) if leaves_outcome_unknown(err));
        if outcome.is_ok()
            && self.engine.speaks_mysql()
            && statement.first_keyword().as_deref() == Some("use")
        {
            self.read_database().await;
        }
        // The server's error is left out: it can quote bound values and row data.
        let rows = match &outcome {
            Ok(ExecOutcome::Rows(set)) => Some(set.rows.len() as u64),
            Ok(ExecOutcome::Command { rows_affected }) => Some(*rows_affected),
            Err(_) => None,
        };
        tracing::info!(
            statement = &*logged(self.engine, statement.text),
            elapsed = ?started.elapsed(),
            rows,
            failed = outcome.is_err(),
            bound.values = ?params,
            "statement run"
        );
        outcome.map_err(|err| match rolled_back {
            true => CoreError::RolledBackByServer(err.into()),
            false => err.into(),
        })
    }

    /// Opens a transaction the tab ends itself.
    pub(super) async fn begin(&mut self) -> Result<(), CoreError> {
        if self.state.is_open() {
            return Err(CoreError::TransactionOpen);
        }
        self.session
            .execute(begin_statement(self.engine), 0)
            .await?;
        self.state = TxState::InTransaction;
        Ok(())
    }

    /// In manual mode the first statement opens the transaction the user later ends.
    async fn begin_if_manual(&mut self, effect: TxEffect) -> Result<(), DriverError> {
        if self.mode == TxMode::Manual && self.state == TxState::Idle && effect == TxEffect::None {
            self.session
                .execute(begin_statement(self.engine), 0)
                .await?;
            self.state = TxState::InTransaction;
        }
        Ok(())
    }
}

/// What the log has of a statement. A Redis command has its values, and a password when it
/// is `AUTH`, among its words, so only its name is written.
fn logged(engine: Engine, statement: &str) -> Cow<'_, str> {
    match engine {
        Engine::Redis => statement
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .into(),
        _ => mask_secrets(engine, statement),
    }
}

fn check_mode_change(from: TxMode, to: TxMode, state: TxState) -> Result<(), CoreError> {
    if from == TxMode::Manual && to == TxMode::Auto && state.is_open() {
        return Err(CoreError::TransactionOpen);
    }
    Ok(())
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

    #[test]
    fn only_the_name_of_a_redis_command_is_logged() {
        assert_eq!(logged(Engine::Redis, "AUTH ann hunter2"), "AUTH");
        assert_eq!(logged(Engine::Postgres, "select 1"), "select 1");
        let sql = "alter role ann password 'hunter2'";
        assert!(!logged(Engine::Postgres, sql).contains("hunter2"));
    }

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
