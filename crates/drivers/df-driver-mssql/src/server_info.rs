use df_driver_api::{DriverError, ErrorKind, ExecOutcome, ServerInfo, Session};

use crate::MssqlSession;

const VERSION: &str = "select cast(serverproperty('ProductVersion') as nvarchar(128))";

pub(crate) async fn read(session: &mut MssqlSession) -> Result<ServerInfo, DriverError> {
    let version = match session.execute(VERSION, 1).await? {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    };
    let version = version.ok_or_else(|| {
        DriverError::new(ErrorKind::Server, "the server did not report its version")
    })?;
    Ok(ServerInfo {
        product: "SQL Server".to_owned(),
        version,
    })
}
