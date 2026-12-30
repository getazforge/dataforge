//! Creating a table from its design, the table and then its indexes, or one index.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::{self, Index, TableDesign};

use super::ScriptConfirmation;
use super::dialect;
use crate::CoreError;

impl ScriptConfirmation {
    pub fn create_table(engine: Engine, design: &TableDesign) -> Result<Self, CoreError> {
        let dialect = dialect::of(engine)?;
        Ok(Self::written_in(
            dialect,
            table_statements(dialect, design, None),
        ))
    }

    pub fn create_index(
        engine: Engine,
        schema: &str,
        table: &str,
        index: &Index,
    ) -> Result<Self, CoreError> {
        let dialect = dialect::of(engine)?;
        let statement = index_statement(dialect, schema, table, index);
        Ok(Self::written_in(dialect, [statement]))
    }
}

/// The table and then its indexes. `comment` is the table's where `create table` takes
/// it, which is MySQL; the other engines comment with statements of their own.
pub(super) fn table_statements(
    dialect: Dialect,
    design: &TableDesign,
    comment: Option<&str>,
) -> Vec<String> {
    let table = match dialect {
        Dialect::Sqlite => ddl::sqlite::create_table(design),
        Dialect::Postgres => ddl::create_table(design),
        Dialect::MySql => ddl::mysql::create_table_with_indexes(design, &[], comment),
        Dialect::SqlServer => ddl::mssql::create_table(design),
    };
    let indexes = design
        .indexes
        .iter()
        .map(|index| index_statement(dialect, &design.schema, &design.table, index));
    std::iter::once(table).chain(indexes).collect()
}

/// An index is created the same way in a new table and in one that exists.
pub(super) fn index_statement(
    dialect: Dialect,
    schema: &str,
    table: &str,
    index: &Index,
) -> String {
    let write = match dialect {
        Dialect::Sqlite => ddl::sqlite::create_design_index,
        Dialect::Postgres => ddl::create_design_index,
        Dialect::MySql => ddl::mysql::create_design_index,
        Dialect::SqlServer => ddl::mssql::create_design_index,
    };
    write(schema, table, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_engine_writes_a_unique_index_in_its_own_quotes() {
        let index = Index {
            name: "by name".to_owned(),
            columns: vec!["b".to_owned(), "a".to_owned()],
            unique: true,
        };
        let script = |engine| {
            let written = ScriptConfirmation::create_index(engine, "s", "t", &index);
            written.map(|written| written.script().to_owned()).ok()
        };
        let expected = [
            (
                Engine::Postgres,
                "create unique index \"by name\" on s.t (b, a);",
            ),
            (
                Engine::Sqlite,
                "create unique index \"s\".\"by name\" on \"t\" (\"b\", \"a\");",
            ),
            (
                Engine::MySql,
                "create unique index `by name` on `s`.`t` (`b`, `a`);",
            ),
            (
                Engine::SqlServer,
                "create unique index [by name] on [s].[t] ([b], [a]);",
            ),
        ];
        for (engine, expected) in expected {
            assert_eq!(script(engine).as_deref(), Some(expected), "{engine}");
        }
        assert_eq!(script(Engine::MongoDb), None);
    }
}
