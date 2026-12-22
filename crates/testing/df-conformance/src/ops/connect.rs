//! `connect`: open a session on a data source with the given authentication and SSL mode.

use df_driver_api::{DriverError, ExecOutcome, Session, SslMode};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source", "auth", "ssl_mode"])?;
    let mut profile = env.profile(params.str("data_source")?)?;
    match params.opt_str("auth")?.unwrap_or("password") {
        "password" => {}
        other => {
            return Err(OpError::Pending(format!(
                "authentication `{other}` is not implemented yet"
            )));
        }
    }
    if let Some(name) = params.opt_str("ssl_mode")? {
        profile.config.ssl_mode = name
            .parse::<SslMode>()
            .map_err(|err| OpError::Pending(err.message))?;
    }
    let mut session = df_core::open_session(&profile, env.secrets.as_ref()).await?;
    let encrypted = is_encrypted(session.as_mut()).await?;

    let report = report_checks(case, |line| match line {
        "the session is encrypted" => Some(Check::new(
            encrypted,
            format!("the server reports pg_stat_ssl.ssl = {encrypted} for this session"),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        sent: session.take_sent(),
        report,
        state_session: Some(session),
        ..OpOutcome::default()
    })
}

/// What the server says about the session's own connection.
async fn is_encrypted(session: &mut dyn Session) -> Result<bool, DriverError> {
    let sql = "select ssl from pg_stat_ssl where pid = pg_backend_pid()";
    let ExecOutcome::Rows(set) = session.execute(sql, 1).await? else {
        return Ok(false);
    };
    Ok(set.rows.first().and_then(|row| row[0].as_deref()) == Some("t"))
}
