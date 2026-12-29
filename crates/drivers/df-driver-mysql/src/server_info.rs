use df_driver_api::{DriverError, ErrorKind, ExecOutcome, ServerInfo};

use crate::MySqlSession;

pub(crate) async fn read(session: &mut MySqlSession) -> Result<ServerInfo, DriverError> {
    let version = match session.run_statement("select version()", &[], 1).await? {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().next().flatten(),
        ExecOutcome::Command { .. } => None,
    };
    let version = version.ok_or_else(|| {
        DriverError::new(ErrorKind::Server, "the server did not report its version")
    })?;
    Ok(ServerInfo {
        product: session.flavor.product().to_owned(),
        version,
    })
}
