//! `list_drivers`: what the build bundles, each driver proven by a session and a query.

use anyhow::{Result, bail, ensure};
use df_core::{BundledDriver, ConnectionProfile};
use df_driver_api::{Engine, ExecOutcome};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::{Env, mssql_skipped};

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["network"])?;
    // DataForge has no code that downloads a driver, so there is no network to cut:
    // "offline" is the only way it runs, and the servers used here are local.
    let network = params.str("network")?;
    if network != "offline" {
        return Err(OpError::Pending(format!(
            "network `{network}` is not implemented yet"
        )));
    }

    let mut drivers = Vec::new();
    let mut skipped = false;
    for driver in df_core::bundled_drivers() {
        if driver.engine == Engine::SqlServer && mssql_skipped() {
            skipped = true;
            continue;
        }
        drivers.push((driver, try_driver(env, case, driver).await));
    }
    let usable = !drivers.is_empty() && drivers.iter().all(|(_, tried)| tried.is_ok());
    let detail = drivers
        .iter()
        .map(|(driver, tried)| {
            let state = match tried {
                Ok(()) => "usable".to_owned(),
                Err(err) => format!("failed: {err:#}"),
            };
            format!(
                "{}: {} {}, {state}",
                driver.engine, driver.name, driver.version
            )
        })
        .collect::<Vec<_>>()
        .join("; ");

    Ok(OpOutcome {
        report: report_checks(case, |line| match line {
            "each bundled engine reports a driver name and version and is usable with the network disabled" =>
            {
                // A driver left untried keeps the line unchecked, not passed.
                (!(skipped && usable)).then(|| Check::new(usable, format!("app reports: {detail}")))
            }
            _ => None,
        }),
        ..OpOutcome::default()
    })
}

/// Connects to a local database of the driver's engine and runs a query on it.
async fn try_driver(env: &Env, case: &Case, driver: BundledDriver) -> Result<()> {
    ensure!(
        !driver.name.is_empty() && !driver.version.is_empty(),
        "no driver name or version"
    );
    match driver.engine {
        Engine::Postgres => query(env, &env.default_profile(), "select 1", "1").await,
        Engine::MySql => query(env, &env.profile("mysql")?, "select 1", "1").await,
        Engine::MariaDb => query(env, &env.profile("mariadb")?, "select 1", "1").await,
        Engine::SqlServer => query(env, &env.profile("mssql")?, "select 1", "1").await,
        Engine::Redis => query(env, &env.profile("redis")?, "PING", "PONG").await,
        Engine::MongoDb => {
            // Whatever the database holds, no document has this field.
            let count = "db.cf_none.countDocuments({cf_none: 1})";
            query(env, &env.profile("mongo")?, count, "0").await
        }
        Engine::Sqlite => {
            // A new file in the work directory, removed when `file` is dropped.
            let file = env.sqlite_case(&case.id)?;
            query(&file.env, &file.env.default_profile(), "select 1", "1").await
        }
    }
}

/// Runs `sql`, whose one value is to be `expected`.
async fn query(env: &Env, profile: &ConnectionProfile, sql: &str, expected: &str) -> Result<()> {
    let mut session = df_core::open_session(profile, env.secrets.as_ref()).await?;
    match session.execute(sql, 1).await? {
        ExecOutcome::Rows(set) if set.rows == [[Some(expected.to_owned())]] => Ok(()),
        other => bail!("`{sql}` answered {other:?}"),
    }
}
