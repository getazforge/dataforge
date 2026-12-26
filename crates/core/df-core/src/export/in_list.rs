//! Writes one column's values as an SQL IN-list.

use std::collections::HashSet;

use df_driver_api::Engine;

use crate::grid::Value;
use crate::grid::quoting::literal;

/// `values` as `('a', 'b')`, literals as `engine` writes them. NULL never matches in a
/// list, so it is left out, and a repeated value is written once, where it first
/// appeared. `None` when no value is left, as `()` is not valid SQL.
pub fn to_in_list(engine: Engine, values: &[Value]) -> Option<String> {
    let mut seen = HashSet::new();
    let literals: Vec<_> = values
        .iter()
        .flatten()
        .filter(|text| seen.insert(text.as_str()))
        .map(|text| literal(engine, text))
        .collect();
    (!literals.is_empty()).then(|| format!("({})", literals.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NULLs, repeats, quotes, a backslash, a line break and non-ASCII text.
    fn list(engine: Engine) -> Option<String> {
        let values = [
            Some("b"),
            None,
            Some("it's \"so\""),
            Some(r"C:\tmp"),
            Some("b"),
            Some("one\ntwo"),
            Some(""),
            None,
            Some("ñandú 😀"),
        ]
        .map(|value| value.map(str::to_owned));
        to_in_list(engine, &values)
    }

    #[test]
    fn postgres_doubles_quotes_and_keeps_backslashes() {
        assert_eq!(
            list(Engine::Postgres).as_deref(),
            Some("('b', 'it''s \"so\"', 'C:\\tmp', 'one\ntwo', '', 'ñandú 😀')")
        );
    }

    #[test]
    fn mysql_escapes_backslashes() {
        assert_eq!(
            list(Engine::MySql).as_deref(),
            Some("('b', 'it''s \"so\"', 'C:\\\\tmp', 'one\ntwo', '', 'ñandú 😀')")
        );
    }

    #[test]
    fn sql_server_writes_unicode_literals() {
        assert_eq!(
            list(Engine::SqlServer).as_deref(),
            Some("(N'b', N'it''s \"so\"', N'C:\\tmp', N'one\ntwo', N'', N'ñandú 😀')")
        );
    }

    #[test]
    fn writes_nothing_without_a_value() {
        assert_eq!(to_in_list(Engine::Postgres, &[]), None);
        assert_eq!(to_in_list(Engine::Postgres, &[None, None]), None);
    }
}
