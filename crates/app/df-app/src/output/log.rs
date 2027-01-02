//! The messages log of one console: what each statement it ran did.

use std::time::{Duration, SystemTime};

use df_core::StatementResult;
use df_driver_api::ExecOutcome;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::backend::RunReport;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Rows read; `more` when the server has rows beyond them.
    Rows {
        count: usize,
        more: bool,
    },
    Affected(u64),
    /// Done, with no rows to count, as a commit.
    Done,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub started: SystemTime,
    /// The data source it was sent to; empty without one.
    pub source: String,
    /// The statement's first line.
    pub statement: String,
    pub outcome: Outcome,
    /// `None` when the statement never reached a session.
    pub elapsed: Option<Duration>,
    pub notices: Vec<String>,
    /// The run's totals, on its last statement, when statements were left unrun.
    pub summary: Option<String>,
}

#[derive(Debug, Default)]
pub struct MessagesLog {
    entries: Vec<LogEntry>,
}

impl MessagesLog {
    pub fn entries(&self) -> &[LogEntry] {
        &self.entries
    }

    /// Adds one entry per statement of a run on `source`.
    pub fn record(&mut self, source: &str, report: &RunReport) {
        // The core times each statement but does not say when it started; they run
        // one after another, so each starts where the ones before it ended.
        let mut started = report.started;
        for result in &report.run.statements {
            self.entries.push(entry(started, source, result));
            started += result.elapsed;
        }
        if report.run.not_run > 0
            && let Some(last) = self.entries.last_mut()
        {
            last.summary = report.run.summary().into_iter().next();
        }
    }

    /// Adds the entry of a run that failed before any statement, as a refused
    /// connection does.
    pub fn record_failure(&mut self, started: SystemTime, source: &str, sql: &str, error: String) {
        self.record_action(started, source, sql, Some(error));
    }

    /// Adds the entry of something done outside a run, such as a commit, with the
    /// error when it failed.
    pub fn record_action(
        &mut self,
        started: SystemTime,
        source: &str,
        action: &str,
        error: Option<String>,
    ) {
        self.entries.push(LogEntry {
            started,
            source: source.to_owned(),
            statement: first_line(action),
            outcome: error.map_or(Outcome::Done, Outcome::Failed),
            elapsed: None,
            notices: Vec::new(),
            summary: None,
        });
    }
}

fn outcome(result: &StatementResult) -> Outcome {
    match &result.outcome {
        Ok(ExecOutcome::Rows(set)) => Outcome::Rows {
            count: set.rows.len(),
            more: set.has_more,
        },
        Ok(ExecOutcome::Command { rows_affected }) => Outcome::Affected(*rows_affected),
        Err(err) => Outcome::Failed(err.to_string()),
    }
}

fn entry(started: SystemTime, source: &str, result: &StatementResult) -> LogEntry {
    LogEntry {
        started,
        source: source.to_owned(),
        statement: first_line(&result.sql),
        outcome: outcome(result),
        elapsed: Some(result.elapsed),
        notices: result.notices.clone(),
        summary: None,
    }
}

pub fn first_line(sql: &str) -> String {
    sql.trim().lines().next().unwrap_or_default().to_owned()
}

/// The local time of day.
pub fn clock(time: SystemTime) -> String {
    clock_in(time, TimeZone::system())
}

fn clock_in(time: SystemTime, zone: TimeZone) -> String {
    // Out of range only past the year 9999.
    let time = Timestamp::try_from(time).unwrap_or_default();
    time.to_zoned_datetime(zone)
        .strftime("%H:%M:%S")
        .to_string()
}

pub fn duration(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        format!("{} ms", elapsed.as_millis())
    } else {
        format!("{:.2} s", elapsed.as_secs_f64())
    }
}

