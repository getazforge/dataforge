//! The statements that ran, in run order. Plain data: the caller records each result
//! and decides when the history is saved.

use std::time::{Duration, SystemTime};

use df_driver_api::{Engine, ExecOutcome};
use serde::{Deserialize, Serialize};

use crate::query::{StatementResult, mask_secrets};

/// The runs kept: the oldest go first. A search has to stay fast over all of them.
const KEPT: usize = 100_000;

/// One run of a statement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The statement as written, but for the passwords in it; bound parameter values are
    /// not kept.
    pub sql: String,
    /// In UTC, as every `SystemTime`.
    pub started_at: SystemTime,
    pub duration: Duration,
    /// The name of the connection it ran on.
    pub data_source: String,
    pub outcome: HistoryOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryOutcome {
    /// The rows read or changed; `has_more` says the statement produced more than
    /// were read.
    Succeeded { rows: u64, has_more: bool },
    /// The error is not kept: a server's message can quote bound values and row data.
    Failed,
}

impl HistoryEntry {
    pub fn new(data_source: &str, engine: Engine, result: &StatementResult) -> Self {
        let outcome = match &result.outcome {
            Ok(ExecOutcome::Rows(set)) => HistoryOutcome::Succeeded {
                rows: set.rows.len() as u64,
                has_more: set.has_more,
            },
            Ok(ExecOutcome::Command { rows_affected }) => HistoryOutcome::Succeeded {
                rows: *rows_affected,
                has_more: false,
            },
            Err(_) => HistoryOutcome::Failed,
        };
        Self {
            sql: mask_secrets(engine, &result.sql).into_owned(),
            started_at: result.started_at,
            duration: result.elapsed,
            data_source: data_source.to_owned(),
            outcome,
        }
    }
}

/// A project's query history.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct QueryHistory {
    entries: Vec<HistoryEntry>,
}

impl QueryHistory {
    /// Adds `entry` as the latest run, and drops the oldest ones past the number kept.
    pub fn push(&mut self, entry: HistoryEntry) {
        let excess = (self.entries.len() + 1).saturating_sub(KEPT);
        self.entries.drain(..excess);
        self.entries.push(entry);
    }

    /// Forgets what ran on `data_source`.
    pub fn clear(&mut self, data_source: &str) {
        self.entries
            .retain(|entry| entry.data_source != data_source);
    }

    /// Every entry, in run order.
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// The entries whose statement contains `text`, ignoring case, in run order.
    pub fn search(&self, text: &str) -> Vec<&HistoryEntry> {
        let text = text.to_lowercase();
        self.entries
            .iter()
            .filter(|entry| entry.sql.to_lowercase().contains(&text))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use df_driver_api::RowSet;

    use super::*;

    fn entry(data_source: &str, sql: String) -> HistoryEntry {
        HistoryEntry {
            sql,
            started_at: UNIX_EPOCH,
            duration: Duration::ZERO,
            data_source: data_source.to_owned(),
            outcome: HistoryOutcome::Failed,
        }
    }

    #[test]
    fn the_oldest_runs_go_once_there_are_too_many() {
        let mut history = QueryHistory::default();
        for run in 0..KEPT + 2 {
            history.push(entry("a", run.to_string()));
        }
        assert_eq!(history.entries().len(), KEPT);
        assert_eq!(history.entries()[0].sql, "2");
    }

    #[test]
    fn clearing_forgets_one_data_source_only() {
        let mut history = QueryHistory::default();
        history.push(entry("a", "select 1".into()));
        history.push(entry("b", "select 2".into()));
        history.clear("a");
        assert_eq!(history.entries(), [entry("b", "select 2".into())]);
    }

    #[test]
    fn passwords_and_rows_are_not_kept() {
        let rows = RowSet {
            rows: vec![vec![Some("row-value".into())]],
            ..RowSet::default()
        };
        let result = StatementResult {
            sql: "alter role ann password 'hunter2'".into(),
            span: 0..0,
            line: 1,
            outcome: Ok(ExecOutcome::Rows(rows)),
            started_at: UNIX_EPOCH,
            elapsed: Duration::ZERO,
            notices: Vec::new(),
        };
        let kept = HistoryEntry::new("a", Engine::Postgres, &result);
        assert_eq!(kept.sql, "alter role ann password '***'");
        let saved = serde_json::to_string(&kept).unwrap();
        assert!(!saved.contains("row-value"), "{saved}");
    }
}
