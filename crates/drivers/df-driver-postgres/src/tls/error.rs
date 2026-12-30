//! Why a certificate or its CA file was refused, as the typed errors of the driver contract.

use std::error::Error as _;
use std::path::PathBuf;
use std::sync::Arc;

use df_driver_api::{DriverError, ErrorKind, SslMode};
use rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256;
use rustls::pki_types::{CertificateDer, pem};
use rustls::{CertificateError, OtherError};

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

/// Why the server's certificate was refused, with the fingerprint that tells which one it
/// is. It travels through rustls as an error of its own.
#[derive(Debug, thiserror::Error)]
#[error("{reason}")]
pub(super) struct Refused {
    reason: CertificateError,
    /// The SHA-256 of the certificate, as `openssl x509 -fingerprint` prints it.
    fingerprint: Option<String>,
}

impl Refused {
    /// `err` as it was, unless it is about `certificate`.
    pub(super) fn wrap(err: rustls::Error, certificate: &CertificateDer<'_>) -> rustls::Error {
        let rustls::Error::InvalidCertificate(reason) = err else {
            return err;
        };
        let refused = Self {
            reason,
            fingerprint: fingerprint(certificate),
        };
        CertificateError::Other(OtherError(Arc::new(refused))).into()
    }
}

/// `None` never happens: the suite is a TLS 1.3 one, which its type does not say.
pub(super) fn fingerprint(certificate: &CertificateDer<'_>) -> Option<String> {
    // The SHA-256 rustls already brings.
    let suite = TLS13_AES_128_GCM_SHA256.tls13()?;
    let hash = suite.common.hash_provider.hash(certificate);
    let bytes: Vec<_> = hash.as_ref().iter().map(|b| format!("{b:02X}")).collect();
    Some(bytes.join(":"))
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
    let refused = match reason {
        CertificateError::Other(OtherError(other)) => other.downcast_ref::<Refused>(),
        _ => None,
    };
    let typed = match refused.map_or(reason, |refused| &refused.reason) {
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            TlsError::HostName {
                host: host.to_owned(),
            }
        }
        other => TlsError::Untrusted(other.clone()),
    };
    let mut error = DriverError::from(typed);
    if let Some(fingerprint) = refused.and_then(|refused| refused.fingerprint.as_ref()) {
        error.message += &format!(" (SHA-256 fingerprint {fingerprint})");
    }
    Some(error)
}
