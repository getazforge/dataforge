//! TLS through rustls, with the `aws-lc-rs` provider (P-02).

mod common_name;
mod error;
#[cfg(test)]
mod tests;
mod verify;

use std::sync::Arc;

use df_driver_api::{DriverError, ErrorKind, SslMode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{self, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio_postgres_rustls::MakeRustlsConnect;

pub(crate) use error::from_handshake;

use error::TlsError;
use verify::{CaFileVerifier, NameCheck};

/// The connector for every connection to the server. Whether it is used at all is up to
/// the session's SSL mode, which also decides how the server's certificate is checked.
pub(crate) fn connector(mode: &SslMode) -> Result<MakeRustlsConnect, DriverError> {
    let provider = Arc::new(crypto::aws_lc_rs::default_provider());
    let verifier: Arc<dyn ServerCertVerifier> = match mode {
        SslMode::Disable | SslMode::Require => Arc::new(AcceptAnyCertificate(provider.clone())),
        SslMode::VerifyCa { root_cert } | SslMode::VerifyFull { root_cert } => {
            let path = root_cert
                .as_deref()
                .ok_or_else(|| TlsError::NoRootCert(mode.clone()))?;
            let names = match mode {
                SslMode::VerifyCa { .. } => NameCheck::Skip,
                _ => NameCheck::Host,
            };
            Arc::new(CaFileVerifier::from_file(path, names, provider.clone())?)
        }
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| DriverError::new(ErrorKind::Connection, err.to_string()))?
        // "Dangerous" is rustls's word for any verifier but its own.
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(MakeRustlsConnect::new(config))
}

/// libpq's `require`: any certificate is accepted, so the server's identity is not
/// checked. The handshake signatures still are: the server must hold the key of the
/// certificate it presents.
#[derive(Debug)]
struct AcceptAnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.0.signature_verification_algorithms;
        crypto::verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.0.signature_verification_algorithms;
        crypto::verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