/// The rows of a run's last statement and the time all of them took.
pub fn totals(report: &RunReport) -> String {
    let statements = &report.run.statements;
    let rows = statements
        .last()
        .and_then(|result| row_count(&outcome(result)));
    let elapsed = duration(statements.iter().map(|result| result.elapsed).sum());
    rows.into_iter()
        .chain([elapsed])
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `1 row`, `500+ rows`, `3 rows affected`.
pub fn row_count(outcome: &Outcome) -> Option<String> {
    let rows = |count: u64, more: &str| match count {
        1 if more.is_empty() => "1 row".to_owned(),
        _ => format!("{count}{more} rows"),
    };
    match outcome {
        Outcome::Rows { count, more } => Some(rows(*count as u64, if *more { "+" } else { "" })),
        Outcome::Affected(count) => Some(format!("{} affected", rows(*count, ""))),
        Outcome::Done | Outcome::Failed(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use df_core::{CoreError, ScriptRun, TxState};
    use df_driver_api::RowSet;

    use std::time::UNIX_EPOCH;

    use super::*;

    fn statement(
        sql: &str,
        outcome: Result<ExecOutcome, CoreError>,
        millis: u64,
    ) -> StatementResult {
        StatementResult {
            sql: sql.to_owned(),
            span: 0..sql.len(),
            line: 1,
            outcome,
            started_at: UNIX_EPOCH,
            elapsed: Duration::from_millis(millis),
            notices: Vec::new(),
        }
    }

    fn report(statements: Vec<StatementResult>, not_run: usize) -> RunReport {
        RunReport {
            started: UNIX_EPOCH,
            run: ScriptRun {
                statements,
                not_run,
                transaction: None,
                stored_by_chain: 0,
            },
            tx_state: TxState::Idle,
        }
    }

    #[test]
    fn each_statement_has_an_entry_with_its_start_duration_count_and_notices() {
        let mut notice = statement(
            "do $$\nbegin raise notice 'hi'; end $$",
            Ok(ExecOutcome::Command { rows_affected: 0 }),
            20,
        );
        notice.notices = vec!["hi".into()];
        let rows = RowSet {
            rows: vec![vec![Some("1".into())]],
            ..RowSet::default()
        };
        let mut log = MessagesLog::default();

        log.record(
            "pg",
            &report(
                vec![
                    statement("select 1", Ok(ExecOutcome::Rows(rows)), 1500),
                    notice,
                    statement(
                        "delete from t",
                        Ok(ExecOutcome::Command { rows_affected: 3 }),
                        5,
                    ),
                ],
                0,
            ),
        );

        let [select, block, delete] = log.entries() else {
            panic!("{:?}", log.entries());
        };
        assert_eq!(
            select.outcome,
            Outcome::Rows {
                count: 1,
                more: false
            }
        );
        assert_eq!(select.elapsed, Some(Duration::from_millis(1500)));
        assert_eq!(block.statement, "do $$");
        assert_eq!(block.notices, ["hi"]);
        assert_eq!(block.started, UNIX_EPOCH + Duration::from_millis(1500));
        assert_eq!(delete.started, UNIX_EPOCH + Duration::from_millis(1520));
        assert_eq!(delete.outcome, Outcome::Affected(3));
        assert_eq!(delete.summary, None);
    }

    #[test]
    fn a_failure_keeps_its_error_and_says_what_was_not_run() {
        let mut log = MessagesLog::default();
        let error = CoreError::UnexpectedResult("boom".into());
        let message = error.to_string();

        log.record("pg", &report(vec![statement("select x", Err(error), 1)], 2));

        assert_eq!(log.entries()[0].outcome, Outcome::Failed(message));
        assert_eq!(
            log.entries()[0].summary.as_deref(),
            Some("3 statements: 0 succeeded, 1 failed, 2 not run")
        );
    }

    #[test]
    fn times_durations_and_counts_read_as_text() {
        let time = UNIX_EPOCH + Duration::from_secs(86_400 + 3723);
        assert_eq!(clock_in(time, TimeZone::UTC), "01:02:03");
        let west = TimeZone::fixed(jiff::tz::offset(-4));
        assert_eq!(clock_in(time, west), "21:02:03");
        assert_eq!(duration(Duration::from_millis(999)), "999 ms");
        assert_eq!(duration(Duration::from_millis(5250)), "5.25 s");
        let rows = |count, more| row_count(&Outcome::Rows { count, more });
        assert_eq!(rows(1, false).as_deref(), Some("1 row"));
        assert_eq!(rows(500, true).as_deref(), Some("500+ rows"));
        assert_eq!(
            row_count(&Outcome::Affected(0)).as_deref(),
            Some("0 rows affected")
        );
    }
}
