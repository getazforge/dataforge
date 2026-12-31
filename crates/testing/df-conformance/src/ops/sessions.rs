//! `sessions`: open query tabs, list the application's sessions and close them all.

use df_core::{OpenSessions, QueryTab, SessionInfo, TxMode};
use serde::Deserialize;

use super::disconnect::{server_sessions, wait_for_no_sessions};
use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

/// One item of the `open` parameter.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    data_source: String,
    tabs: usize,
}

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["open", "close", "application_name"])?;
    let application_name = params.str("application_name")?;
    let close = params.str("close")?;
    if close != "all" {
        return Err(OpError::Pending(format!(
            "`close: {close}` is not implemented yet"
        )));
    }
    let requested: Vec<Open> =
        serde_yaml::from_value(case.action.params.get("open").cloned().unwrap_or_default())?;

    let sessions = OpenSessions::default();
    let mut tabs = Vec::new();
    let mut expected = Vec::new();
    for open in &requested {
        let mut profile = env.profile(&open.data_source)?;
        profile.application_name = Some(application_name.to_owned());
        for _ in 0..open.tabs {
            let owner = format!("console {}", tabs.len() + 1);
            let session = sessions
                .open(&profile, env.secrets.as_ref(), owner.clone())
                .await?;
            tabs.push(QueryTab::new(session, &profile.config, TxMode::Auto));
            expected.push((open.data_source.clone(), owner));
        }
    }
    let listed = names(sessions.list());
    let before = server_sessions(env, application_name).await?;

    sessions.close_all().await;

    let left = names(sessions.list());
    let after = wait_for_no_sessions(env, application_name).await?;
    let connected = tabs.iter().filter(|tab| tab.is_connected()).count();

    let report = report_checks(case, |line| match line {
        "two sessions listed with their tab; after closing, none" => Some(Check::new(
            expected.len() == 2
                && listed == expected
                && before == "2"
                && left.is_empty()
                && after == "0"
                && connected == 0,
            format!(
                "listed {listed:?}, server sessions {before}; after closing: listed {left:?}, \
                 server sessions {after}, tabs still connected {connected}"
            ),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

/// Data source and owner of each listed session.
fn names(listed: Vec<SessionInfo<String>>) -> Vec<(String, String)> {
    listed
        .into_iter()
        .map(|info| (info.data_source, info.owner))
        .collect()
}
