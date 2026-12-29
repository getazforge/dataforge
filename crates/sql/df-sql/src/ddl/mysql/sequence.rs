//! Sequences, which MariaDB has and MySQL does not.

use super::{literal, quote};
use crate::ddl::Sequence;
use crate::quote::qualified_with;

/// Writes every option: MariaDB's defaults depend on the sequence's direction and type. A
/// `cache` of 0 keeps none.
pub fn create_sequence(
    schema: &str,
    name: &str,
    options: &Sequence<'_>,
    comment: Option<&str>,
) -> String {
    let name = qualified_with(quote, schema, name);
    // Only MariaDB 11.5 and later take the type, and an older one has no other.
    let data_type = match options.data_type {
        "bigint" => String::new(),
        other => format!(" as {other}"),
    };
    let cache = match options.cache {
        0 => "nocache".to_owned(),
        values => format!("cache {values}"),
    };
    let cycle = if options.cycle { "cycle" } else { "nocycle" };
    let comment = comment.map_or_else(String::new, |comment| {
        format!(" comment = {}", literal(comment))
    });
    format!(
        "create sequence {name}{data_type} start with {} minvalue {} maxvalue {} \
         increment by {} {cache} {cycle}{comment}",
        options.start, options.min_value, options.max_value, options.increment
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_every_option() {
        let plain = Sequence {
            data_type: "bigint",
            start: 1,
            increment: 1,
            min_value: 1,
            max_value: i64::MAX - 1,
            cache: 1000,
            cycle: false,
        };
        let odd = Sequence {
            data_type: "int unsigned",
            start: -5,
            increment: -2,
            min_value: -9,
            max_value: -1,
            cache: 0,
            cycle: true,
        };
        let cases = [
            (
                create_sequence("shop", "s", &plain, None),
                "create sequence `shop`.`s` start with 1 minvalue 1 \
                 maxvalue 9223372036854775806 increment by 1 cache 1000 nocycle",
            ),
            (
                create_sequence("my shop", "a`b", &odd, Some("it's")),
                "create sequence `my shop`.`a``b` as int unsigned start with -5 minvalue -9 \
                 maxvalue -1 increment by -2 nocache cycle comment = 'it''s'",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}
