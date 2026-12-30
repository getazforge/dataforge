//! The type a column of a new table gets, on the engine the table is copied to.

use df_driver_api::Engine;

use super::Class;

/// `declared` on `from`, as a column of `to` that holds every one of its values. `key` for
/// a column of the primary key, whose text types have to be bounded on some engines.
pub(super) fn column_type(from: Engine, declared: &str, to: Engine, key: bool) -> String {
    let class = Class::of(from, declared);
    let same = from == to || (from.speaks_mysql() && to.speaks_mysql());
    if same {
        // SQL Server numbers a `rowversion` itself, and takes no value for it.
        return match from {
            Engine::SqlServer if declared == "timestamp" => "binary(8)".to_owned(),
            _ => declared.to_owned(),
        };
    }
    match to {
        Engine::Postgres => postgres(class),
        Engine::MySql | Engine::MariaDb => mysql(class, key),
        Engine::SqlServer => mssql(class, key),
        _ => sqlite(class),
    }
}

fn postgres(class: Class) -> String {
    match class {
        Class::Bool => "boolean",
        Class::SmallInt => "smallint",
        Class::Int => "integer",
        Class::BigInt => "bigint",
        Class::UnsignedBig | Class::Bits => "numeric(20,0)",
        Class::Decimal(Some((precision, scale))) => return format!("numeric({precision},{scale})"),
        Class::Decimal(None) => "numeric",
        Class::Real => "real",
        Class::Double => "double precision",
        Class::Date => "date",
        Class::Time => "time",
        Class::DateTime => "timestamp",
        Class::Instant => "timestamptz",
        Class::Uuid => "uuid",
        Class::Json => "jsonb",
        Class::Binary => "bytea",
        Class::Chars(length) => return format!("varchar({length})"),
        Class::Text => "text",
    }
    .to_owned()
}

fn mysql(class: Class, key: bool) -> String {
    match class {
        Class::Bool => "boolean",
        Class::SmallInt => "smallint",
        Class::Int => "int",
        Class::BigInt => "bigint",
        Class::UnsignedBig | Class::Bits => "bigint unsigned",
        Class::Decimal(Some((precision, scale))) if precision <= 65 && scale <= 30 => {
            return format!("decimal({precision},{scale})");
        }
        // Any fixed scale would round some value.
        Class::Decimal(_) => "longtext",
        Class::Real => "float",
        Class::Double => "double",
        Class::Date => "date",
        Class::Time => "time(6)",
        Class::DateTime | Class::Instant => "datetime(6)",
        Class::Uuid => "char(36)",
        Class::Json => "json",
        Class::Binary if key => "varbinary(255)",
        Class::Binary => "longblob",
        // Longer ones would not fit a row.
        Class::Chars(length) if length <= 16_000 => return format!("varchar({length})"),
        Class::Chars(_) | Class::Text if key => "varchar(255)",
        Class::Chars(_) | Class::Text => "longtext",
    }
    .to_owned()
}

fn mssql(class: Class, key: bool) -> String {
    match class {
        Class::Bool => "bit",
        Class::SmallInt => "smallint",
        Class::Int => "int",
        Class::BigInt => "bigint",
        Class::UnsignedBig | Class::Bits => "decimal(20,0)",
        Class::Decimal(Some((precision, scale))) if precision <= 38 => {
            return format!("decimal({precision},{scale})");
        }
        Class::Decimal(_) => "nvarchar(100)",
        Class::Real => "real",
        Class::Double => "float",
        Class::Date => "date",
        Class::Time => "time",
        Class::DateTime => "datetime2",
        Class::Instant => "datetimeoffset",
        Class::Uuid => "uniqueidentifier",
        Class::Binary if key => "varbinary(900)",
        Class::Binary => "varbinary(max)",
        Class::Chars(length) if length <= 4_000 => return format!("nvarchar({length})"),
        Class::Json | Class::Chars(_) | Class::Text if key => "nvarchar(450)",
        Class::Json | Class::Chars(_) | Class::Text => "nvarchar(max)",
    }
    .to_owned()
}

fn sqlite(class: Class) -> String {
    match class {
        Class::Bool => "boolean",
        Class::SmallInt | Class::Int | Class::BigInt => "integer",
        Class::Real | Class::Double => "real",
        Class::Date => "date",
        Class::DateTime | Class::Instant => "datetime",
        Class::Binary => "blob",
        // Numbers that an integer or a real would round stay as their digits.
        _ => "text",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_declared_type_between_alike_engines_and_maps_it_otherwise() {
        use Engine::{MariaDb, MySql, Postgres, SqlServer, Sqlite};
        let cases = [
            (
                Postgres,
                "character varying(40)",
                Postgres,
                "character varying(40)",
            ),
            (MySql, "int unsigned", MariaDb, "int unsigned"),
            (SqlServer, "timestamp", SqlServer, "binary(8)"),
            (
                Postgres,
                "timestamp(3) with time zone",
                MySql,
                "datetime(6)",
            ),
            (Postgres, "numeric(12,2)", SqlServer, "decimal(12,2)"),
            // Unbounded: a fixed scale would round.
            (Postgres, "numeric", MySql, "longtext"),
            (Postgres, "numeric(12,2)", Sqlite, "text"),
            (Postgres, "integer[]", MySql, "longtext"),
            (MySql, "bigint unsigned", Postgres, "numeric(20,0)"),
            (MySql, "float", Postgres, "real"),
            (SqlServer, "nvarchar(max)", Postgres, "text"),
            (SqlServer, "bit", Postgres, "boolean"),
            (Sqlite, "INTEGER", Postgres, "bigint"),
        ];
        for (from, declared, to, expected) in cases {
            assert_eq!(
                column_type(from, declared, to, false),
                expected,
                "{declared}"
            );
        }
        assert_eq!(column_type(Postgres, "text", MySql, true), "varchar(255)");
    }
}
