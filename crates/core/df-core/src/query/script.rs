//! Running a whole script: what happens after a failure, and whether the script is one
//! transaction.

use super::tab::{ParamValues, QueryTab, StatementResult};
use super::transaction::{TxEffect, effect_of, leaves_outcome_unknown};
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
    RolledBack,
    /// `begin`, `commit` or `rollback` failed, and the server keeps nothing of the
    /// script; or a statement ended the transaction itself, and the error says so.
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
        let statements = df_sql::split(script);
        self.run_statements(script, &statements, mode).await
    }

    /// [`Self::run_script`] with `script` already split into `statements`, for text the
    /// splitter's PostgreSQL lexing would misread.
    pub(crate) async fn run_statements(
        &mut self,
        script: &str,
        statements: &[df_sql::Statement<'_>],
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
        let no_values = ParamValues::new();
        let mut ended_inside = false;
        for (index, statement) in statements.iter().enumerate() {
            let line = line_of(script, statement.span.start);
            let result = self.run_one(statement, line, &no_values).await;
            let failed = result.outcome.is_err();
            // Going on would run the rest of the script outside its transaction.
            ended_inside = single && self.ended_from_inside(statement, &result);
            run.statements.push(result);
            if ended_inside || failed && mode != ScriptMode::PerStatement(OnError::Continue) {
                run.not_run = statements.len() - index - 1;
                break;
            }
        }
        if ended_inside {
            let why = CoreError::UnexpectedResult(ENDED_INSIDE.to_owned());
            run.transaction = Some(TxEnd::Failed(why));
        } else if single {
            run.transaction = Some(self.end_script_transaction(run.failed() == 0).await);
        }
        run
    }

    /// Whether `statement` left no transaction without being one that ends it, and
    /// without the server having rolled it back for a failure.
    fn ended_from_inside(
        &self,
        statement: &df_sql::Statement<'_>,
        result: &StatementResult,
    ) -> bool {
        let may_have_stored = match &result.outcome {
            Ok(_) => true,
            Err(err) => err.driver_error().is_some_and(leaves_outcome_unknown),
        };
        may_have_stored
            && !self.state.is_open()
            && effect_of(self.engine, statement) == TxEffect::None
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
