//! libpq's `verify-ca` and `verify-full`: the certificate has to chain to the CA file, or
//! to the system's roots without one, and, for the latter, name the host.

use std::path::Path;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{WebPkiServerVerifier, verify_server_name};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, DigitallySignedStruct, RootCertStore, SignatureScheme};
use rustls_platform_verifier::Verifier as SystemVerifier;

use super::common_name::common_name;
use super::error::{Refused, TlsError};

/// rustls's own verification, widened in the two places where it refuses what libpq
/// accepts from a self-signed server.
#[derive(Debug)]
pub(super) struct RootsVerifier {
    chain: Arc<dyn ServerCertVerifier>,
    /// The certificates of the CA file; none for the system's roots.
    trusted: Vec<CertificateDer<'static>>,
    names: NameCheck,
    /// Whether `chain` refuses the name only of a certificate it trusts, as rustls does.
    /// Otherwise its refusal of the name stands: it may hide that the chain is bad.
    checks_name_last: bool,
}

/// What is asked of the name in a certificate the roots vouch for.
#[derive(Clone, Copy, Debug)]
pub(super) enum NameCheck {
    /// It has to be the host's (`verify-full`).
    Host,
    /// Nothing (`verify-ca`).
    Skip,
}

impl RootsVerifier {
    pub(super) fn from_file(
        path: &Path,
        names: NameCheck,
        provider: Arc<CryptoProvider>,
    ) -> Result<Self, TlsError> {
        let unreadable = |source| TlsError::UnreadableCaFile {
            path: path.to_owned(),
            source,
        };
        let trusted = CertificateDer::pem_file_iter(path)
            .map_err(unreadable)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(unreadable)?;
        if trusted.is_empty() {
            return Err(TlsError::EmptyCaFile {
                path: path.to_owned(),
            });
        }
        let invalid = |source| TlsError::InvalidCaFile {
            path: path.to_owned(),
            source,
        };
        let mut roots = RootCertStore::empty();
        for certificate in &trusted {
            roots.add(certificate.clone()).map_err(invalid)?;
        }
        let chain = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .map_err(|err| invalid(rustls::Error::General(err.to_string())))?;
        Ok(Self {
            chain,
            trusted,
            names,
            checks_name_last: true,
        })
    }

    pub(super) fn from_system(
        names: NameCheck,
        provider: Arc<CryptoProvider>,
    ) -> Result<Self, TlsError> {
        let chain = SystemVerifier::new(provider).map_err(TlsError::SystemRoots)?;
        Ok(Self {
            chain: Arc::new(chain),
            trusted: Vec::new(),
            names,
            // Those two verify by themselves; elsewhere rustls does, with the system's roots.
            checks_name_last: !cfg!(any(windows, target_vendor = "apple")),
        })
    }

    /// The refusal in rustls's own terms.
    pub(super) fn check(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let verified = self.chain.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        match verified {
            Ok(verified) => return Ok(verified),
            // The chain is good; only the name is in question.
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) if self.checks_name_last => {}
            // The very certificate the user supplied: it is trusted as it is.
            Err(err) if is_authority_as_server(&err) => {
                if !self.trusted.contains(end_entity) {
                    return Err(CertificateError::UnknownIssuer.into());
                }
            }
            Err(err) => return Err(err),
        }
        if let NameCheck::Host = self.names {
            check_name(end_entity, server_name)?;
        }
        Ok(ServerCertVerified::assertion())
    }
}

/// `openssl req -x509` marks a self-signed certificate as an authority, which rustls
/// refuses to see on a server. It reports this only after the certificate has passed the
/// check of its validity period.
fn is_authority_as_server(err: &rustls::Error) -> bool {
    // The type behind `Other` belongs to a crate this one does not depend on.
    matches!(
        err,
        rustls::Error::InvalidCertificate(CertificateError::Other(other))
            if other.to_string().contains("CaUsedAsEndEntity")
    )
}

/// The host name check. A certificate with no alternative names is matched by its common
/// name, as libpq does.
fn check_name(
    end_entity: &CertificateDer<'_>,
    server_name: &ServerName<'_>,
) -> Result<(), rustls::Error> {
    let Err(err) = verify_server_name(&ParsedCertificate::try_from(end_entity)?, server_name)
    else {
        return Ok(());
    };
    let no_alternative_names = matches!(
        &err,
        rustls::Error::InvalidCertificate(CertificateError::NotValidForNameContext {
            presented,
            ..
        }) if presented.is_empty()
    );
    match server_name {
        ServerName::DnsName(host)
            if no_alternative_names
                && common_name(end_entity)
                    .is_some_and(|name| name.eq_ignore_ascii_case(host.as_ref())) =>
        {
            Ok(())
        }
        _ => Err(err),
    }
}

impl ServerCertVerifier for RootsVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.check(end_entity, intermediates, server_name, ocsp_response, now)
            .map_err(|err| Refused::wrap(err, end_entity))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.chain.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.chain.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.chain.supported_verify_schemes()
    }
}
