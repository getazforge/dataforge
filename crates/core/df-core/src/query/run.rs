//! Running one statement in a tab: what is sent, and what it does to the transaction.

use std::borrow::Cow;
use std::time::{Instant, SystemTime};

use df_driver_api::{DriverError, Engine, ExecOutcome};

use super::statements::mask_secrets;
use super::tab::{ParamValues, QueryTab, StatementResult};
use super::transaction::{
    TxEffect, TxMode, TxState, after_failed_commit, begin_statement, effect_of, is_commit,
    leaves_outcome_unknown,
};
use super::tx_words::may_have_moved;
use crate::CoreError;
use crate::schema::dialect;

/// Rows read for a result before the user asks for more (P-04).
const FIRST_BATCH_ROWS: usize = 500;

impl QueryTab {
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
        let outcome = match self.ready_for(effect).await {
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

    /// Sends what goes before a statement: a newly chosen isolation level, and in manual
    /// mode the `begin` of the transaction the user later ends.
    async fn ready_for(&mut self, effect: TxEffect) -> Result<(), DriverError> {
        self.send_isolation().await?;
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
