//! How an engine writes names and values in the statements DataForge builds for it.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::{mongo, quote};

use super::bytes;

/// SQL Server's row locator, a pseudo-column: in brackets it would name a column.
pub(super) const PHYSLOC: &str = "%%physloc%%";

pub(crate) type Quote = fn(&str) -> Cow<'_, str>;

/// The rule for `engine`'s identifiers: MySQL reads a name in double quotes as a string.
pub(crate) fn quote_for(engine: Engine) -> Quote {
    match engine {
        Engine::MySql | Engine::MariaDb => mysql,
        Engine::SqlServer => mssql,
        Engine::Sqlite => quote::sqlite_ident,
        _ => quote::ident,
    }
}

/// The name statements give `schema.table`; on MongoDB, the collection's expression.
pub(crate) fn qualified(engine: Engine, schema: &str, table: &str) -> String {
    if engine == Engine::MongoDb {
        return mongo::collection(schema, table);
    }
    let quote = quote_for(engine);
    format!("{}.{}", quote(schema), quote(table))
}

fn mysql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mysql_ident(name))
}

fn mssql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mssql_ident(name))
}

/// `text` as a string literal, which the server converts to its column's type.
pub(crate) fn literal(engine: Engine, text: &str) -> String {
    match engine {
        Engine::MySql | Engine::MariaDb => df_sql::ddl::mysql::literal(text),
        Engine::SqlServer => quote::mssql_literal(text),
        _ => quote::literal(text),
    }
}

/// The literal to compare a column of type `type_name` with: [`literal`], or a bare number
/// where the column holds exact ones, or the bytes a cell shows as `0x…`. MySQL compares a
/// number with a text as floating point.
pub(crate) fn typed_literal(engine: Engine, text: &str, type_name: &str) -> String {
    let is_bytes = || {
        let shown = bytes::from_shown(text).filter(|_| bytes::is_bytes(engine, type_name));
        // MySQL has no `0x` without digits.
        shown.is_some_and(|bytes| !bytes.is_empty())
    };
    match quote::is_exact_number(text, type_name) || is_bytes() {
        true => text.to_owned(),
        false => literal(engine, text),
    }
}

#[cfg(test)]
mod tests {
    use df_sql::lexer::{TokenKind, tokenize_as};

    use super::*;
    use crate::schema::dialect;
    use crate::{DbObject, ObjectAction};

    const SQL: [Engine; 5] = [
        Engine::Postgres,
        Engine::Sqlite,
        Engine::MySql,
        Engine::MariaDb,
        Engine::SqlServer,
    ];
    /// Ends a name or a string in every dialect, unless it is escaped.
    const HOSTILE: &str = "a\\'\"`]; drop table t; --";

    fn kinds(engine: Engine, sql: &str) -> Vec<TokenKind> {
        let dialect = dialect::of(engine).expect("an engine with SQL");
        let tokens = tokenize_as(dialect, sql).into_iter();
        tokens.map(|token| token.kind).collect()
    }

    #[test]
    fn a_hostile_name_or_value_stays_one_token() {
        use TokenKind::{QuotedIdent, String, Symbol, Word};
        for engine in SQL {
            let name = qualified(engine, HOSTILE, HOSTILE);
            assert_eq!(
                kinds(engine, &name),
                [QuotedIdent, Symbol, QuotedIdent],
                "{name}"
            );
            let value = literal(engine, HOSTILE);
            let expected: &[_] = match engine {
                Engine::SqlServer => &[Word, String],
                _ => &[String],
            };
            assert_eq!(kinds(engine, &value), expected, "{value}");
        }
    }

    #[test]
    fn a_hostile_name_adds_no_statement_to_a_change() {
        let table = || DbObject::Table {
            schema: HOSTILE.to_owned(),
            name: HOSTILE.to_owned(),
        };
        for engine in SQL {
            let actions = [
                ObjectAction::Drop {
                    object: table(),
                    if_exists: false,
                    cascade: false,
                },
                ObjectAction::Rename {
                    object: table(),
                    new_name: HOSTILE.to_owned(),
                },
                ObjectAction::Truncate {
                    schema: HOSTILE.to_owned(),
                    table: HOSTILE.to_owned(),
                    restart_identity: true,
                },
            ];
            // What an engine cannot do is refused before anything is written.
            let written = actions
                .iter()
                .filter_map(|action| action.preview(engine).ok());
            let mut count = 0;
            for confirmation in written {
                let sql = confirmation.statement();
                let kinds = kinds(engine, sql);
                assert!(!kinds.contains(&TokenKind::Semicolon), "{sql}");
                assert!(!kinds.contains(&TokenKind::Comment), "{sql}");
                count += 1;
            }
            assert!(count >= 2, "{engine}");
        }
    }
}
