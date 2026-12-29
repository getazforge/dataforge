//! Submitting a table tab's pending changes. They are sent together: either every
//! statement is kept or none is. In manual mode the transaction stays open until the
//! user commits or rolls back (GRD-008).

use df_driver_api::{Engine, ExecOutcome};

use super::TableGrid;
use super::dml::Dml;
use crate::query::{
    after_failed_commit, begin_statement, release_statement, rollback_statement,
    rollback_to_statement, savepoint_statement, state_after_failure,
};
use crate::{CoreError, TxMode, TxState};

/// Undoes a failed submit inside a transaction the user already had open.
const SAVEPOINT: &str = "df_submit";

/// What a submit opened, and so what ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Transaction,
    Savepoint,
}

impl TableGrid {
    /// Who ends the transactions of submits: the tab right away, or the user.
    pub fn set_tx_mode(&mut self, mode: TxMode) {
        self.mode = mode;
    }

    pub fn tx_state(&self) -> TxState {
        self.state
    }

    /// Sends every pending change, then shows the window again. On failure nothing
    /// is kept and the changes stay pending. SQL Server can also roll back what was
    /// submitted earlier in the open transaction: the error then says so.
    pub async fn submit(&mut self) -> Result<(), CoreError> {
        self.failed = None;
        if self.pending.is_empty() {
            return Ok(());
        }
        self.refuse_if_failed()?;
        let statements = self.preview();
        if self.engine == Engine::MongoDb {
            return self.submit_apart(&statements).await;
        }
        let scope = match self.open_scope().await {
            Ok(scope) => scope,
            Err(err) => return Err(self.after_failure(err).await),
        };
        let sent = match self.send_all(&statements).await {
            // Only a transaction opened before this submit can hold more than it.
            Err(err) if scope == Scope::Savepoint => Err(self.after_failure(err).await),
            sent => sent,
        };
        // No savepoint is left to go back to once the server ended or doomed it.
        let closed = match (scope, self.state) {
            (Scope::Savepoint, TxState::Idle | TxState::Failed) => Ok(()),
            _ => self.close_scope(scope, sent.is_ok()).await,
        };
        if matches!(sent, Err(CoreError::RolledBackByServer(_))) {
            // The rows shown may be gone. The statement's error is the one to report.
            let _ = self.reload().await;
        }
        sent?;
        closed?;
        self.pending.clear();
        self.reload().await
    }

    /// Sends the changes one by one: a MongoDB server on its own has no transaction to hold
    /// them together. What the server kept is no longer pending, so submitting again after
    /// a failure repeats nothing.
    async fn submit_apart(&mut self, statements: &[Dml]) -> Result<(), CoreError> {
        for (kept, statement) in statements.iter().enumerate() {
            if let Err(err) = self.send_all(std::slice::from_ref(statement)).await {
                if kept == 0 {
                    return Err(err);
                }
                // The failed change's error is the one to report.
                let _ = self.reload().await;
                return Err(CoreError::PartlySubmitted {
                    kept,
                    total: statements.len(),
                    source: Box::new(err),
                });
            }
            self.pending.remove(0);
        }
        self.reload().await
    }

    /// Keeps what was submitted in the open transaction, and shows it.
    pub async fn commit(&mut self) -> Result<(), CoreError> {
        self.refuse_if_failed()?;
        self.end_transaction("commit").await
    }

    /// Discards what was submitted in the open transaction, and shows the rows again.
    pub async fn rollback(&mut self) -> Result<(), CoreError> {
        self.end_transaction(rollback_statement(self.engine)).await
    }

    async fn send_all(&mut self, statements: &[Dml]) -> Result<(), CoreError> {
        for (index, dml) in statements.iter().enumerate() {
            if let Err(err) = self.send(dml).await {
                self.failed = Some(index);
                return Err(err);
            }
        }
        Ok(())
    }

    async fn send(&mut self, dml: &Dml) -> Result<(), CoreError> {
        let outcome = self
            .session
            .execute_with_params(&dml.sql, &dml.params, 0)
            .await?;
        // Each change is about one row: anything else means it is not the row read.
        match outcome {
            ExecOutcome::Command { rows_affected: 1 } => Ok(()),
            ExecOutcome::Command { rows_affected } => Err(CoreError::RowChanged {
                sql: dml.sql.clone(),
                rows: rows_affected,
            }),
            ExecOutcome::Rows(_) => Err(CoreError::UnexpectedResult(format!(
                "`{}` returned rows",
                dml.sql
            ))),
        }
    }

    async fn open_scope(&mut self) -> Result<Scope, CoreError> {
        if self.state.is_open() {
            self.run(&savepoint_statement(self.engine, SAVEPOINT))
                .await?;
            return Ok(Scope::Savepoint);
        }
        self.run(begin_statement(self.engine)).await?;
        if self.mode == TxMode::Manual {
            self.state = TxState::InTransaction;
        }
        Ok(Scope::Transaction)
    }

    async fn close_scope(&mut self, scope: Scope, succeeded: bool) -> Result<(), CoreError> {
        let sql = match (scope, succeeded) {
            (Scope::Transaction, true) if self.mode == TxMode::Manual => return Ok(()),
            (Scope::Transaction, true) => return self.commit_submit().await,
            (Scope::Transaction, false) => {
                self.state = TxState::Idle;
                rollback_statement(self.engine).to_owned()
            }
            (Scope::Savepoint, true) => match release_statement(self.engine, SAVEPOINT) {
                Some(release) => release,
                None => return Ok(()),
            },
            (Scope::Savepoint, false) => rollback_to_statement(self.engine, SAVEPOINT),
        };
        self.run(&sql).await
    }

    /// Commits a submit's own transaction. Nothing may stay open when that fails, or
    /// the next submit could not begin.
    async fn commit_submit(&mut self) -> Result<(), CoreError> {
        let committed = self.run("commit").await;
        if committed.is_err() && after_failed_commit(self.engine, TxState::InTransaction).is_open()
        {
            // The commit's error is the one to report.
            let _ = self.run(rollback_statement(self.engine)).await;
        }
        committed
    }

    async fn end_transaction(&mut self, sql: &str) -> Result<(), CoreError> {
        let mut ended = Ok(());
        if self.state.is_open() {
            ended = self.run(sql).await;
            self.state = match &ended {
                Ok(()) => TxState::Idle,
                Err(_) if sql == "commit" => after_failed_commit(self.engine, self.state),
                Err(_) => self.state,
            };
            if let Err(err) = ended {
                ended = Err(self.after_failure(err).await);
            }
        }
        // Also after a failure: the server may have discarded the rows shown.
        let reloaded = self.reload().await;
        ended.and(reloaded)
    }

    fn refuse_if_failed(&self) -> Result<(), CoreError> {
        match self.state {
            TxState::Failed => Err(CoreError::TransactionFailed),
            TxState::Idle | TxState::InTransaction => Ok(()),
        }
    }

    /// Takes the server's word for the transaction that was open when `err` happened,
    /// and says so if the server rolled it back.
    pub(super) async fn after_failure(&mut self, err: CoreError) -> CoreError {
        let Some(state) = state_after_failure(&mut *self.session, self.engine).await else {
            return err;
        };
        self.state = state;
        match err {
            CoreError::Driver(source) if state == TxState::Idle => {
                CoreError::RolledBackByServer(source.into())
            }
            err => err,
        }
    }

    async fn run(&mut self, sql: &str) -> Result<(), CoreError> {
        self.session.execute(sql, 0).await?;
        Ok(())
    }
}
