//! What a column holds, and the expression that reads it as exact text. Display text is
//! not enough to carry a value elsewhere: a driver names some types only by their size.

use df_driver_api::{ColumnInfo, Engine, Session, TableDetails};

use crate::CoreError;
use crate::grid::quoting::{qualified, quote_for};

/// A column's type, as far as carrying its values to another engine needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Bool,
    SmallInt,
    Int,
    BigInt,
    /// MySQL's `bigint unsigned`, which no other integer type holds.
    UnsignedBig,
    /// With its precision and scale, when the column declares them.
    Decimal(Option<(u32, u32)>),
    Real,
    Double,
    /// MySQL's `bit`.
    Bits,
    Date,
    Time,
    DateTime,
    /// A point in time, not a wall clock reading.
    Instant,
    Uuid,
    Json,
    Binary,
    /// Text of at most this many characters.
    Chars(u32),
    Text,
}

impl Class {
    pub(crate) fn of(engine: Engine, type_name: &str) -> Self {
        let declared = type_name.to_ascii_lowercase();
        // PostgreSQL writes the precision inside the name: `timestamp(3) with time zone`.
        let (base, rest) = declared.split_once('(').unwrap_or((&declared, ""));
        let (args, suffix) = rest.split_once(')').unwrap_or(("", ""));
        let name = format!("{}{suffix}", base.trim_end());
        let numbers: Vec<u32> = args
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        let unsigned = name.ends_with(" unsigned");
        let name = name
            .trim_end_matches(" zerofill")
            .trim_end_matches(" unsigned");
        let mysql = engine.speaks_mysql();
        let mssql = engine == Engine::SqlServer;
        match name {
            "boolean" | "bool" => Self::Bool,
            "bit" if mssql => Self::Bool,
            "bit" if mysql => Self::Bits,
            "tinyint" | "smallint" | "int2" | "year" => {
                if unsigned {
                    Self::Int
                } else {
                    Self::SmallInt
                }
            }
            "integer" | "int" | "int4" | "mediumint" if unsigned => Self::BigInt,
            // SQLite's integers are all eight bytes wide, whatever they are called.
            "integer" | "int" if engine == Engine::Sqlite => Self::BigInt,
            "integer" | "int" | "int4" | "mediumint" => Self::Int,
            "bigint" | "int8" if unsigned => Self::UnsignedBig,
            // `long` is MongoDB's.
            "bigint" | "int8" | "long" => Self::BigInt,
            "decimal" | "numeric" => Self::Decimal(match numbers[..] {
                [precision, scale] => Some((precision, scale)),
                [precision] => Some((precision, 0)),
                _ => None,
            }),
            "money" if mssql => Self::Decimal(Some((19, 4))),
            "smallmoney" => Self::Decimal(Some((10, 4))),
            // MySQL's `float` and SQL Server's `real` hold four bytes.
            "real" if engine != Engine::Sqlite => Self::Real,
            "float4" => Self::Real,
            "float" if mysql => Self::Real,
            "real" | "float" | "float8" | "double" | "double precision" => Self::Double,
            "date" => Self::Date,
            "time" | "time without time zone" => Self::Time,
            "timestamp" if mssql => Self::Binary,
            "timestamp" if mysql => Self::Instant,
            "timestamp with time zone" | "timestamptz" | "datetimeoffset" => Self::Instant,
            "datetime"
            | "datetime2"
            | "smalldatetime"
            | "timestamp"
            | "timestamp without time zone" => Self::DateTime,
            "uuid" | "uniqueidentifier" => Self::Uuid,
            "json" | "jsonb" => Self::Json,
            "bytea" | "binary" | "varbinary" | "image" | "rowversion" | "tinyblob" | "blob"
            | "mediumblob" | "longblob" => Self::Binary,
            // Kept as the bytes MySQL stores them as.
            "geometry" | "point" | "linestring" | "polygon" | "multipoint" | "multilinestring"
            | "multipolygon" | "geomcollection" | "geometrycollection"
                if mysql =>
            {
                Self::Binary
            }
            "character varying" | "varchar" | "nvarchar" | "character" | "char" | "nchar"
            | "bpchar" => match numbers[..] {
                [length] => Self::Chars(length),
                _ => Self::Text,
            },
            _ => Self::Text,
        }
    }

