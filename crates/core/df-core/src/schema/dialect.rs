//! Which engines DataForge can change the structure of.

use df_driver_api::Engine;

use crate::CoreError;

/// The syntax a change is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dialect {
    Postgres,
    Sqlite,
}

impl Dialect {
    /// An engine without its own DDL is refused: PostgreSQL's is never sent to it.
    pub(super) fn of(engine: Engine) -> Result<Self, CoreError> {
        match engine {
            Engine::Postgres => Ok(Self::Postgres),
            Engine::Sqlite => Ok(Self::Sqlite),
            Engine::MySql
            | Engine::MariaDb
            | Engine::SqlServer
            | Engine::MongoDb
            | Engine::Redis => Err(CoreError::UnsupportedDdl(engine)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ScriptConfirmation, TableAction, TableDesign};

    #[test]
    fn refuses_every_change_on_an_engine_without_ddl_and_names_it() {
        let cases = [
            (Engine::MySql, "MySQL"),
            (Engine::MariaDb, "MariaDB"),
            (Engine::SqlServer, "SQL Server"),
            (Engine::MongoDb, "MongoDB"),
            (Engine::Redis, "Redis"),
        ];
        let rename = TableAction::Rename {
            schema: "s".to_owned(),
            table: "t".to_owned(),
            new_name: "u".to_owned(),
        };
        for (engine, name) in cases {
            let refusals = [
                ScriptConfirmation::create_table(engine, &TableDesign::default()).err(),
                ScriptConfirmation::modify_table(engine, "s", "t", &[]).err(),
                rename.preview(engine).err(),
            ];
            let message = format!("DataForge cannot change the structure of {name} databases yet");
            for refusal in refusals {
                assert_eq!(refusal.expect("refused").to_string(), message);
            }
        }
    }
}
