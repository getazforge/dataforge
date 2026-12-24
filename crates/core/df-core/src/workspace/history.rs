//! The statements that ran, in run order. Plain data: the caller records each result
//! and decides when the history is saved.

use std::time::{Duration, SystemTime};

use df_driver_api::ExecOutcome;
use serde::{Deserialize, Serialize};

use crate::query::StatementResult;

/// One run of a statement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The statement as written; bound parameter values are not kept.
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
    pub fn new(data_source: &str, result: &StatementResult) -> Self {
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
            sql: result.sql.clone(),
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
    /// Adds `entry` as the latest run.
    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.push(entry);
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
