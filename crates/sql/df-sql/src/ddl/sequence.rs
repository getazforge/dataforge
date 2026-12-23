//! Sequence statements.

use super::object::comment_statement;
use crate::quote::{ident, qualified};

/// The options of a sequence. `data_type` is `smallint`, `integer` or `bigint`.
#[derive(Clone, Copy, Debug)]
pub struct Sequence<'a> {
    pub data_type: &'a str,
    pub start: i64,
    pub increment: i64,
    pub min_value: i64,
    pub max_value: i64,
    pub cache: i64,
    pub cycle: bool,
}

/// Writes only the options that differ from what the server would choose.
pub fn create_sequence(schema: &str, name: &str, options: &Sequence<'_>) -> String {
    let Sequence {
        data_type,
        start,
        increment,
        min_value,
        max_value,
        cache,
        cycle,
    } = *options;
    let (type_min, type_max) = match data_type {
        "smallint" => (i64::from(i16::MIN), i64::from(i16::MAX)),
        "integer" => (i64::from(i32::MIN), i64::from(i32::MAX)),
        _ => (i64::MIN, i64::MAX),
    };
    // A descending sequence runs from -1 down to the type's minimum.
    let ascending = increment > 0;
    let default_min = if ascending { 1 } else { type_min };
    let default_max = if ascending { type_max } else { -1 };
    let default_start = if ascending { min_value } else { max_value };

    let mut statement = format!("create sequence {}", qualified(schema, name));
    if data_type != "bigint" {
        statement.push_str(&format!(" as {data_type}"));
    }
    let clauses = [
        ("increment by", increment, 1),
        ("minvalue", min_value, default_min),
        ("maxvalue", max_value, default_max),
        ("start with", start, default_start),
        ("cache", cache, 1),
    ];
    for (keyword, value, default) in clauses {
        if value != default {
            statement.push_str(&format!(" {keyword} {value}"));
        }
    }
    if cycle {
        statement.push_str(" cycle");
    }
    statement
}

/// The table is in the sequence's schema, as the server requires.
pub fn alter_sequence_owned_by(schema: &str, name: &str, table: &str, column: &str) -> String {
    format!(
        "alter sequence {} owned by {}.{}",
        qualified(schema, name),
        qualified(schema, table),
        ident(column)
    )
}

/// An empty comment removes it.
pub fn comment_on_sequence(schema: &str, name: &str, comment: &str) -> String {
    comment_statement("sequence", &qualified(schema, name), comment)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The server's defaults for an ascending `bigint` sequence.
    const PLAIN: Sequence<'static> = Sequence {
        data_type: "bigint",
        start: 1,
        increment: 1,
        min_value: 1,
        max_value: i64::MAX,
        cache: 1,
        cycle: false,
    };

    #[test]
    fn leaves_out_the_defaults_of_each_data_type() {
        let cases = [
            (
                "smallint",
                i64::from(i16::MIN),
                i64::from(i16::MAX),
                " as smallint",
            ),
            (
                "integer",
                i64::from(i32::MIN),
                i64::from(i32::MAX),
                " as integer",
            ),
            ("bigint", i64::MIN, i64::MAX, ""),
        ];
        for (data_type, min, max, as_type) in cases {
            let ascending = Sequence {
                data_type,
                max_value: max,
                ..PLAIN
            };
            assert_eq!(
                create_sequence("s", "n", &ascending),
                format!("create sequence s.n{as_type}")
            );
            let descending = Sequence {
                data_type,
                start: -1,
                increment: -1,
                min_value: min,
                max_value: -1,
                ..PLAIN
            };
            assert_eq!(
                create_sequence("s", "n", &descending),
                format!("create sequence s.n{as_type} increment by -1")
            );
        }
    }

    #[test]
    fn writes_the_options_that_differ() {
        let cases = [
            (
                Sequence {
                    start: 100_000,
                    ..PLAIN
                },
                " start with 100000",
            ),
            (
                Sequence {
                    data_type: "integer",
                    start: 20,
                    increment: 5,
                    min_value: 10,
                    max_value: 90,
                    cache: 8,
                    cycle: true,
                },
                " as integer increment by 5 minvalue 10 maxvalue 90 start with 20 cache 8 cycle",
            ),
            // A start at the minimum is the default.
            (
                Sequence {
                    start: -5,
                    min_value: -5,
                    ..PLAIN
                },
                " minvalue -5",
            ),
            (
                Sequence {
                    start: -10,
                    increment: -2,
                    min_value: -100,
                    max_value: 0,
                    ..PLAIN
                },
                " increment by -2 minvalue -100 maxvalue 0 start with -10",
            ),
            // The largest value of a smaller type is not the default of a bigger one.
            (
                Sequence {
                    max_value: i64::from(i32::MAX),
                    ..PLAIN
                },
                " maxvalue 2147483647",
            ),
        ];
        for (options, clauses) in cases {
            assert_eq!(
                create_sequence("s", "n", &options),
                format!("create sequence s.n{clauses}")
            );
        }
    }

    #[test]
    fn quotes_odd_names() {
        assert_eq!(
            create_sequence("My Data", "No. \"1\"", &PLAIN),
            "create sequence \"My Data\".\"No. \"\"1\"\"\""
        );
        assert_eq!(
            alter_sequence_owned_by("My Data", "Seq", "order", "User"),
            "alter sequence \"My Data\".\"Seq\" owned by \"My Data\".\"order\".\"User\""
        );
        assert_eq!(
            comment_on_sequence("s", "Seq", "the user's"),
            "comment on sequence s.\"Seq\" is 'the user''s'"
        );
        assert_eq!(
            comment_on_sequence("s", "n", ""),
            "comment on sequence s.n is null"
        );
    }
}
