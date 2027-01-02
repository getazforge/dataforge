//! A TLS server for the tests, in front of a test server that speaks plain text, with a
//! certificate made for the run by `openssl`.

#![allow(clippy::expect_used, reason = "a test stops at what it cannot set up")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::sign::{CertifiedKey, SingleCertAndKey};

/// A certificate for `localhost`, signed with its own key, and that key. Dropping it
/// removes the files.
#[derive(Debug)]
pub struct Identity {
    pub certificate: PathBuf,
    pub key: PathBuf,
}

impl Identity {
    /// Written in `folder`, which each test binary has as `CARGO_TARGET_TMPDIR`. Valid for
    /// `days`; see [`Self::expired`] for none.
    pub fn new(folder: &Path, name: &str, days: u32) -> Self {
        let file = |extension: &str| folder.join(format!("{name}.{extension}"));
        let (certificate, key) = (file("crt"), file("key"));
        let (request, extensions) = (file("csr"), file("ext"));
        std::fs::write(&extensions, "subjectAltName=DNS:localhost").expect("writes a file");
        run(openssl(&[
            "req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -batch",
            "-subj /CN=localhost",
        ])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&request));
        // `req -x509` takes no validity of zero days; `x509` does.
        run(openssl(&["x509 -req -days", &days.to_string()])
            .arg("-extfile")
            .arg(&extensions)
            .arg("-in")
            .arg(&request)
            .arg("-signkey")
            .arg(&key)
            .arg("-out")
            .arg(&certificate));
        for file in [request, extensions] {
            let _ = std::fs::remove_file(file);
        }
        Self { certificate, key }
    }

    /// One whose validity has ended.
    pub async fn expired(folder: &Path, name: &str) -> Self {
        let identity = Self::new(folder, name, 0);
        // Certificates count time in whole seconds.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        identity
    }

    /// With the line ends the drivers give a certificate; `openssl` writes those of Windows
    /// there.
    pub fn pem(&self) -> String {
        let pem = std::fs::read_to_string(&self.certificate).expect("a certificate");
        pem.replace("\r\n", "\n")
    }
}

impl Drop for Identity {
    fn drop(&mut self) {
        for file in [&self.certificate, &self.key] {
            let _ = std::fs::remove_file(file);
        }
    }
}

fn openssl(options: &[&str]) -> Command {
    let mut command = Command::new("openssl");
    command.args(options.iter().flat_map(|words| words.split(' ')));
    command
}

fn run(command: &mut Command) {
    let output = command.output().expect("runs openssl");
    assert!(output.status.success(), "{output:?}");
}

/// What comes before the handshake.
#[derive(Clone, Copy, Debug)]
pub enum Protocol {
    /// Nothing.
    Tls,
    /// The client asks for TLS as PostgreSQL's do.
    Postgres,
}

/// Starts a TLS server that hands what it decrypts to `upstream`, and returns its port on
/// 127.0.0.1 with the count of the bytes clients sent after the handshake. A key that is
/// not the certificate's is used all the same.
pub async fn front(
    identity: &Identity,
    protocol: Protocol,
    upstream: String,
) -> (u16, Arc<AtomicUsize>) {
    let certificate = CertificateDer::from_pem_file(&identity.certificate).expect("a certificate");
    let key = PrivateKeyDer::from_pem_file(&identity.key).expect("a key");
    let provider = aws_lc_rs::default_provider();
    let key = provider
        .key_provider
        .load_private_key(key)
        .expect("a key to sign with");
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("the protocol versions")
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(CertifiedKey::new(
            vec![certificate],
            key,
        ))));
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("its address").port();
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(serve(
                socket,
                protocol,
                acceptor,
                upstream.clone(),
                count.clone(),
            ));
        }
    });
    (port, received)
}

async fn serve(
    mut socket: TcpStream,
    protocol: Protocol,
    acceptor: TlsAcceptor,
    upstream: String,
    received: Arc<AtomicUsize>,
) {
    if let Protocol::Postgres = protocol {
        // An SSLRequest: its length and its code.
        if socket.read_exact(&mut [0; 8]).await.is_err() || socket.write_all(b"S").await.is_err() {
            return;
        }
    }
    let Ok(client) = acceptor.accept(socket).await else {
        return;
    };
    // Without one the client sees its connection end.
    let Ok(server) = TcpStream::connect(upstream).await else {
        return;
    };
    let (mut from_client, mut to_client) = tokio::io::split(client);
    let (mut from_server, mut to_server) = server.into_split();
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut from_server, &mut to_client).await;
        // Or the client would wait for more.
        let _ = to_client.shutdown().await;
    });
    let mut buffer = [0; 4096];
    while let Ok(read @ 1..) = from_client.read(&mut buffer).await {
        received.fetch_add(read, Ordering::SeqCst);
        if to_server.write_all(&buffer[..read]).await.is_err() {
            break;
        }
    }
}
