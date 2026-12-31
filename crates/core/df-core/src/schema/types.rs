//! What each engine has of its own to choose from: the column types, offered while one is
//! typed, though a column takes any other text too, and what a foreign key can do.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::ReferentialAction;

use super::dialect;

const POSTGRES: &[&str] = &[
    "bigint",
    "bigserial",
    "bit",
    "boolean",
    "bytea",
    "char(1)",
    "cidr",
    "date",
    "double precision",
    "inet",
    "int",
    "integer",
    "interval",
    "json",
    "jsonb",
    "macaddr",
    "money",
    "numeric",
    "real",
    "serial",
    "smallint",
    "text",
    "time",
    "timestamp",
    "timestamptz",
    "tsvector",
    "uuid",
    "varchar(255)",
    "xml",
];

/// Also MariaDB's, which has [`MARIADB`] besides.
const MYSQL: &[&str] = &[
    "bigint",
    "binary(16)",
    "bit",
    "blob",
    "boolean",
    "char(1)",
    "date",
    "datetime",
    "decimal(10,2)",
    "double",
    "float",
    "int",
    "json",
    "longblob",
    "longtext",
    "mediumint",
    "mediumtext",
    "smallint",
    "text",
    "time",
    "timestamp",
    "tinyint",
    "tinytext",
    "varbinary(255)",
    "varchar(255)",
    "year",
];

const MARIADB: &[&str] = &["inet4", "inet6", "uuid"];

/// SQLite stores what it is given whatever the type says; these name its affinities.
const SQLITE: &[&str] = &["blob", "integer", "numeric", "real", "text"];

const SQL_SERVER: &[&str] = &[
    "bigint",
    "binary(16)",
    "bit",
    "char(1)",
    "date",
    "datetime2",
    "datetimeoffset",
    "decimal(10,2)",
    "float",
    "int",
    "money",
    "nchar(1)",
    "nvarchar(255)",
    "nvarchar(max)",
    "real",
    "smallint",
    "time",
    "tinyint",
    "uniqueidentifier",
    "varbinary(max)",
    "varchar(255)",
    "xml",
];

/// None for an engine whose structure DataForge does not change.
pub fn column_types(engine: Engine) -> Vec<&'static str> {
    let types = match dialect::of(engine) {
        Ok(Dialect::Postgres) => POSTGRES,
        Ok(Dialect::MySql) => MYSQL,
        Ok(Dialect::Sqlite) => SQLITE,
        Ok(Dialect::SqlServer) => SQL_SERVER,
        Err(_) => &[],
    };
    let more = match engine {
        Engine::MariaDb => MARIADB,
        _ => &[],
    };
    types.iter().chain(more).copied().collect()
}

/// What a foreign key can do on delete and on update. The first is what it does when it
/// says nothing.
pub fn referential_actions(engine: Engine) -> &'static [ReferentialAction] {
    use ReferentialAction::*;
    match engine {
        Engine::Postgres | Engine::Sqlite => &[NoAction, Restrict, Cascade, SetNull, SetDefault],
        // Both take `set default` and then do not do it.
        Engine::MySql => &[NoAction, Restrict, Cascade, SetNull],
        Engine::MariaDb => &[Restrict, NoAction, Cascade, SetNull],
        Engine::SqlServer => &[NoAction, Cascade, SetNull, SetDefault],
        _ => &[],
    }
}
