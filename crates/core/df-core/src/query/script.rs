//! Running a whole script: what happens after a failure, and whether the script is one
//! transaction.

use super::statements::split;
use super::tab::{ParamValues, QueryTab, StatementResult};
use super::transaction::{TxEffect, effect_of, leaves_outcome_unknown, transaction_id};
use super::tx_words::{goes_on_to_move, is_plain_commit, may_have_moved};
use crate::CoreError;

/// Why a single-transaction run stopped though nothing was left to roll back.
const ENDED_INSIDE: &str = "a statement ended the script's transaction: check what was stored";

/// What a script run does after a statement fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnError {
    Stop,
    Continue,
}

/// How a script's statements are grouped into transactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptMode {
    /// Each statement under the tab's own transaction mode.
    PerStatement(OnError),
    /// The whole script in one transaction: committed when every statement succeeds,
    /// rolled back at the first failure, which also stops the run. Continuing after a
    /// failure is not offered: PostgreSQL rejects every later statement of the
    /// transaction anyway.
    SingleTransaction,
}

/// How the transaction of a [`ScriptMode::SingleTransaction`] run ended.
#[derive(Debug)]
pub enum TxEnd {
    Committed,
    /// The script's last statement was its own `commit`, and it succeeded.
    CommittedByScript,
    /// Also when the script's last statement was its own `rollback and chain`.
    RolledBack,
    /// `begin`, `commit` or `rollback` failed, and the server keeps nothing of the
    /// script; or a statement ended the transaction itself, the script's own `commit`
    /// before its end or `rollback` included, and the error says so.
    Failed(CoreError),
}

/// The result of a script: one output entry per statement that ran.
#[derive(Debug)]
pub struct ScriptRun {
    pub statements: Vec<StatementResult>,
    /// Statements after a failure that stopped the run.
    pub not_run: usize,
    /// Set when the script ran in its own transaction.
    pub transaction: Option<TxEnd>,
}

impl ScriptRun {
    pub fn succeeded(&self) -> usize {
        self.statements.iter().filter(|r| r.outcome.is_ok()).count()
    }

    pub fn failed(&self) -> usize {
        self.statements.len() - self.succeeded()
    }

    /// The first error of the run, as the user sees it.
    pub fn first_error(&self) -> Option<&CoreError> {
        self.statements
            .iter()
            .find_map(|r| r.outcome.as_ref().err())
            .or(match &self.transaction {
                Some(TxEnd::Failed(err)) => Some(err),
                _ => None,
            })
    }

    /// What was run and what was stored, one line per fact.
    pub fn summary(&self) -> Vec<String> {
        let total = self.statements.len() + self.not_run;
        let mut counts = format!(
            "{}: {} succeeded, {} failed",
            statements(total),
            self.succeeded(),
            self.failed()
        );
        if self.not_run > 0 {
            counts.push_str(&format!(", {} not run", self.not_run));
        }
        let stored = match &self.transaction {
            None => None,
            Some(TxEnd::Committed) => Some(format!(
                "committed: {} stored",
                statements(self.succeeded())
            )),
            Some(TxEnd::CommittedByScript) => Some("committed by the script".to_owned()),
            Some(TxEnd::RolledBack) => Some("rolled back: 0 statements stored".to_owned()),
            Some(TxEnd::Failed(CoreError::UnexpectedResult(why))) if why == ENDED_INSIDE => {
                Some(why.clone())
            }
            Some(TxEnd::Failed(err)) => Some(format!("transaction failed, nothing stored: {err}")),
        };
        std::iter::once(counts).chain(stored).collect()
    }
}

impl QueryTab {
    /// Runs every statement of `script` in order.
    pub async fn run_script(&mut self, script: &str, mode: ScriptMode) -> ScriptRun {
        self.run_script_with(script, &ParamValues::new(), mode)
            .await
    }

    /// [`Self::run_script`] with the values of its `:name` parameters.
    pub async fn run_script_with(
        &mut self,
        script: &str,
        values: &ParamValues,
        mode: ScriptMode,
    ) -> ScriptRun {
        let statements = split(self.engine, script);
        self.run_statements(script, &statements, values, mode).await
    }

