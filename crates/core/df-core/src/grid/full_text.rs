//! Full-text search: the rows of a table that have a text in any column, whatever its
//! type. The server does the comparing.

use df_driver_api::{ColumnInfo, Engine, ExecOutcome, Row, Session};

use super::quoting::{literal, qualified, quote_for};
use super::sql::TableQuery;
use crate::CoreError;

/// The rows read of each table.
pub const ROWS_PER_TABLE: usize = 10;

/// What to look for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextQuery {
    pub text: String,
    pub match_case: bool,
}

/// What a table has of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFound {
    /// The WHERE that selects the rows.
    pub filter: String,
    pub hits: Vec<TextHit>,
    /// More rows than were read have it.
    pub has_more: bool,
}

/// A row that has the text: the first column where it is seen, or else the first one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextHit {
    pub column: String,
    pub value: String,
}

/// Whether the rows of `engine` can be searched.
pub fn can_search(engine: Engine) -> bool {
    !matches!(engine, Engine::MongoDb | Engine::Redis)
}

impl TextQuery {
    /// Reads the first rows of `schema.table` that have the text; `None` when none does.
    pub async fn search(
        &self,
        engine: Engine,
        session: &mut dyn Session,
        schema: &str,
        table: &str,
    ) -> Result<Option<TextFound>, CoreError> {
        let details = session.describe_table(schema, table).await?;
        let Some(filter) = self.filter(engine, &details.columns) else {
            return Ok(None);
        };
        let query = TableQuery {
            table: &qualified(engine, schema, table),
            engine,
            filter: &filter,
            order: "",
            key: &[],
            locator: None,
        };
        let sql = query.page(0, ROWS_PER_TABLE + 1);
        let ExecOutcome::Rows(set) = session.execute(&sql, ROWS_PER_TABLE + 1).await? else {
            return Ok(None);
        };
        if set.rows.is_empty() {
            return Ok(None);
        }
        let names: Vec<_> = set.columns.iter().map(|column| &column.name).collect();
        let rows = set.rows.iter().take(ROWS_PER_TABLE);
        Ok(Some(TextFound {
            hits: rows.filter_map(|row| self.hit(&names, row)).collect(),
            has_more: set.rows.len() > ROWS_PER_TABLE,
            filter,
        }))
    }

    /// The WHERE of the rows that have the text; `None` for a table with only bytes. The
    /// text is looked for as it is, with no wildcards.
    fn filter(&self, engine: Engine, columns: &[ColumnInfo]) -> Option<String> {
        let quote = quote_for(engine);
        let text = literal(engine, &self.text);
        let conditions: Vec<_> = columns
            .iter()
            .filter(|column| !holds_bytes(engine, &column.type_name))
            .map(|column| self.condition(engine, &quote(&column.name), &text))
            .collect();
        (!conditions.is_empty()).then(|| conditions.join(" or "))
    }

    fn condition(&self, engine: Engine, column: &str, text: &str) -> String {
        let lower = |value: String| match self.match_case {
            true => value,
            false => format!("lower({value})"),
        };
        match engine {
            Engine::MySql | Engine::MariaDb => {
                let value = lower(format!("cast({column} as char)"));
                let text = lower(text.to_owned());
                // Bytes are compared as they are, where a collation may ignore case.
                format!("locate(cast({text} as binary), cast({value} as binary)) > 0")
            }
            Engine::SqlServer => {
                let collation = match self.match_case {
                    true => "Latin1_General_100_CS_AS",
                    false => "Latin1_General_100_CI_AS",
                };
                format!(
                    "charindex({text}, cast({column} as nvarchar(max)) collate {collation}) > 0"
                )
            }
            Engine::Postgres => {
                let value = lower(format!("{column}::text"));
                format!("strpos({value}, {}) > 0", lower(text.to_owned()))
            }
            Engine::Sqlite | Engine::MongoDb | Engine::Redis => {
                let value = lower(format!("cast({column} as text)"));
                format!("instr({value}, {}) > 0", lower(text.to_owned()))
            }
        }
    }

