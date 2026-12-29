//! A type as written, spelled the way PostgreSQL's `format_type` prints it, so that
//! a column of a file compares equal to the same column of a server.

use df_sql::Code;
use df_sql::lexer::TokenKind;
use df_sql::quote::{ident, qualified};

/// Built-in types that are printed by the name they are written with.
const AS_WRITTEN: [&str; 36] = [
    "bigint",
    "boolean",
    "box",
    "bytea",
    "cidr",
    "circle",
    "date",
    "inet",
    "integer",
    "interval",
    "json",
    "jsonb",
    "line",
    "lseg",
    "macaddr",
    "macaddr8",
    "money",
    "name",
    "oid",
    "path",
    "point",
    "polygon",
    "real",
    "regclass",
    "smallint",
    "text",
    "tsquery",
    "tsvector",
    "uuid",
    "xml",
    "int4range",
    "int8range",
    "numrange",
    "daterange",
    "tsrange",
    "tstzrange",
];

/// The integer type behind a serial one.
pub(super) fn serial(written: &str) -> Option<&'static str> {
    match written {
        "serial" | "serial4" => Some("integer"),
        "bigserial" | "serial8" => Some("bigint"),
        "smallserial" | "serial2" => Some("smallint"),
        _ => None,
    }
}

/// The type written in the tokens `from..to`; a name that is not built in is one of
/// `default_schema`.
pub(super) fn canonical(code: &Code<'_>, from: usize, to: usize, default_schema: &str) -> String {
    let mut words = Vec::new();
    let mut arguments = String::new();
    let mut schema = None;
    let mut quoted = false;
    let mut arrays = 0;
    let mut i = from;
    while i < to {
        match code.kind(i) {
            Some(TokenKind::OpenParen) => {
                let end = code.closing(i).min(to - 1);
                arguments = (i + 1..end).map(|i| code.text(i)).collect();
                i = end;
            }
            Some(TokenKind::Word | TokenKind::QuotedIdent) if code.is_symbol(i + 1, ".") => {
                schema = code.name(i);
                i += 1;
            }
            Some(TokenKind::Word | TokenKind::QuotedIdent) => {
                quoted |= code.kind(i) == Some(TokenKind::QuotedIdent);
                words.extend(code.name(i));
            }
            Some(TokenKind::Symbol) if code.is_symbol(i, "[") => arrays += 1,
            _ => {}
        }
        i += 1;
    }
    let written = words.join(" ");
    let name = match schema {
        Some(schema) if schema != "pg_catalog" => qualified(&schema, &written),
        _ if quoted && !AS_WRITTEN.contains(&written.as_str()) => {
            qualified(default_schema, &written)
        }
        _ => built_in(&written, &arguments)
            .unwrap_or_else(|| format!("{}.{}", ident(default_schema), ident(&written))),
    };
    // PostgreSQL keeps no dimensions: every array is printed with one pair.
    if arrays > 0 || words.last().is_some_and(|word| word == "array") {
        format!("{name}[]")
    } else {
        name
    }
}

fn built_in(written: &str, arguments: &str) -> Option<String> {
    let with = |name: &str| match arguments {
        "" => name.to_owned(),
        arguments => format!("{name}({arguments})"),
    };
    let one = |name: &str| match arguments {
        "" => format!("{name}(1)"),
        _ => with(name),
    };
    let time = |name: &str, zone: &str| format!("{} {zone} time zone", with(name));
    let written = written.strip_suffix(" array").unwrap_or(written);
    Some(match written {
        "int" | "int4" => "integer".to_owned(),
        "int8" => "bigint".to_owned(),
        "int2" => "smallint".to_owned(),
        "bool" => "boolean".to_owned(),
        "float4" => "real".to_owned(),
        "float8" | "double precision" => "double precision".to_owned(),
        "float" if arguments.parse::<u8>().is_ok_and(|p| p <= 24) => "real".to_owned(),
        "float" => "double precision".to_owned(),
        "varchar" | "character varying" => with("character varying"),
        "char" | "character" => one("character"),
        "bit" => one("bit"),
        "varbit" | "bit varying" => with("bit varying"),
        "decimal" | "numeric" if !arguments.is_empty() && !arguments.contains(',') => {
            format!("numeric({arguments},0)")
        }
        "decimal" | "numeric" => with("numeric"),
        "timestamp" | "timestamp without time zone" => time("timestamp", "without"),
        "timestamptz" | "timestamp with time zone" => time("timestamp", "with"),
        "time" | "time without time zone" => time("time", "without"),
        "timetz" | "time with time zone" => time("time", "with"),
        other if AS_WRITTEN.contains(&other) => with(other),
        _ => return None,
    })
}