    /// [`Self::run_script_with`] with `script` already split into `statements`, for text
    /// the splitter would misread.
    pub(crate) async fn run_statements(
        &mut self,
        script: &str,
        statements: &[df_sql::Statement<'_>],
        values: &ParamValues,
        mode: ScriptMode,
    ) -> ScriptRun {
        let mut run = ScriptRun {
            statements: Vec::new(),
            not_run: 0,
            transaction: None,
        };
        let single = mode == ScriptMode::SingleTransaction;
        if single && let Err(err) = self.begin().await {
            run.not_run = statements.len();
            run.transaction = Some(TxEnd::Failed(err));
            return run;
        }
        // Only asked when a batch could end the script's transaction and open another.
        let may_end = |s| self.can_end_from_inside(s) && may_have_moved(self.engine, s, true);
        let began = match single && statements.iter().any(may_end) {
            true => transaction_id(&mut *self.session, self.engine).await,
            false => None,
        };
        let mut ended_early = false;
        for (index, statement) in statements.iter().enumerate() {
            let line = line_of(script, statement.span.start);
            let result = self.run_one(statement, line, values).await;
            let failed = result.outcome.is_err();
            // Going on would run the rest of the script outside its transaction.
            ended_early = single
                && self
                    .ended_the_transaction(statement, &result, began.as_deref())
                    .await;
            run.statements.push(result);
            if ended_early || failed && mode != ScriptMode::PerStatement(OnError::Continue) {
                run.not_run = statements.len() - index - 1;
                break;
            }
        }
        if ended_early {
            run.transaction = Some(self.after_early_end(statements, &run).await);
        } else if single {
            run.transaction = Some(self.end_script_transaction(run.failed() == 0).await);
        }
        run
    }

    /// Whether `statement` is more than the transaction control the script's author
    /// wrote on its own.
    fn can_end_from_inside(&self, statement: &df_sql::Statement<'_>) -> bool {
        effect_of(self.engine, statement) == TxEffect::None
            || goes_on_to_move(self.engine, statement)
    }

    /// Whether `statement` ended the transaction `began` while the script was still
    /// running, other than by failing and being rolled back.
    async fn ended_the_transaction(
        &mut self,
        statement: &df_sql::Statement<'_>,
        result: &StatementResult,
        began: Option<&str>,
    ) -> bool {
        // `rollback and chain` ends it and leaves another in its place.
        if result.outcome.is_ok() && effect_of(self.engine, statement) == TxEffect::Chains {
            return true;
        }
        // Whatever ran, a `commit` or `rollback` the script wrote included: the tab's
        // state already says what is left.
        if !self.state.is_open() {
            return match &result.outcome {
                Ok(_) => true,
                Err(err) => err.driver_error().is_some_and(leaves_outcome_unknown),
            };
        }
        // One is open, but a batch may have ended the script's and begun it.
        let Some(began) = began else {
            return false;
        };
        self.can_end_from_inside(statement)
            && may_have_moved(self.engine, statement, result.outcome.is_ok())
            && transaction_id(&mut *self.session, self.engine)
                .await
                .is_some_and(|now| now != began)
    }

    /// How a run ended whose transaction was ended by the last statement it ran.
    async fn after_early_end(
        &mut self,
        statements: &[df_sql::Statement<'_>],
        run: &ScriptRun,
    ) -> TxEnd {
        let last_run = &statements[run.statements.len() - 1];
        let chained = effect_of(self.engine, last_run) == TxEffect::Chains;
        if chained {
            // The transaction it opened is empty, and the run closes it as its own. Should
            // that fail, the tab's state still shows it open.
            let _ = self.rollback().await;
        }
        // A failure stops the run, so with nothing failed every statement succeeded.
        if run.not_run == 0 && run.failed() == 0 {
            if is_plain_commit(self.engine, last_run) {
                return TxEnd::CommittedByScript;
            }
            // A commit the run went past was `and chain`, and did store.
            let stored = statements
                .iter()
                .any(|s| matches!(s.first_keyword().as_deref(), Some("commit" | "end")));
            if chained && !stored {
                return TxEnd::RolledBack;
            }
        }
        TxEnd::Failed(CoreError::UnexpectedResult(ENDED_INSIDE.to_owned()))
    }

    async fn end_script_transaction(&mut self, all_succeeded: bool) -> TxEnd {
        let ended = if all_succeeded {
            // The script can leave a nested transaction, which its commit does not end.
            self.commit()
                .await
                .and_then(|()| match self.state.is_open() {
                    true => Err(CoreError::UnexpectedResult(
                        "the script left a transaction open".to_owned(),
                    )),
                    false => Ok(TxEnd::Committed),
                })
        } else {
            self.rollback()
                .await
                .map(|()| TxEnd::RolledBack)
                .map_err(CoreError::from)
        };
        match ended {
            Ok(end) => end,
            Err(err) => {
                // The script's own transaction must not outlive the run, though SQLite
                // keeps one whose commit failed. The commit's error is the one to report.
                let _ = self.rollback().await;
                TxEnd::Failed(err)
            }
        }
    }
}

fn line_of(script: &str, offset: usize) -> usize {
    script[..offset].matches('\n').count() + 1
}

fn statements(count: usize) -> String {
    match count {
        1 => "1 statement".to_owned(),
        _ => format!("{count} statements"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_one_based() {
        let script = "select 1;\nselect 2;\n\nselect 3";
        let starts: Vec<usize> = df_sql::split(script)
            .iter()
            .map(|s| line_of(script, s.span.start))
            .collect();
        assert_eq!(starts, [1, 2, 4]);
    }

    #[test]
    fn summary_counts_statements_and_says_what_was_stored() {
        let run = ScriptRun {
            statements: Vec::new(),
            not_run: 1,
            transaction: Some(TxEnd::RolledBack),
        };
        assert_eq!(
            run.summary(),
            [
                "1 statement: 0 succeeded, 0 failed, 1 not run",
                "rolled back: 0 statements stored"
            ]
        );
    }
}
