use super::{ConnectionFields, UrlEngine, UrlError};

fn fields(
    engine: UrlEngine,
    host: &str,
    port: u16,
    database: &str,
    user: Option<&str>,
) -> ConnectionFields {
    ConnectionFields {
        engine: engine.engine(),
        host: host.to_owned(),
        port,
        database: database.to_owned(),
        user: user.map(str::to_owned),
        path: String::new(),
    }
}

#[test]
fn parses_every_accepted_form() {
    use UrlEngine::{MariaDb, MongoDb, MySql, Postgres};
    let table = [
        (
            "mongodb://audit@db/shop?authSource=admin&directConnection=true",
            fields(MongoDb, "db", 27017, "shop", Some("audit")),
        ),
        ("mongodb://db/?", fields(MongoDb, "db", 27017, "", None)),
        (
            "postgres://db/shop",
            fields(Postgres, "db", 5432, "shop", None),
        ),
        (
            "postgresql://db:6000/shop",
            fields(Postgres, "db", 6000, "shop", None),
        ),
        (
            "jdbc:postgresql://127.0.0.1:55432/shop",
            fields(Postgres, "127.0.0.1", 55432, "shop", None),
        ),
        ("mysql://db/shop", fields(MySql, "db", 3306, "shop", None)),
        (
            "jdbc:mysql://127.0.0.1:53306/shop",
            fields(MySql, "127.0.0.1", 53306, "shop", None),
        ),
        ("mariadb://db", fields(MariaDb, "db", 3306, "", None)),
        (
            "JDBC:MariaDB://db:3307/",
            fields(MariaDb, "db", 3307, "", None),
        ),
        (
            "  postgres://db/shop\n",
            fields(Postgres, "db", 5432, "shop", None),
        ),
        (
            "postgres://[::1]/shop",
            fields(Postgres, "::1", 5432, "shop", None),
        ),
        (
            "mysql://[2001:db8::7]:3310/shop",
            fields(MySql, "2001:db8::7", 3310, "shop", None),
        ),
        (
            "postgres://[fe80::1%25eth0]/shop",
            fields(Postgres, "fe80::1%eth0", 5432, "shop", None),
        ),
        (
            "postgres://ann%40corp%3Aro@db/my%20shop",
            fields(Postgres, "db", 5432, "my shop", Some("ann@corp:ro")),
        ),
        (
            "postgres://jos%C3%A9@db",
            fields(Postgres, "db", 5432, "", Some("josé")),
        ),
    ];
    for (url, expected) in table {
        assert_eq!(url.parse(), Ok(expected), "{url}");
    }
}

#[test]
fn writes_the_native_form_which_reads_back_the_same() {
    use UrlEngine::{MariaDb, MongoDb, MySql, Postgres};
    let table = [
        (
            fields(Postgres, "127.0.0.1", 55432, "shop", None),
            "postgres://127.0.0.1:55432/shop",
        ),
        (
            fields(MySql, "db.example.test", 3306, "shop", Some("audit")),
            "mysql://audit@db.example.test:3306/shop",
        ),
        (fields(MariaDb, "db", 3306, "", None), "mariadb://db:3306"),
        (
            fields(MongoDb, "db", 27017, "shop", None),
            "mongodb://db:27017/shop",
        ),
        (
            fields(Postgres, "::1", 5432, "shop", None),
            "postgres://[::1]:5432/shop",
        ),
        (
            fields(Postgres, "fe80::1%eth0", 5432, "shop", None),
            "postgres://[fe80::1%25eth0]:5432/shop",
        ),
        (
            fields(Postgres, "db", 5432, "a/b?c#d@e", Some("ann@corp:ro %")),
            "postgres://ann%40corp%3Aro%20%25@db:5432/a%2Fb%3Fc%23d%40e",
        ),
        (
            fields(Postgres, "/var/run/postgresql", 5432, "shop", None),
            "postgres://%2Fvar%2Frun%2Fpostgresql:5432/shop",
        ),
    ];
    for (fields, url) in table {
        assert_eq!(fields.to_url().as_deref(), Some(url));
        assert_eq!(url.parse(), Ok(fields), "{url}");
    }
}

#[test]
fn rejects_what_it_would_have_to_guess() {
    use UrlError::*;
    let table = [
        ("", NotAUrl),
        ("shop", NotAUrl),
        ("select 1", NotAUrl),
        ("postgres:db/shop", NotAUrl),
        ("postgres://db/shop\npostgres://db/other", NotAUrl),
        ("http://db/shop", UnsupportedScheme("http".to_owned())),
        (
            "jdbc:sqlserver://db",
            UnsupportedScheme("sqlserver".to_owned()),
        ),
        ("postgres://ann:secret@db/shop", Password),
        ("postgres://db/shop?sslmode=require", Parameters),
        ("postgres://db/shop?authSource=admin", Parameters),
        ("mongodb://db/shop?authSource=shop", Parameters),
        ("mongodb://db/shop?replicaSet=rs0", Parameters),
        (
            "mongodb+srv://db/shop",
            UnsupportedScheme("mongodb+srv".to_owned()),
        ),
        ("postgres://db/shop#x", Parameters),
        ("postgres://", MissingHost),
        ("postgres:///shop", MissingHost),
        ("postgres://ann@:5432", MissingHost),
        ("postgres://[::1/shop", InvalidHost),
        ("postgres://[db]/shop", InvalidHost),
        ("postgres://[::1]5432", InvalidHost),
        ("postgres://a,b/shop", InvalidHost),
        ("postgres://db%zz", InvalidHost),
        ("postgres://::1/shop", MissingHost),
        ("postgres://db:/shop", InvalidPort),
        ("postgres://db:0/shop", InvalidPort),
        ("postgres://db:65536/shop", InvalidPort),
        ("postgres://db:+1/shop", InvalidPort),
        // The raw `/` ends the authority, leaving an `@` in the database.
        ("postgres://ann:12/34@db", InvalidDatabase),
        ("postgres://@db/shop", InvalidUser),
        ("postgres://a@b@db/shop", InvalidUser),
        ("postgres://a%2@db/shop", InvalidUser),
        ("postgres://%FF@db/shop", InvalidUser),
        ("postgres://db/shop/", InvalidDatabase),
        ("postgres://db/a@b", InvalidDatabase),
        ("postgres://db/%00", InvalidDatabase),
    ];
    for (url, error) in table {
        assert_eq!(url.parse::<ConnectionFields>(), Err(error), "{url}");
    }
}
