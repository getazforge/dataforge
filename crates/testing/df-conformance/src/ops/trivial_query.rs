//! The cheapest statement that proves a session of each engine answers.

use anyhow::{Result, bail};
use df_driver_api::{Engine, ExecOutcome, Session};

/// Runs it on `session`, a session of `engine`, and checks its one value.
pub async fn check(session: &mut dyn Session, engine: Engine) -> Result<()> {
    let (statement, expected) = match engine {
        Engine::Redis => ("PING", "PONG"),
        // Whatever the database holds, no document has this field.
        Engine::MongoDb => ("db.cf_none.countDocuments({cf_none: 1})", "0"),
        _ => ("select 1", "1"),
    };
    match session.execute(statement, 1).await? {
        ExecOutcome::Rows(set) if set.rows == [[Some(expected.to_owned())]] => Ok(()),
        other => bail!("`{statement}` answered {other:?}"),
    }
}
