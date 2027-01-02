//! TLS through rustls, with the `aws-lc-rs` provider (P-02): how every driver checks the
//! server's certificate, and how it says why it refused one.

mod common_name;
mod error;
#[cfg(test)]
mod tests;
mod verify;

use std::sync::Arc;

use df_driver_api::{DriverError, ErrorKind, SslMode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{self, CryptoProvider};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};

pub use error::from_handshake;

use error::{Refused, TlsError};
use verify::{NameCheck, RootsVerifier};

/// The configuration of every TLS connection to the server. Whether TLS is used at all is
/// up to the session's SSL mode, which also decides how the server's certificate is
/// checked, unless `trusted` is the only one to accept, in PEM.
pub fn client_config(mode: &SslMode, trusted: Option<&str>) -> Result<ClientConfig, DriverError> {
    let provider = Arc::new(crypto::aws_lc_rs::default_provider());
    let trusted = trusted
        .map(|pem| CertificateDer::from_pem_slice(pem.as_bytes()))
        .transpose()
        .map_err(TlsError::UnreadableTrusted)?;
    let verifier: Arc<dyn ServerCertVerifier> = match mode {
        _ if trusted.is_some() => Arc::new(KeyHolder {
            provider: provider.clone(),
            trusted,
        }),
        SslMode::Disable | SslMode::Require => Arc::new(KeyHolder {
            provider: provider.clone(),
            trusted: None,
        }),
        SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } => {
            let names = match mode {
                SslMode::VerifyCa { .. } => NameCheck::Skip,
                _ => NameCheck::Host,
            };
            Arc::new(match root_cert {
                Some(path) => RootsVerifier::from_file(path, names, provider.clone())?,
                None => RootsVerifier::from_system(names, provider.clone())?,
            })
        }
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| DriverError::new(ErrorKind::Connection, err.to_string()))?
        // "Dangerous" is rustls's word for any verifier but its own.
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(config)
}

/// The SHA-256 fingerprint of a certificate in PEM, as the errors show it. `None` when it
/// cannot be read.
pub fn fingerprint(pem: &str) -> Option<String> {
    error::fingerprint(&CertificateDer::from_pem_slice(pem.as_bytes()).ok()?)
}

/// Asks nothing of the certificate but to be the trusted one or, without one, nothing at
/// all, which is libpq's `require`. The handshake signatures are checked in both: the
/// server must hold the key of the certificate it presents.
#[derive(Debug)]
struct KeyHolder {
    provider: Arc<CryptoProvider>,
    trusted: Option<CertificateDer<'static>>,
}

impl ServerCertVerifier for KeyHolder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match &self.trusted {
            Some(trusted) if trusted != end_entity => {
                Err(Refused::not_the_trusted(trusted, end_entity).into())
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        crypto::verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        crypto::verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
