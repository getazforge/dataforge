//! Running one statement in a tab: what is sent, and what it does to the transaction.

use std::time::{Instant, SystemTime};

use df_driver_api::{DriverError, ExecOutcome};

use super::tab::{ParamValues, QueryTab, StatementResult};
use super::transaction::{
    TxEffect, TxMode, TxState, after_failed_commit, begin_statement, effect_of,
    leaves_outcome_unknown,
};
use super::tx_words::{is_commit, may_have_moved};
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
        self.check_writable(statement)?;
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

    /// Refuses a write on a read-only connection.
    pub(super) fn check_writable(
        &self,
        statement: &df_sql::Statement<'_>,
    ) -> Result<(), CoreError> {
        if self.read_only && statement.is_write() {
            let keyword = statement.first_keyword().unwrap_or_default();
            return Err(CoreError::ReadOnly(keyword));
        }
        Ok(())
    }

    async fn send(
        &mut self,
        statement: &df_sql::Statement<'_>,
        sql: &str,
        params: &[Option<df_driver_api::Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, CoreError> {
        let started = Instant::now();
        let outcome = match self.ready_for(effect_of(self.engine, statement)).await {
            Ok(()) => {
                self.session
                    .execute_with_params(sql, params, max_rows)
                    .await
            }
            Err(err) => Err(err),
        };
        let rows = |outcome: &ExecOutcome| match outcome {
            ExecOutcome::Rows(set) => set.rows.len() as u64,
            ExecOutcome::Command { rows_affected } => *rows_affected,
        };
        self.settle(statement, started, params.len(), outcome, rows)
            .await
    }

    /// Takes note of what `statement` did to the transaction, and logs that it ran. `rows`
    /// counts the ones it read or changed.
    pub(super) async fn settle<T>(
        &mut self,
        statement: &df_sql::Statement<'_>,
        started: Instant,
        values: usize,
        outcome: Result<T, DriverError>,
        rows: impl FnOnce(&T) -> u64,
    ) -> Result<T, CoreError> {
        let effect = effect_of(self.engine, statement);
        let was_open = self.state.is_open();
        self.state = match &outcome {
            Err(_) if is_commit(self.engine, statement) => {
                after_failed_commit(self.engine, self.state)
            }
            _ => next_state(self.state, effect, outcome.is_ok()),
        };
        let asks = may_have_moved(self.engine, statement, outcome.is_ok());
        let none_left = asks && self.ask_after_failure().await;
        let lost = none_left && was_open;
        let unknown =
            matches!(&outcome, Err(err) if leaves_outcome_unknown(self.engine, statement, err));
        if outcome.is_ok()
            && self.engine.speaks_mysql()
            && statement.first_keyword().as_deref() == Some("use")
        {
            self.read_database().await;
        }
        // Neither the text, the values nor the server's error, which can quote them and
        // row data: any of those may hold what the user would not have in a file.
        tracing::info!(
            kind = statement.kind(),
            elapsed = ?started.elapsed(),
            rows = outcome.as_ref().ok().map(rows),
            failed = outcome.is_err(),
            values,
            "statement run"
        );
        outcome.map_err(|err| match (lost, unknown) {
            (true, false) => CoreError::RolledBackByServer(err.into()),
            // SQL Server's own error 266 already tells of the transaction.
            (true, true) if self.engine.speaks_mysql() => CoreError::TransactionEnded(err.into()),
            _ => err.into(),
        })
    }

    /// Sends what goes before a statement: a newly chosen isolation level, and in manual
    /// mode the `begin` of the transaction the user later ends.
    pub(super) async fn ready_for(&mut self, effect: TxEffect) -> Result<(), DriverError> {
        self.send_isolation().await?;
        // PostgreSQL refuses `and chain` with no transaction to end.
        let needs_one = matches!(
            effect,
            TxEffect::None | TxEffect::Chains | TxEffect::ReturnsToSavepoint
        );
        if self.mode == TxMode::Manual && self.state == TxState::Idle && needs_one {
            self.session
                .execute(begin_statement(self.engine), 0)
                .await?;
            self.state = TxState::InTransaction;
        }
        Ok(())
    }
}

fn next_state(state: TxState, effect: TxEffect, succeeded: bool) -> TxState {
    match (effect, succeeded) {
        (TxEffect::Begins | TxEffect::Chains | TxEffect::ReturnsToSavepoint, true) => {
            TxState::InTransaction
        }
        (TxEffect::Ends, true) => TxState::Idle,
        (_, false) if state.is_open() => TxState::Failed,
        _ => state,
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use df_driver_api::Engine;
    use tracing::subscriber::NoSubscriber;

    use super::*;
    use crate::query::scripted::scripted_tab;

    /// What a subscriber that redacts nothing has of the events of a test.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_log_has_neither_the_text_of_a_statement_nor_its_values() {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        // With one subscriber in the process, `tracing` lets a test on another thread,
        // which has none, switch this event off for all. A second one prevents that.
        let _second = tracing::Dispatch::new(NoSubscriber::default());
        let _guard = tracing::subscriber::set_default(subscriber);

        let values = ParamValues::from([("v".to_owned(), Some("Cf_bound_9".to_owned()))]);
        scripted_tab(Engine::Postgres, TxMode::Auto, &[])
            .run_statement("select 'Cf_literal_7', :v", &values)
            .await;
        scripted_tab(Engine::Redis, TxMode::Auto, &[])
            .run_statement("AUTH ann Cf_password_5", &ParamValues::new())
            .await;
        // A word run by mistake, as a password pasted into the console would be.
        scripted_tab(Engine::Postgres, TxMode::Auto, &[])
            .run_statement("Cf_lonely_3", &ParamValues::new())
            .await;

        let written = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        for expected in [
            r#"kind="select""#,
            "values=1",
            r#"kind="auth""#,
            "values=0",
            r#"kind="other""#,
        ] {
            assert!(written.contains(expected), "{expected}: {written}");
        }
        // In any case of letters: the kind is written in lower case.
        let lowered = written.to_lowercase();
        for kept_out in [
            "cf_literal_7",
            "cf_bound_9",
            "cf_password_5",
            "ann",
            "cf_lonely_3",
        ] {
            assert!(!lowered.contains(kept_out), "{kept_out}: {written}");
        }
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
    fn only_a_rollback_to_a_savepoint_that_succeeds_recovers_a_failed_transaction() {
        let after =
            |succeeded| next_state(TxState::Failed, TxEffect::ReturnsToSavepoint, succeeded);
        assert_eq!(after(true), TxState::InTransaction);
        assert_eq!(after(false), TxState::Failed);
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