    fn hit(&self, names: &[&String], row: &Row) -> Option<TextHit> {
        let folded = |text: &str| match self.match_case {
            true => text.to_owned(),
            false => text.to_lowercase(),
        };
        let text = folded(&self.text);
        let cells = || {
            let cells = names.iter().zip(row);
            cells.filter_map(|(name, cell)| Some((name, cell.as_ref()?)))
        };
        let has_text = |(_, value): &(_, &String)| folded(value).contains(&text);
        // The driver may write a value, such as an array, in another way than the server.
        let (column, value) = cells().find(has_text).or_else(|| cells().next())?;
        Some(TextHit {
            column: (*column).clone(),
            value: value.clone(),
        })
    }
}

/// Whether values of the type are not text, nor can be written as one that is worth
/// searching.
fn holds_bytes(engine: Engine, type_name: &str) -> bool {
    let name = type_name.to_ascii_lowercase();
    let name = name.split('(').next().unwrap_or_default().trim();
    // Elsewhere it is a date.
    let row_version = engine == Engine::SqlServer && matches!(name, "timestamp" | "rowversion");
    row_version
        || name.ends_with("blob")
        || name.ends_with("binary")
        || matches!(name, "bytea" | "image" | "geometry" | "geography")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, type_name: &str) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: type_name.into(),
            nullable: true,
            enum_labels: Vec::new(),
        }
    }

    fn query(text: &str, match_case: bool) -> TextQuery {
        TextQuery {
            text: text.into(),
            match_case,
        }
    }

    #[test]
    fn each_engine_compares_every_column_as_text() {
        let columns = [column("id", "integer"), column("Full Name", "text")];
        let id = &columns[..1];
        for (engine, columns, match_case, expected) in [
            (
                Engine::Postgres,
                &columns[..],
                false,
                "strpos(lower(id::text), lower('O''B')) > 0 \
                 or strpos(lower(\"Full Name\"::text), lower('O''B')) > 0",
            ),
            (Engine::Postgres, id, true, "strpos(id::text, 'O''B') > 0"),
            (
                Engine::MySql,
                id,
                true,
                "locate(cast('O''B' as binary), cast(cast(`id` as char) as binary)) > 0",
            ),
            (
                Engine::SqlServer,
                id,
                false,
                "charindex(N'O''B', cast([id] as nvarchar(max)) \
                 collate Latin1_General_100_CI_AS) > 0",
            ),
            (
                Engine::Sqlite,
                id,
                false,
                "instr(lower(cast(id as text)), lower('O''B')) > 0",
            ),
        ] {
            let filter = query("O'B", match_case).filter(engine, columns);
            assert_eq!(filter.as_deref(), Some(expected), "{engine}");
        }
    }

    #[test]
    fn bytes_are_not_searched() {
        for (engine, type_name, searched) in [
            (Engine::Postgres, "bytea", false),
            (Engine::MySql, "mediumblob", false),
            (Engine::SqlServer, "varbinary(16)", false),
            (Engine::SqlServer, "timestamp", false),
            (Engine::MySql, "timestamp", true),
            (Engine::Postgres, "timestamp(3) without time zone", true),
        ] {
            let filter = query("x", false).filter(engine, &[column("c", type_name)]);
            assert_eq!(filter.is_some(), searched, "{engine} {type_name}");
        }
    }

    #[test]
    fn a_hit_is_the_first_column_with_the_text() {
        let names = ["id".to_owned(), "name".to_owned(), "note".to_owned()];
        let names: Vec<_> = names.iter().collect();
        let row: Row = vec![Some("7".into()), None, Some("Garden".into())];
        let hit = |text, match_case| {
            let hit = query(text, match_case).hit(&names, &row).unwrap();
            (hit.column, hit.value)
        };
        assert_eq!(hit("gard", false), ("note".into(), "Garden".into()));
        // The server found it in a value that is shown in another way.
        assert_eq!(hit("gard", true), ("id".into(), "7".into()));
    }
}
