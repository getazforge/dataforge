//! The data sources the fixture was saved with, in the order they were listed.

use df_core::connection::{
    AiAccess, ConnectionProfile, Environment, PasswordStorage, SavedProfile, SourceColor,
    SourceLabel,
};
use df_core::{DdlMapping, DdlSource};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::SecretRef;
use forge_ssh::{SshAuth, SshConfig};

/// What every source has in common; each one then says where it differs.
fn source(name: &str, engine: Engine, host: &str, port: u16) -> SavedProfile {
    SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: name.into(),
                engine,
                host: host.into(),
                host_addr: None,
                port,
                database: "shop".into(),
                user: Some("demo".into()),
                read_only: false,
                ssl_mode: SslMode::Disable,
                properties: Vec::new(),
                trusted_certificate: None,
            },
            password: Some(SecretRef::new(format!("demo-ref-{port}"))),
            application_name: None,
            ssh: None,
            ddl: None,
        },
        storage: PasswordStorage::Keychain,
        ai_access: AiAccess::Off,
    }
}

fn label(color: SourceColor, environment: Environment) -> SourceLabel {
    SourceLabel {
        color: Some(color),
        environment: Some(environment),
        no_history: false,
    }
}

fn root_cert() -> Option<std::path::PathBuf> {
    Some("/etc/demo/ca.crt".into())
}

pub(super) fn profiles() -> Vec<(SavedProfile, SourceLabel)> {
    let mut postgres = source("shop-postgres", Engine::Postgres, "db.example.test", 5432);
    postgres.profile.config.ssl_mode = SslMode::VerifyFull {
        root_cert: root_cert(),
    };
    postgres.profile.config.properties = vec![
        ("statement_timeout".into(), "5000".into()),
        ("search_path".into(), "sales".into()),
    ];
    postgres.profile.application_name = Some("demo-app".into());
    postgres.profile.ssh = Some(
        SshConfig {
            host: "bastion.example.test".into(),
            port: 2222,
            user: "tunnel".into(),
            auth: SshAuth::KeyFile("/etc/demo/tunnel_ed25519".into()),
            known_hosts: "/etc/demo/known_hosts".into(),
        }
        .into(),
    );
    postgres.ai_access = AiAccess::ReadOnly;

    // A remote PostgreSQL with SSL off, which a new source would no longer get.
    let mut legacy = source("shop-legacy", Engine::Postgres, "legacy.example.test", 5433);
    legacy.storage = PasswordStorage::Session;

    let mut mysql = source("shop-mysql", Engine::MySql, "mysql.example.test", 3306);
    mysql.profile.config.ssl_mode = SslMode::Require;
    mysql.profile.config.read_only = true;
    mysql.storage = PasswordStorage::Never;

    let mut mariadb = source("shop-mariadb", Engine::MariaDb, "maria.example.test", 3307);
    mariadb.profile.config.ssl_mode = SslMode::VerifyCa {
        root_cert: root_cert(),
    };

    let mut sqlite = source("shop-sqlite", Engine::Sqlite, "", 0);
    sqlite.profile.config.database = "/srv/demo/shop.sqlite".into();
    sqlite.profile.config.user = None;
    sqlite.profile.password = None;

    let mut mssql = source("shop-mssql", Engine::SqlServer, "mssql.example.test", 1433);
    mssql.profile.config.ssl_mode = SslMode::VerifyCa { root_cert: None };
    mssql.ai_access = AiAccess::ReadOnly;

    let mut mongo = source("shop-mongo", Engine::MongoDb, "mongo.example.test", 27017);
    mongo.profile.config.ssl_mode = SslMode::VerifyFull { root_cert: None };
    mongo.profile.config.properties = vec![("authSource".into(), "admin".into())];

    // A name the file name has to escape.
    let mut redis = source("Shop Redis", Engine::Redis, "redis.example.test", 6379);
    redis.profile.config.database = "3".into();
    redis.profile.config.user = None;
    redis.profile.password = None;

    let mut ddl = source("shop-ddl", Engine::Postgres, "", 1);
    ddl.profile.config.database = String::new();
    ddl.profile.config.user = None;
    ddl.profile.password = None;
    ddl.profile.ddl = Some(DdlSource {
        files: vec!["/srv/demo/tables.sql".into(), "/srv/demo/views.sql".into()],
        mappings: vec![DdlMapping {
            data_source: "shop-postgres".into(),
            schema: "sales".into(),
        }],
    });

    let production = SourceLabel {
        no_history: true,
        ..label(SourceColor::Red, Environment::Production)
    };
    let colour_only = SourceLabel {
        color: Some(SourceColor::Gray),
        ..SourceLabel::default()
    };
    vec![
        (postgres, production),
        (mysql, label(SourceColor::Yellow, Environment::Development)),
        (mariadb, label(SourceColor::Green, Environment::Staging)),
        (sqlite, label(SourceColor::Cyan, Environment::Development)),
        (mssql, label(SourceColor::Blue, Environment::Staging)),
        (mongo, label(SourceColor::Purple, Environment::Production)),
        (redis, colour_only),
        (ddl, SourceLabel::default()),
        (legacy, SourceLabel::default()),
    ]
}
