use df_driver_api::{Engine, SslMode};

use super::PastedUrl;
use crate::connection_form::UrlError;

fn read(url: &str) -> PastedUrl {
    PastedUrl::read(url)
        .unwrap_or_else(|| panic!("{url} is a URI"))
        .unwrap_or_else(|error| panic!("{url}: {error}"))
}

/// `engine user:password@host:port/database mode`, with the file of SQLite as its database.
fn described(url: &str) -> String {
    let PastedUrl {
        fields,
        password,
        ssl_mode,
    } = read(url);
    let mode = ssl_mode.map_or("default".to_owned(), |mode| mode.to_string());
    format!(
        "{} {}:{}@{}:{}/{}{} {mode}",
        fields.engine,
        fields.user.as_deref().unwrap_or("-"),
        password.as_deref().map_or("-", String::as_str),
        fields.host,
        fields.port,
        fields.database,
        fields.path,
    )
}

#[test]
fn every_engine_s_uri_fills_the_form() {
    for (url, expected) in [
        (
            "postgres://user:secret@host:5433/db?sslmode=require",
            "PostgreSQL user:secret@host:5433/db require",
        ),
        (
            " PostgreSQL://user@host\n",
            "PostgreSQL user:-@host:5432/ default",
        ),
        (
            "jdbc:postgresql://host/db?user=ann&password=p%26w&ssl=true",
            "PostgreSQL ann:p&w@host:5432/db verify-full",
        ),
        (
            "mysql://root:pw@db/shop?ssl-mode=REQUIRED",
            "MySQL root:pw@db:3306/shop require",
        ),
        ("mariadb://db:3307", "MariaDB -:-@db:3307/ default"),
        (
            "sqlserver://sa:pw@db/shop?encrypt=false",
            "SQL Server sa:pw@db:1433/shop disable",
        ),
        (
            "jdbc:sqlserver://db:1444;databaseName=shop;user=sa;password=p@w%;encrypt=true",
            "SQL Server sa:p@w%@db:1444/shop verify-full",
        ),
        (
            "mongodb://ann:pw@db/shop?authSource=admin&retryWrites=true",
            "MongoDB ann:pw@db:27017/shop default",
        ),
        ("redis://:pw@cache/2", "Redis -:pw@cache:6379/2 default"),
        ("rediss://cache:6380", "Redis -:-@cache:6380/ verify-full"),
        (
            "sqlite:///data/my%20shop.db?mode=ro",
            "SQLite -:-@:0//data/my shop.db default",
        ),
        ("jdbc:sqlite:shop.db", "SQLite -:-@:0/shop.db default"),
    ] {
        assert_eq!(described(url), expected, "{url}");
    }
}

#[test]
fn escapes_and_ipv6_hosts_are_read() {
    let url = "postgres://ann%40corp:p%3A%2F%40%25w@[2001:db8::7]:6000/my%20db";
    assert_eq!(
        described(url),
        "PostgreSQL ann@corp:p:/@%w@2001:db8::7:6000/my db default"
    );
    assert_eq!(read("redis://[::1]").fields.host, "::1");
    // A raw `@` can only belong to the password.
    assert_eq!(
        described("mysql://a:p@w@db"),
        "MySQL a:p@w@db:3306/ default"
    );
}

