//! Why a certificate or its CA file was refused, as the typed errors of the driver contract.

use std::error::Error as _;
use std::path::PathBuf;

use df_driver_api::{DriverError, ErrorKind, SslMode};
use rustls::CertificateError;
use rustls::pki_types::pem;

#[derive(Debug, thiserror::Error)]
pub(super) enum TlsError {
    #[error("{0} needs a CA file: system root certificates are not supported yet")]
    NoRootCert(SslMode),
    #[error("cannot read the CA file {}: {source}", path.display())]
    UnreadableCaFile { path: PathBuf, source: pem::Error },
    #[error("the CA file {} holds no certificate", path.display())]
    EmptyCaFile { path: PathBuf },
    #[error("invalid certificate in the CA file {}: {source}", path.display())]
    InvalidCaFile {
        path: PathBuf,
        source: rustls::Error,
    },
    #[error("the server's certificate is not trusted: {0}")]
    Untrusted(CertificateError),
    #[error("the server's certificate is not for the host name `{host}`")]
    HostName { host: String },
}

impl From<TlsError> for DriverError {
    fn from(err: TlsError) -> Self {
        let kind = match err {
            TlsError::NoRootCert(_) => ErrorKind::Unsupported,
            _ => ErrorKind::Connection,
        };
        DriverError::new(kind, err.to_string())
    }
}

/// The error of a handshake with `host` that the server's certificate made fail. `None`
/// for any other failure to connect.
pub(crate) fn from_handshake(err: &tokio_postgres::Error, host: &str) -> Option<DriverError> {
    // rustls's error arrives wrapped in an I/O error, which keeps it out of `source`.
    let cause = err.source()?.downcast_ref::<std::io::Error>()?.get_ref()?;
    let rustls::Error::InvalidCertificate(reason) = cause.downcast_ref()? else {
        return None;
    };
    let typed = match reason {
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            TlsError::HostName {
                host: host.to_owned(),
            }
        }
        other => TlsError::Untrusted(other.clone()),
    };
    Some(typed.into())
}
