//! The engine catalogue: what the add-connection picker offers.

use super::{BundledDriver, bundled_drivers};

impl BundledDriver {
    /// The engine's name as people write it.
    pub fn display_name(&self) -> String {
        self.engine.to_string()
    }
}

/// The bundled drivers whose engine name contains `query`, ignoring case, always in the
/// same order. An empty query matches every one.
pub fn search_engines(query: &str) -> Vec<BundledDriver> {
    let query = query.to_lowercase();
    bundled_drivers()
        .filter(|driver| driver.display_name().to_lowercase().contains(&query))
        .collect()
}

#[cfg(test)]
mod tests {
    use df_driver_api::Engine;

    use super::*;

    fn engines(query: &str) -> Vec<Engine> {
        search_engines(query)
            .iter()
            .map(|driver| driver.engine)
            .collect()
    }

    #[test]
    fn an_empty_query_lists_the_bundled_engines_only() {
        assert_eq!(
            engines(""),
            [
                Engine::Postgres,
                Engine::MySql,
                Engine::MariaDb,
                Engine::Sqlite,
                Engine::SqlServer,
                Engine::MongoDb,
                Engine::Redis
            ]
        );
        assert_eq!(search_engines(""), bundled_drivers().collect::<Vec<_>>());
    }

    #[test]
    fn an_entry_names_its_engine_and_driver() {
        let postgres = search_engines("postgres")[0];
        assert_eq!(postgres.display_name(), "PostgreSQL");
        assert_eq!(postgres.name, "df-driver-postgres");
        assert!(!postgres.version.is_empty());
    }

    #[test]
    fn search_matches_part_of_the_name_in_any_case() {
        assert_eq!(engines("LITE"), [Engine::Sqlite]);
        assert_eq!(
            engines("sql"),
            [
                Engine::Postgres,
                Engine::MySql,
                Engine::Sqlite,
                Engine::SqlServer
            ]
        );
        assert_eq!(engines("postgresql"), [Engine::Postgres]);
        assert_eq!(engines("maria"), [Engine::MariaDb]);
    }

    #[test]
    fn a_query_no_engine_matches_finds_nothing() {
        assert!(engines("oracle").is_empty());
    }
}
