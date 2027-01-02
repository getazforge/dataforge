//! Why a certificate or its CA file was refused, as the typed errors of the driver contract.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use df_driver_api::{DriverError, ErrorKind, ServerCertificate};
use rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256;
use rustls::pki_types::{CertificateDer, pem};
use rustls::{CertificateError, OtherError};
use x509_cert::Certificate;
use x509_cert::der::Decode;
use x509_cert::der::pem::{LineEnding, encode_string};
use x509_cert::time::Time;

#[derive(Debug, thiserror::Error)]
pub(super) enum TlsError {
    #[error("cannot use the system's trusted certificates: {0}")]
    SystemRoots(rustls::Error),
    #[error("cannot read the CA file {}: {source}", path.display())]
    UnreadableCaFile { path: PathBuf, source: pem::Error },
    #[error("the CA file {} holds no certificate", path.display())]
    EmptyCaFile { path: PathBuf },
    #[error("invalid certificate in the CA file {}: {source}", path.display())]
    InvalidCaFile {
        path: PathBuf,
        source: rustls::Error,
    },
    #[error("cannot read the certificate trusted for this data source: {0}")]
    UnreadableTrusted(pem::Error),
    #[error("the server's certificate is not trusted: {0}")]
    Untrusted(CertificateError),
    #[error("the server's certificate is not for the host name `{host}`")]
    HostName { host: String },
}

/// Why the server's certificate was refused. It travels through rustls as an error of its
/// own.
#[derive(Debug, thiserror::Error)]
pub(super) enum Refused {
    #[error("{reason}")]
    Unverified {
        reason: CertificateError,
        certificate: CertificateDer<'static>,
    },
    #[error(
        "the server's certificate (SHA-256 fingerprint {offered}) is not the one trusted for \
         this data source (SHA-256 fingerprint {trusted})"
    )]
    NotTheTrusted { trusted: String, offered: String },
}

impl Refused {
    /// `err` as it was, unless it is about `certificate`.
    pub(super) fn wrap(err: rustls::Error, certificate: &CertificateDer<'_>) -> rustls::Error {
        let rustls::Error::InvalidCertificate(reason) = err else {
            return err;
        };
        let certificate = certificate.clone().into_owned();
        Self::Unverified {
            reason,
            certificate,
        }
        .into()
    }

    pub(super) fn not_the_trusted(
        trusted: &CertificateDer<'_>,
        offered: &CertificateDer<'_>,
    ) -> Self {
        let [trusted, offered] = [trusted, offered].map(|der| fingerprint(der).unwrap_or_default());
        Self::NotTheTrusted { trusted, offered }
    }
}

impl From<Refused> for rustls::Error {
    fn from(refused: Refused) -> Self {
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
        DriverError::new(ErrorKind::Connection, err.to_string())
    }
}

/// The error of a handshake with `host` that the server's certificate made fail. `None`
/// for any other failure to connect.
pub fn from_handshake(err: &io::Error, host: &str) -> Option<DriverError> {
    // rustls's error arrives wrapped in an I/O error, which keeps it out of `source`.
    let cause = err.get_ref()?;
    let rustls::Error::InvalidCertificate(reason) = cause.downcast_ref()? else {
        return None;
    };
    let refused = match reason {
        CertificateError::Other(OtherError(other)) => other.downcast_ref::<Refused>(),
        _ => None,
    };
    let (reason, certificate) = match refused {
        Some(Refused::Unverified {
            reason,
            certificate,
        }) => (reason, Some(certificate)),
        Some(other) => {
            return Some(DriverError::new(ErrorKind::Connection, other.to_string()));
        }
        None => (reason, None),
    };
    let typed = match reason {
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            TlsError::HostName {
                host: host.to_owned(),
            }
        }
        other => TlsError::Untrusted(other.clone()),
    };
    let mut error = DriverError::from(typed);
    if let Some((certificate, fingerprint)) =
        certificate.and_then(|certificate| Some((certificate, fingerprint(certificate)?)))
    {
        // Its own authority took a revoked one back: that is not the user's to overrule.
        if *reason != CertificateError::Revoked {
            let described = described(certificate, &error.message, &fingerprint);
            error.refused_certificate = described.map(Box::new);
        }
        error.message += &format!(" (SHA-256 fingerprint {fingerprint})");
    }
    Some(error)
}

/// `None` for a certificate that cannot be read, which the user could not judge.
fn described(
    certificate: &CertificateDer<'_>,
    reason: &str,
    fingerprint: &str,
) -> Option<ServerCertificate> {
    let read = Certificate::from_der(certificate).ok()?.tbs_certificate;
    let date = |time: Time| {
        let date = time.to_date_time().to_string();
        date.replace('T', " ").replace('Z', " UTC")
    };
    Some(ServerCertificate {
        reason: reason.to_owned(),
        fingerprint: fingerprint.to_owned(),
        subject: read.subject.to_string(),
        issuer: read.issuer.to_string(),
        not_before: date(read.validity.not_before),
        not_after: date(read.validity.not_after),
        pem: encode_string("CERTIFICATE", LineEnding::LF, certificate).ok()?,
    })
}
