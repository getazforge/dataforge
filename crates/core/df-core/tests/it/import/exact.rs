//! Values a server would round or cut without saying so.

use df_core::Format;
use df_core::import::{ImportOptions, OnError};
use df_driver_api::{Engine, Row};

use super::{Place, options, places};

const COLUMNS: [(&str, &str); 7] = [
    ("price", "numeric(5,2)"),
    ("born", "date"),
    ("at", "timestamp(3)"),
    ("tz", "timestamptz"),
    ("hour", "time(0)"),
    ("code", "char(3)"),
    ("note", "varchar(3)"),
];

/// Each column with a value that is refused, and what is told of it.
const REFUSED: [(&str, &str, &str); 8] = [
    (
        "price",
        "1.005",
        "column price, invalid numeric(5,2) `1.005`",
    ),
    (
        "born",
        "2025-01-02 10:00",
        "column born, invalid date `2025-01-02 10:00`",
    ),
    (
        "at",
        "2025-01-02 03:04:05.1234",
        "column at, invalid timestamp(3) without time zone `2025-01-02 03:04:05.1234`",
    ),
    (
        "tz",
        "2025-01-02 03:04:05.1234567Z",
        "column tz, invalid timestamp with time zone `2025-01-02 03:04:05.1234567Z`",
    ),
    (
        "hour",
        "03:04:05.7",
        "column hour, invalid time(0) without time zone `03:04:05.7`",
    ),
    (
        "note",
        "ab  ",
        "column note, invalid character varying(3) `ab  `",
    ),
    // By the server itself, which names no column.
    ("code", "abcd", "value too long for type character(3)"),
    ("price", "1234.5", "numeric field overflow"),
];

async fn postgres(test: &str) -> Option<Place> {
    let mut place = places(test)
        .await
        .into_iter()
        .find(|p| p.engine == Engine::Postgres)?;
    let columns = COLUMNS.map(|(name, type_name)| format!(", {name} {type_name}"));
    let table = format!("{}.exact", place.schema);
    let create = format!("create table {table} (id integer{})", columns.concat());
    place.run(&create).await;
    Some(place)
}

#[tokio::test]
async fn a_value_postgres_would_change_is_refused() {
    let Some(mut place) = postgres("pg_changed").await else {
        return;
    };
    let table = format!("{}.exact", place.schema);
    for (column, value, reason) in REFUSED {
        let path = place.write(&format!("id,{column}\n1,\n2,{value}\n3,\n"));
        let told = format!("line 3, {reason}");

        let stopped = place.import(&path, "exact", options(Format::Csv)).await;
        let stopped = stopped.expect_err(value).to_string();
        assert_eq!(stopped, format!("no row was imported: {told}"));
        let stored = place.rows(&format!("select id from {table}")).await;
        assert_eq!(stored, Vec::<Row>::new(), "{value}");

        let skip = ImportOptions {
            on_error: OnError::SkipAndReport,
            ..options(Format::Csv)
        };
        let report = place.import(&path, "exact", skip).await.unwrap();
        let rejected: Vec<_> = report.rejected.iter().map(ToString::to_string).collect();
        assert_eq!((report.imported, rejected), (2, vec![told]));
        place.run(&format!("delete from {table}")).await;
    }
}

#[tokio::test]
async fn a_value_postgres_keeps_is_imported() {
    let Some(mut place) = postgres("pg_kept").await else {
        return;
    };
    let path = place.write(
        "id,price,born,at,tz,hour,code,note\n\
         1,1.500,2025-01-02 00:00:00,2025-01-02 03:04:05.120000,\
         2025-01-02 03:04:05.123456Z,03:04:05.0,ab    ,abc\n",
    );
    let report = place.import(&path, "exact", options(Format::Csv)).await;
    assert_eq!(report.unwrap().imported, 1);
    let schema = &place.schema;
    let select = format!(
        "select price::text, born::text, at::text, (tz at time zone 'UTC')::text, hour::text, \
         code::text, note from {schema}.exact"
    );
    let expected = [
        "1.50",
        "2025-01-02",
        "2025-01-02 03:04:05.12",
        "2025-01-02 03:04:05.123456",
        "03:04:05",
        "ab",
        "abc",
    ];
    let expected = expected.map(|text| Some(text.to_owned()));
    assert_eq!(place.rows(&select).await, [expected]);
}

