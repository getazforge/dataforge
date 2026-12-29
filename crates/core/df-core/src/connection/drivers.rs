//! The drivers built into DataForge: one per engine a session can be opened for.

use df_driver_api::{Engine, Property};

/// A driver the build bundles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundledDriver {
    pub engine: Engine,
    pub name: &'static str,
    pub version: &'static str,
}

/// `open_session` matches on this, not on [`Engine`], so it opens only what [`ALL`]
/// lists: a variant without an arm there does not compile, and one missing from [`ALL`]
/// is never constructed, which the lints reject.
///
/// [`ALL`]: Driver::ALL
#[derive(Clone, Copy, Debug)]
pub(super) enum Driver {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    SqlServer,
    MongoDb,
    Redis,
}

impl Driver {
    const ALL: [Self; 7] = [
        Self::Postgres,
        Self::MySql,
        Self::MariaDb,
        Self::Sqlite,
        Self::SqlServer,
        Self::MongoDb,
        Self::Redis,
    ];

    pub(super) fn for_engine(engine: Engine) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|driver| driver.describe().engine == engine)
    }

    fn describe(self) -> BundledDriver {
        let (engine, name, version) = match self {
            Self::Postgres => (
                Engine::Postgres,
                df_driver_postgres::NAME,
                df_driver_postgres::VERSION,
            ),
            Self::MySql => (
                Engine::MySql,
                df_driver_mysql::NAME,
                df_driver_mysql::VERSION,
            ),
            // The same driver: the two servers share their protocol.
            Self::MariaDb => (
                Engine::MariaDb,
                df_driver_mysql::NAME,
                df_driver_mysql::VERSION,
            ),
            Self::Sqlite => (
                Engine::Sqlite,
                df_driver_sqlite::NAME,
                df_driver_sqlite::VERSION,
            ),
            Self::SqlServer => (
                Engine::SqlServer,
                df_driver_mssql::NAME,
                df_driver_mssql::VERSION,
            ),
            Self::MongoDb => (
                Engine::MongoDb,
                df_driver_mongodb::NAME,
                df_driver_mongodb::VERSION,
            ),
            Self::Redis => (
                Engine::Redis,
                df_driver_redis::NAME,
                df_driver_redis::VERSION,
            ),
        };
        BundledDriver {
            engine,
            name,
            version,
        }
    }
}

/// Every driver in this build; none is downloaded.
pub fn bundled_drivers() -> impl Iterator<Item = BundledDriver> {
    Driver::ALL.into_iter().map(Driver::describe)
}

/// The properties the driver of `engine` takes.
pub fn driver_properties(engine: Engine) -> &'static [Property] {
    match Driver::for_engine(engine) {
        Some(Driver::Postgres) => df_driver_postgres::PROPERTIES,
        Some(Driver::MySql | Driver::MariaDb) => df_driver_mysql::PROPERTIES,
        Some(Driver::Sqlite) => df_driver_sqlite::PROPERTIES,
        Some(Driver::SqlServer) => df_driver_mssql::PROPERTIES,
        Some(Driver::MongoDb) => df_driver_mongodb::PROPERTIES,
        Some(Driver::Redis) => df_driver_redis::PROPERTIES,
        None => &[],
    }
}