    /// The expression that reads `column`, already quoted, as the exact text of its value.
    /// `keep_offset` leaves a SQL Server `datetimeoffset` in its own offset.
    fn expression(self, engine: Engine, column: &str, keep_offset: bool) -> String {
        match engine {
            Engine::Postgres if self == Self::Binary => format!("encode({column}, 'hex')"),
            Engine::Postgres => format!("{column}::text"),
            Engine::MySql | Engine::MariaDb => match self {
                Self::Binary => format!("hex({column})"),
                Self::Bits => format!("cast({column} as unsigned)"),
                // A `float` prints six digits; as a double it prints all it has.
                Self::Real => format!("{column} + 0e0"),
                _ => column.to_owned(),
            },
            Engine::SqlServer => match self {
                Self::Binary => format!("convert(varchar(max), {column}, 2)"),
                Self::Real | Self::Double => format!("convert(varchar(30), {column}, 3)"),
                Self::Instant if !keep_offset => {
                    format!("convert(varchar(40), switchoffset({column}, '+00:00'), 121)")
                }
                Self::Date | Self::Time | Self::DateTime | Self::Instant => {
                    format!("convert(varchar(40), {column}, 121)")
                }
                // Four decimals: the default style keeps two.
                Self::Decimal(Some((_, 4))) => format!("convert(varchar(40), {column}, 2)"),
                Self::Bool => column.to_owned(),
                _ => format!("convert(nvarchar(max), {column})"),
            },
            // Its `hex` makes an empty text of NULL.
            _ if self == Self::Binary => {
                format!("case when {column} is not null then hex({column}) end")
            }
            _ => column.to_owned(),
        }
    }
}

/// The columns and keys of `schema.table`, which has to exist.
pub(crate) async fn read_columns(
    session: &mut dyn Session,
    schema: &str,
    table: &str,
) -> Result<TableDetails, CoreError> {
    let details = session.describe_table(schema, table).await?;
    if details.columns.is_empty() {
        return Err(CoreError::TableNotFound(format!("{schema}.{table}")));
    }
    Ok(details)
}

/// The rows of `columns` of a table, each as exact text, in the order of `order`.
pub(crate) fn select(
    engine: Engine,
    (schema, table): (&str, &str),
    columns: &[&ColumnInfo],
    order: &[String],
    keep_offset: bool,
) -> String {
    let quote = quote_for(engine);
    let values: Vec<String> = columns
        .iter()
        .map(|column| {
            let name = format!("s.{}", quote(&column.name));
            Class::of(engine, &column.type_name).expression(engine, &name, keep_offset)
        })
        .collect();
    let mut sql = format!(
        "select {} from {} s",
        values.join(", "),
        qualified(engine, schema, table)
    );
    if !order.is_empty() {
        // The column of the table, not the text of the same name that is selected.
        let order: Vec<_> = order.iter().map(|c| format!("s.{}", quote(c))).collect();
        sql.push_str(&format!(" order by {}", order.join(", ")));
    }
    sql
}

/// Has the session print and read points in time as UTC, so that they mean the same on
/// both sides.
pub(crate) async fn use_utc(session: &mut dyn Session, engine: Engine) -> Result<(), CoreError> {
    let statement = match engine {
        Engine::Postgres => "set time zone 'UTC'",
        Engine::MySql | Engine::MariaDb => "set time_zone = '+00:00'",
        _ => return Ok(()),
    };
    session.execute(statement, 0).await?;
    Ok(())
}

/// Has MySQL and MariaDB refuse a value they would cut to fit its column, keep a 0 in a
/// numbered one, and read a backslash as `literal` writes it.
pub(crate) async fn use_exact_values(
    session: &mut dyn Session,
    engine: Engine,
) -> Result<(), CoreError> {
    if engine.speaks_mysql() {
        let mode = "set session sql_mode = concat(\
                    replace(@@sql_mode, 'NO_BACKSLASH_ESCAPES', ''), \
                    ',STRICT_ALL_TABLES,NO_AUTO_VALUE_ON_ZERO')";
        session.execute(mode, 0).await?;
    }
    Ok(())
}
