//! The certificates in `tests/fixtures` are synthetic and expire in a century; their keys
//! were not kept. `self-signed` is what `openssl req -x509 -subj /CN=localhost` makes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{ErrorKind, SslMode};
use rustls::CertificateError;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

use super::client_config;
use super::common_name::common_name;
use super::verify::{NameCheck, RootsVerifier};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn certificate(name: &str) -> CertificateDer<'static> {
    CertificateDer::from_pem_file(fixture(name)).expect("a fixture certificate")
}

/// What `verify-full` with the CA file `ca` says about `server` answering for `host`.
fn verify(ca: &str, server: &str, host: &str, now: UnixTime) -> Result<(), rustls::Error> {
    verify_names(NameCheck::Host, ca, server, host, now)
}

fn verify_names(
    names: NameCheck,
    ca: &str,
    server: &str,
    host: &str,
    now: UnixTime,
) -> Result<(), rustls::Error> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = RootsVerifier::from_file(&fixture(ca), names, provider).expect("a fixture CA");
    let host = ServerName::try_from(host.to_owned()).expect("a host name");
    verifier
        .check(&certificate(server), &[], &host, &[], now)
        .map(|_| ())
}

fn is_name_mismatch(result: &Result<(), rustls::Error>) -> bool {
    matches!(
        result,
        Err(rustls::Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }
        ))
    )
}

#[test]
fn accepts_a_trusted_certificate_for_its_host() {
    for (ca, server, host) in [
        ("self-signed.crt", "self-signed.crt", "localhost"),
        ("self-signed.crt", "self-signed.crt", "LocalHost"),
        ("ca.crt", "leaf-cn.crt", "db.example"),
        ("ca.crt", "leaf-san.crt", "db.example"),
        ("ca.crt", "leaf-san.crt", "192.0.2.7"),
    ] {
        let result = verify(ca, server, host, UnixTime::now());
        assert_eq!(result, Ok(()), "{server} as {host}");
    }
}

#[test]
fn refuses_a_host_the_certificate_does_not_name() {
    for (ca, server, host) in [
        ("self-signed.crt", "self-signed.crt", "127.0.0.1"),
        ("self-signed.crt", "self-signed.crt", "db.example"),
        ("ca.crt", "leaf-cn.crt", "localhost"),
        // It has alternative names, so its common name does not count.
        ("ca.crt", "leaf-san.crt", "other.example"),
    ] {
        let result = verify(ca, server, host, UnixTime::now());
        assert!(is_name_mismatch(&result), "{server} as {host}: {result:?}");
    }
}

#[test]
fn verify_ca_does_not_check_the_name() {
    for (ca, server, host) in [
        ("self-signed.crt", "self-signed.crt", "127.0.0.1"),
        ("self-signed.crt", "self-signed.crt", "db.invalid"),
        ("ca.crt", "leaf-cn.crt", "db.invalid"),
        ("ca.crt", "leaf-san.crt", "db.invalid"),
    ] {
        let result = verify_names(NameCheck::Skip, ca, server, host, UnixTime::now());
        assert_eq!(result, Ok(()), "{server} as {host}");
    }
}

#[test]
fn refuses_a_certificate_the_ca_file_does_not_vouch_for() {
    for (server, host) in [
        ("self-signed.crt", "localhost"),
        ("leaf-cn.crt", "db.example"),
        ("leaf-san.crt", "db.example"),
    ] {
        for names in [NameCheck::Host, NameCheck::Skip] {
            let result = verify_names(names, "other-ca.crt", server, host, UnixTime::now());
            assert_eq!(
                result,
                Err(CertificateError::UnknownIssuer.into()),
                "{server}, {names:?}"
            );
        }
    }
}

#[test]
fn without_a_ca_file_only_what_the_system_trusts_is_accepted() {
    for (server, host) in [
        ("self-signed.crt", "localhost"),
        ("leaf-san.crt", "db.example"),
    ] {
        for names in [NameCheck::Host, NameCheck::Skip] {
            let provider = Arc::new(aws_lc_rs::default_provider());
            let verifier = RootsVerifier::from_system(names, provider).expect("the system's roots");
            let host = ServerName::try_from(host).expect("a host name");
            let result = verifier.check(&certificate(server), &[], &host, &[], UnixTime::now());
            assert!(
                matches!(result, Err(rustls::Error::InvalidCertificate(_))),
                "{server}, {names:?}: {result:?}"
            );
        }
    }
}

#[test]
fn refuses_the_supplied_certificate_once_it_has_expired() {
    let two_centuries = Duration::from_secs(200 * 366 * 24 * 3600);
    let later = UnixTime::since_unix_epoch(two_centuries);
    for names in [NameCheck::Host, NameCheck::Skip] {
        let ca = "self-signed.crt";
        let result = verify_names(names, ca, ca, "localhost", later);
        assert!(
            matches!(
                result,
                Err(rustls::Error::InvalidCertificate(
                    CertificateError::Expired | CertificateError::ExpiredContext { .. }
                ))
            ),
            "{names:?}: {result:?}"
        );
    }
}

#[test]
fn types_the_errors_of_the_ca_file() {
    for (root_cert, message) in [
        (fixture("missing.crt"), "cannot read the CA file"),
        (fixture(""), "cannot read the CA file"),
        (
            Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
            "holds no certificate",
        ),
    ] {
        let root_cert = Some(root_cert);
        let verify_ca = SslMode::VerifyCa {
            root_cert: root_cert.clone(),
        };
        for mode in [verify_ca, SslMode::VerifyFull { root_cert }] {
            let err = client_config(&mode).expect_err("a refusal");
            assert_eq!(err.kind, ErrorKind::Connection, "{err}");
            assert!(err.message.contains(message), "{err}");
        }
    }
}

#[test]
fn reads_the_common_name_and_survives_truncation() {
    let der = certificate("self-signed.crt");
    assert_eq!(common_name(&der), Some("localhost"));
    assert_eq!(common_name(&certificate("leaf-cn.crt")), Some("db.example"));
    for end in 0..der.len() {
        assert_eq!(common_name(&der[..end]), None, "{end}");
    }
}

#[test]
fn a_refusal_carries_the_fingerprint_openssl_prints() {
    let fingerprint = super::error::fingerprint(&certificate("self-signed.crt"));
    assert_eq!(
        fingerprint.as_deref(),
        Some(
            "26:0C:2C:2B:1D:08:C4:DA:E3:D3:FD:9B:9C:AC:0A:62:93:57:2E:70:31:BA:17:45:69:A4:A1:81:58:9A:11:0A"
        )
    );
}
