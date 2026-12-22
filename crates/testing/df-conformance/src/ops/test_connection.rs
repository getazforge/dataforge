//! `test_connection`: connect to a data source, report the server and save nothing.

use super::{Check, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source"])?;
    let profile = env.profile(params.str("data_source")?)?;
    let tested = df_core::test_connection(&profile, env.secrets.as_ref()).await;
    let version = env.native.value("show server_version").await?;

    let mut outcome = OpOutcome {
        error: tested.as_ref().err().map(ToString::to_string),
        ..OpOutcome::default()
    };
    outcome.report = report_checks(case, |line| match line {
        "success, with the server product name PostgreSQL and its version" => Some(Check::new(
            tested
                .as_ref()
                .is_ok_and(|info| info.product == "PostgreSQL" && info.version == version),
            format!("app reports: {tested:?}; the server's version is {version}"),
        )),
        _ => None,
    });
    Ok(outcome)
}
