//! `disconnect`: end every session of a data source that has a query tab, a table tab
//! and the explorer open.

use std::time::{Duration, Instant};

use df_core::{Explorer, OnError, OpenSessions, QueryTab, ScriptMode, TableGrid, TxMode};
use df_sql::quote;

use super::{Check, OpError, OpOutcome, OpResult, Params, first_error, report_checks};
use crate::case::Case;
use crate::env::Env;

/// How long the server may take to end a backend after its socket is gone.
const SERVER_DEADLINE: Duration = Duration::from_secs(5);
/// One each for the query tab, the table tab and the explorer.
const SESSIONS: usize = 3;
const SCRIPT: &str = "select id from sales.orders order by id limit 3";

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source", "application_name"])?;
    let data_source = params.str("data_source")?;
    let application_name = params.str("application_name")?;
    let mut profile = env.profile(data_source)?;
    profile.application_name = Some(application_name.to_owned());

    let sessions = OpenSessions::default();
    let open = async |owner| sessions.open(&profile, env.secrets.as_ref(), owner).await;
    let mut tab = QueryTab::new(open("console").await?, &profile.config, TxMode::Auto);
    let mode = ScriptMode::PerStatement(OnError::Stop);
    let ran = tab.run_script(SCRIPT, mode).await;
    let engine = profile.config.engine;
    let grid = TableGrid::open(open("sales.orders").await?, engine, "sales", "orders", 50).await?;
    let mut explorer = Explorer::new(open("explorer").await?);
    explorer.schemas().await?;
    let window = grid.window().clone();
    let before = server_sessions(env, application_name).await?;

    sessions.disconnect(data_source).await;

    let after = wait_for_no_sessions(env, application_name).await?;
    let marked = !tab.is_connected();
    let rerun = tab.run_script(SCRIPT, mode).await;
    let kept = grid.window() == &window;

    let mut outcome = OpOutcome {
        sent: [tab.take_sent(), explorer.take_sent()].concat(),
        error: first_error(&ran),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| match line {
        "tabs of that connection are marked disconnected and keep their content" => {
            Some(Check::new(
                before == SESSIONS.to_string()
                    && after == "0"
                    && marked
                    && rerun.failed() == 1
                    && kept,
                format!(
                    "server sessions {before} then {after}; query tab marked: {marked}, \
                     runs afterwards: {}; table tab keeps its rows: {kept}",
                    rerun.succeeded()
                ),
            ))
        }
        _ => None,
    });
    Ok(outcome)
}

pub(super) async fn server_sessions(env: &Env, application_name: &str) -> Result<String, OpError> {
    let query = format!(
        "select count(*) from pg_stat_activity where application_name = {}",
        quote::literal(application_name)
    );
    Ok(env.native.value(&query).await?)
}

/// The count once it reaches zero, or what is left at the deadline.
pub(super) async fn wait_for_no_sessions(
    env: &Env,
    application_name: &str,
) -> Result<String, OpError> {
    let started = Instant::now();
    loop {
        let count = server_sessions(env, application_name).await?;
        if count == "0" || started.elapsed() > SERVER_DEADLINE {
            return Ok(count);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
