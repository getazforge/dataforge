//! `open_connections`: keep one connection per listed engine open and idle, then use each.

use std::time::Duration;

use anyhow::Context;
use df_core::{ConnectionProfile, OpenSessions};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks, rss_mb, trivial_query};
use crate::case::Case;
use crate::env::{Env, MSSQL_ENGINE, SQLITE_ENGINE, mssql_skipped};

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["engines", "idle_s"])?;
    let engines = params.strings("engines")?;
    let idle = Duration::from_secs(params.u64("idle_s")?);
    if engines.contains(&MSSQL_ENGINE) && mssql_skipped() {
        return Err(OpError::Pending(
            "SQL Server is skipped in this run".to_owned(),
        ));
    }
    // Lives to the end of the case: dropping it removes the file.
    let sqlite = env.sqlite_case(&case.id)?;
    let profiles = engines
        .iter()
        .map(|engine| match *engine {
            SQLITE_ENGINE => Ok(sqlite.env.default_profile()),
            engine => env.engine_profile(engine),
        })
        .collect::<anyhow::Result<Vec<ConnectionProfile>>>()?;

    let rss_before = rss_mb().context("the resident memory cannot be read")?;
    let sessions = OpenSessions::default();
    let mut connections = Vec::new();
    for profile in &profiles {
        let session = sessions
            .open(profile, env.secrets.as_ref(), "console")
            .await
            .with_context(|| format!("connecting to {}", profile.config.name))?;
        connections.push((profile, session));
    }
    tokio::time::sleep(idle).await;

    let connected = sessions.list().len();
    let rss_idle = rss_mb().context("the resident memory cannot be read")?;
    let mut unanswered = Vec::new();
    for (profile, session) in &mut connections {
        if let Err(err) = trivial_query::check(session.as_mut(), profile.config.engine).await {
            unanswered.push(format!("{}: {err:#}", profile.config.name));
        }
    }
    let rss_used = rss_mb().context("the resident memory cannot be read")?;

    let mut outcome = OpOutcome {
        report: report_checks(case, |line| match line {
            "all ten are connected at once and each answers a trivial query" => Some(Check::new(
                profiles.len() == 10 && connected == 10 && unanswered.is_empty(),
                format!(
                    "{connected} of {} connected after {idle:?} idle; unanswered: {unanswered:?}",
                    profiles.len()
                ),
            )),
            _ => None,
        }),
        ..OpOutcome::default()
    };
    outcome.measured.insert(
        "rss_growth_mb_max".to_owned(),
        rss_idle.max(rss_used) - rss_before,
    );
    Ok(outcome)
}
