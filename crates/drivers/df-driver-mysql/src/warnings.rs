//! What the server warned about the last statement, which it keeps only until the next.

use std::fmt;

use df_driver_api::DriverError;
use mysql_async::prelude::Queryable;

use crate::{MySqlSession, error, link};

/// One row of `show warnings`.
pub(crate) struct Warning {
    level: String,
    pub(crate) code: u16,
    message: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.level, self.code, self.message)
    }
}

/// The warnings of the statement just run. Nothing is sent when it left none.
pub(crate) async fn read(session: &mut MySqlSession) -> Result<Vec<Warning>, DriverError> {
    let (conn, link) = link::live(&mut session.conn, &session.link)?;
    if conn.get_warnings() == 0 {
        return Ok(Vec::new());
    }
    let sql = "show warnings";
    link.start_statement().await?;
    session.sent.push(sql.to_owned());
    // As plain text: preparing a statement clears the warnings.
    let rows = link
        .guard(async {
            let rows = conn.query::<(String, u16, String), _>(sql).await;
            rows.map_err(error::from_mysql)
        })
        .await?;
    Ok(rows
        .into_iter()
        .map(|(level, code, message)| Warning {
            level,
            code,
            message,
        })
        .collect())
}
