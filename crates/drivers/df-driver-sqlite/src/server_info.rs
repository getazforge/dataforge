use df_driver_api::{DriverError, ErrorKind, ExecOutcome, ServerInfo, Session};

use crate::SqliteSession;

/// There is no server: the version is the bundled library's.
pub(crate) async fn read(session: &mut SqliteSession) -> Result<ServerInfo, DriverError> {
    let version = match session.execute("select sqlite_version()", 1).await? {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    };
    let version = version
        .ok_or_else(|| DriverError::new(ErrorKind::Server, "SQLite did not report its version"))?;
    Ok(ServerInfo {
        product: "SQLite".to_owned(),
        version,
    })
}
