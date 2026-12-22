use df_driver_api::{DriverError, ErrorKind, ExecOutcome, ServerInfo, Session};

use crate::PgSession;

pub(crate) async fn read(session: &mut PgSession) -> Result<ServerInfo, DriverError> {
    let version = match session.execute("show server_version", 1).await? {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    };
    let version = version.ok_or_else(|| {
        DriverError::new(ErrorKind::Server, "the server did not report its version")
    })?;
    Ok(ServerInfo {
        product: "PostgreSQL".to_owned(),
        version,
    })
}