#[test]
fn the_tls_mode_is_never_weaker_than_asked() {
    let ca = || Some("/ca.pem".into());
    for (parameters, mode) in [
        ("sslmode=disable", SslMode::Disable),
        ("sslmode=prefer", SslMode::Require),
        ("sslmode=verify-ca", SslMode::VerifyCa { root_cert: None }),
        (
            "sslmode=require&sslrootcert=/ca.pem",
            SslMode::VerifyCa { root_cert: ca() },
        ),
        (
            "sslrootcert=/ca.pem&sslmode=verify-full",
            SslMode::VerifyFull { root_cert: ca() },
        ),
        ("sslmode=require&ssl=false", SslMode::Require),
    ] {
        let url = format!("postgres://db/shop?{parameters}");
        assert_eq!(read(&url).ssl_mode, Some(mode), "{url}");
    }
    let mongodb = |parameters| read(&format!("mongodb://db/?{parameters}")).ssl_mode;
    assert_eq!(
        mongodb("tls=true&tlsCAFile=/ca.pem"),
        Some(SslMode::VerifyFull { root_cert: ca() })
    );
    for url in [
        "mongodb://db/?tls=true&tlsInsecure=true",
        "mongodb://db/?tlsAllowInvalidCertificates=true",
        "sqlserver://db?TrustServerCertificate=true",
        "jdbc:sqlserver://db;encrypt=true;trustServerCertificate=true",
    ] {
        assert_eq!(read(url).ssl_mode, Some(SslMode::Require), "{url}");
    }
    let plain = read("sqlserver://db?encrypt=false&trustServerCertificate=true");
    assert_eq!(plain.ssl_mode, Some(SslMode::Disable));
}

#[test]
fn a_uri_without_a_mode_leaves_it_to_the_default_of_its_host() {
    let verified = |root_cert| Some(SslMode::VerifyFull { root_cert });
    for (url, mode) in [
        ("postgres://db/shop", None),
        ("postgres://db/shop?sslmode=allow", None),
        ("postgres://localhost/shop", None),
        ("mysql://db/shop", None),
        ("postgres://db/shop?ssl=false", Some(SslMode::Disable)),
        // Asking for encryption gives no less than asking for nothing.
        ("postgres://db/shop?ssl=true", verified(None)),
        ("postgres://localhost/shop?ssl=true", Some(SslMode::Require)),
        ("sqlserver://db", None),
        (
            "sqlserver://db?encrypt=true&trustServerCertificate=false",
            verified(None),
        ),
        ("redis://cache", None),
        ("rediss://cache", verified(None)),
        ("rediss://localhost", Some(SslMode::Require)),
        (
            "postgres://db/shop?sslrootcert=/ca.pem",
            verified(Some("/ca.pem".into())),
        ),
    ] {
        assert_eq!(read(url).ssl_mode, mode, "{url}");
    }
}

#[test]
fn a_host_is_no_uri() {
    for text in ["", "db.example.test", "::1", "10.0.0.1:5432", "/run/pg"] {
        assert_eq!(PastedUrl::read(text), None, "{text}");
    }
}

#[test]
fn a_refused_uri_says_why_without_quoting_it() {
    use UrlError::*;
    for (url, expected) in [
        (
            "oracle://ann:hunter2@db",
            UnsupportedScheme("oracle".into()),
        ),
        ("ann:hunter2@db://x", NotAUrl),
        ("postgres://ann:hunter2 @db", NotAUrl),
        ("postgres://ann:hunter2%@db", InvalidPassword),
        ("postgres://ann:1#hunter2@db", InvalidPassword),
        ("postgres://ann:hunter2/x@db", InvalidPort),
        ("postgres://ann:hunter2@", MissingHost),
        ("postgres://ann:hunter2@a,b/shop", InvalidHost),
        ("postgres://ann:hunter2@db?sslmode=hunter2", InvalidTlsMode),
        ("sqlite:", InvalidDatabase),
    ] {
        let error = PastedUrl::read(url)
            .unwrap_or_else(|| panic!("{url} is a URI"))
            .expect_err(url);
        assert_eq!(error, expected, "{url}");
        assert!(!format!("{error} {error:?}").contains("hunter2"), "{url}");
    }
}

#[test]
fn debug_output_leaves_the_password_out() {
    let pasted = read("postgres://ann:hunter2@db");
    assert_eq!(pasted.fields.engine, Engine::Postgres);
    assert!(!format!("{pasted:?}").contains("hunter2"));
}
