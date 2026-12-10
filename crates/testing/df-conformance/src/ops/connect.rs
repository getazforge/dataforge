//! `connect`: open a session on a data source with the given authentication.

use super::{OpError, OpOutcome, OpResult, Params, open_session};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, _case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source", "auth"])?;
    let data_source = params.str("data_source")?;
    match params.str("auth")? {
        "password" => {}
        other => {
            return Err(OpError::Pending(format!(
                "authentication `{other}` is not implemented yet"
            )));
        }
    }
    let session = open_session(env, Some(data_source)).await?;
    Ok(OpOutcome {
        state_session: Some(session),
        ..OpOutcome::default()
    })
}
