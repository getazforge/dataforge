//! `history`: run statements in a query tab, record each result, save and reload the
//! history as the next start of the app would, then search it.

use std::time::{Duration, Instant, SystemTime};

use anyhow::ensure;
use df_core::{HistoryEntry, HistoryOutcome, ParamValues, QueryHistory, TxMode, WorkspaceStore};

use super::{Check, OpOutcome, OpResult, Params, open_query_tab, report_checks};
use crate::case::Case;
use crate::env::Env;

const PROJECT: &str = "conformance";
const TIMED_ENTRIES: usize = 100_000;
const TIMED_SEARCHES: usize = 5;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["run", "search"])?;
    let statements = params.strings("run")?;
    let search = params.str("search")?;
    let config = env.default_profile().config;
    let (data_source, engine) = (config.name, config.engine);

    let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
    let mut history = QueryHistory::default();
    let before = SystemTime::now();
    for sql in &statements {
        let result = tab.run_statement(sql, &ParamValues::new()).await;
        history.push(HistoryEntry::new(&data_source, engine, &result));
    }
    let after = SystemTime::now();

    let folder = env.work_dir.join(format!("history-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    WorkspaceStore::new(&folder).save_history(PROJECT, &history)?;
    let restored = WorkspaceStore::new(&folder).load_history(PROJECT)?;
    std::fs::remove_dir_all(&folder)?;

    let entries = restored.entries();
    let found = restored.search(search);
    let report = report_checks(case, |line| match line {
        "three entries in run order, each with timestamp, duration and connection" => {
            let ran: Vec<&str> = entries.iter().map(|entry| entry.sql.as_str()).collect();
            let in_order = ran == statements && entries.is_sorted_by_key(|entry| entry.started_at);
            let complete = entries.iter().all(|entry| {
                (before..=after).contains(&entry.started_at)
                    && entry.duration > Duration::ZERO
                    && entry.data_source == "pg-a"
                    && entry.outcome == one_row()
            });
            Some(Check::new(
                restored == history && entries.len() == 3 && in_order && complete,
                format!("reloaded: {entries:?}"),
            ))
        }
        "search returns exactly the second entry" => Some(Check::new(
            entries
                .get(1)
                .is_some_and(|second| found == [second] && std::ptr::eq(found[0], second)),
            format!("found: {found:?}"),
        )),
        _ => None,
    });

    let mut outcome = OpOutcome {
        sent: tab.take_sent(),
        report,
        ..OpOutcome::default()
    };
    outcome
        .measured
        .insert("search_ms_max_for_100k_entries".into(), search_100k_ms()?);
    Ok(outcome)
}

fn one_row() -> HistoryOutcome {
    HistoryOutcome::Succeeded {
        rows: 1,
        has_more: false,
    }
}

/// The slowest of a few searches over a history of synthetic entries. The text matches
/// only the last one, in another case, so that every entry is read.
fn search_100k_ms() -> anyhow::Result<f64> {
    let mut history = QueryHistory::default();
    for i in 0..TIMED_ENTRIES {
        history.push(HistoryEntry {
            sql: format!("select id, total from sales.orders where id = {i} order by id"),
            started_at: SystemTime::now(),
            duration: Duration::from_millis(1),
            data_source: "pg-a".to_owned(),
            outcome: one_row(),
        });
    }
    let needle = format!("WHERE ID = {} ", TIMED_ENTRIES - 1);
    let mut slowest = Duration::ZERO;
    for _ in 0..TIMED_SEARCHES {
        let started = Instant::now();
        let found = history.search(&needle).len();
        slowest = slowest.max(started.elapsed());
        ensure!(found == 1, "the timed search found {found} entries, not 1");
    }
    Ok(slowest.as_secs_f64() * 1000.0)
}