#[tokio::test]
async fn a_domain_refuses_what_its_base_type_does() {
    let Some(mut place) = places("pg_domain")
        .await
        .into_iter()
        .find(|p| p.engine == Engine::Postgres)
    else {
        return;
    };
    let schema = place.schema.clone();
    // `total` is a domain over a domain, and `Short Code` needs quotes.
    for sql in [
        format!("create domain {schema}.price as numeric(5,2)"),
        format!("create domain {schema}.total as {schema}.price"),
        format!("create domain {schema}.\"Short Code\" as varchar(3)"),
        format!("create table {schema}.exact (total {schema}.total, code {schema}.\"Short Code\")"),
    ] {
        place.run(&sql).await;
    }
    let path = place.write("total,code\n1.005,abc\n1.5,abcd\n1.5,abc \n1.5,abc\n");
    let skip = ImportOptions {
        on_error: OnError::SkipAndReport,
        ..options(Format::Csv)
    };
    let report = place.import(&path, "exact", skip).await.unwrap();
    let rejected: Vec<_> = report.rejected.iter().map(ToString::to_string).collect();
    let told = [
        format!("line 2, column total, invalid {schema}.total `1.005`"),
        // By the server itself, as for a plain `varchar`.
        "line 3, value too long for type character varying(3)".to_owned(),
        format!("line 4, column code, invalid {schema}.\"Short Code\" `abc `"),
    ];
    assert_eq!((report.imported, rejected), (1, told.to_vec()));
    let select = format!("select total::text, code::text from {schema}.exact");
    let stored = ["1.50", "abc"].map(|text| Some(text.to_owned()));
    assert_eq!(place.rows(&select).await, [stored]);
}

#[tokio::test]
async fn sqlite_refuses_the_digits_a_number_would_lose() {
    // SQLite's is the first, and always there.
    let mut place = places("sqlite_exact").await.swap_remove(0);
    place
        .run("create table exact (price decimal, count integer)")
        .await;
    for (column, type_name, value) in [
        ("price", "decimal", "12345678901234567890.5"),
        ("price", "decimal", "0.1234567890123456789"),
        ("count", "INTEGER", "18446744073709551616"),
    ] {
        let path = place.write(&format!("{column}\n{value}\n"));
        let stopped = place.import(&path, "exact", options(Format::Csv)).await;
        let stopped = stopped.expect_err(value).to_string();
        let told = format!("line 2, column {column}, invalid {type_name} `{value}`");
        assert_eq!(stopped, format!("no row was imported: {told}"));
    }
    let path = place.write("price,count\n1.5,9223372036854775807\n42,\nabc,\n");
    let report = place.import(&path, "exact", options(Format::Csv)).await;
    assert_eq!(report.unwrap().imported, 3);
    let stored = place
        .rows("select quote(price), quote(count) from exact")
        .await;
    let expected = [
        ["1.5", "9223372036854775807"],
        ["42", "NULL"],
        ["'abc'", "NULL"],
    ];
    let expected = expected.map(|row| row.map(|text| Some(text.to_owned())));
    assert_eq!(stored, expected);
}

#[tokio::test]
async fn sqlite_keeps_the_digits_in_any_column_of_a_strict_table_only() {
    let mut place = places("sqlite_any").await.swap_remove(0);
    place.run("create table strict_one (v any) strict").await;
    place.run("create table ordinary (v any)").await;
    let value = "0.1234567890123456789";
    let path = place.write(&format!("v\n{value}\n"));

    let report = place
        .import(&path, "strict_one", options(Format::Csv))
        .await;
    assert_eq!(report.unwrap().imported, 1);
    let stored = place.rows("select quote(v) from strict_one").await;
    assert_eq!(stored, [[Some(format!("'{value}'"))]]);

    let stopped = place.import(&path, "ordinary", options(Format::Csv)).await;
    let stopped = stopped.expect_err(value).to_string();
    let told = format!("line 2, column v, invalid ANY `{value}`");
    assert_eq!(stopped, format!("no row was imported: {told}"));
}
